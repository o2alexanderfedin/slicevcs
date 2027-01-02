//! Jujutsu backend adapter. File content is native SliceFS; metadata uses the
//! pinned interim SimpleBackend until the production metadata milestone.
use std::{collections::HashMap, fmt, io, path::{Path, PathBuf}, pin::Pin, sync::{Arc, OnceLock, atomic::{AtomicU64, Ordering}}, time::SystemTime};
use async_trait::async_trait;
use futures::{AsyncRead, AsyncReadExt, io::AllowStdIo, stream::{self, BoxStream, StreamExt, TryStreamExt}};
use jj_core::object_id::ObjectId;
use jj_lib::{
    backend::{Backend, BackendError, BackendInitError, BackendLoadError, BackendResult, ChangeId,
        Commit, CommitId, CopyHistory, CopyId, CopyRecord, FileId, RelatedCopy, SigningFn, SymlinkId, Tree, TreeId,
        TreeValue},
    merge::Merge,
    repo_path::{RepoPath, RepoPathBuf},
};
use crate::renames::{self, Change, CollectError, Counts, Limits};
use jj_simple_stores::simple_backend::SimpleBackend;
use chunk_store::{ChunkStore, Options};
use slicefs::content;
use slicefs_traits::ObjectKey;

#[cfg(test)]
thread_local!{
    static FILE_READ_TRACE:std::cell::RefCell<Vec<String>>=const{std::cell::RefCell::new(Vec::new())};
}
#[cfg(test)]
pub(crate) fn take_file_read_trace()->Vec<String>{FILE_READ_TRACE.with(|trace|std::mem::take(&mut *trace.borrow_mut()))}
// The number of times that this process opened a file or read a symlink target
// through the backend. The diff commands report it.
static CONTENT_READS: AtomicU64 = AtomicU64::new(0);
pub(crate) fn content_reads() -> u64 { CONTENT_READS.load(Ordering::Relaxed) }

fn other(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> BackendError {
    BackendError::Other(e.into())
}

// The backend reads and writes file content only through these three traits.
pub(crate) trait Content: Send + Sync {
    fn writer(&self) -> Box<dyn ContentWriter + '_>;
    fn reader(&self, key: [u8; 33]) -> io::Result<Box<dyn ContentReader>>;
    // The key of empty content. No content is read to get it.
    fn empty_key(&self) -> io::Result<[u8; 33]>;
    // None for content that is not in a chunk store.
    fn chunk_store(&self) -> Option<&ChunkStore> { None }
}
pub(crate) trait ContentWriter: Send {
    fn push(&mut self, data: &[u8]) -> io::Result<()>;
    // The content is durable when its ID is returned.
    fn finish(self: Box<Self>) -> io::Result<[u8; 33]>;
}
pub(crate) trait ContentReader: Send {
    fn len(&self) -> u64;
    fn read_at(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>>;
}

struct SliceContent(Arc<ChunkStore>);
impl Content for SliceContent {
    fn writer(&self) -> Box<dyn ContentWriter + '_> {
        Box::new(SliceWriter { stream: content::Stream::default(), chunks: &self.0 })
    }
    fn reader(&self, key: [u8; 33]) -> io::Result<Box<dyn ContentReader>> {
        let reader = content::Reader::open(&self.0, &ObjectKey(key))?;
        Ok(Box::new(SliceReader { chunks: self.0.clone(), reader }))
    }
    fn empty_key(&self) -> io::Result<[u8; 33]> {
        // Computed in RAM, so the repository gets no object. One value serves
        // all stores, because they all use the default chunk store options.
        static KEY: OnceLock<[u8; 33]> = OnceLock::new();
        if let Some(key) = KEY.get() { return Ok(*key); }
        let chunks = ChunkStore::in_memory().map_err(io::Error::other)?;
        let key = content::put_all(&chunks, &[])?.0;
        Ok(*KEY.get_or_init(|| key))
    }
    fn chunk_store(&self) -> Option<&ChunkStore> { Some(&self.0) }
}
struct SliceWriter<'a> { stream: content::Stream, chunks: &'a ChunkStore }
impl ContentWriter for SliceWriter<'_> {
    fn push(&mut self, data: &[u8]) -> io::Result<()> { self.stream.push(self.chunks, data) }
    fn finish(self: Box<Self>) -> io::Result<[u8; 33]> {
        let Self { stream, chunks } = *self;
        let key = stream.finish(chunks)?;
        // Do not let the Jujutsu tree reference a file until all chunks and
        // manifest writes have been durably flushed.
        chunks.sync().map_err(io::Error::other)?;
        Ok(key.0)
    }
}
struct SliceReader { chunks: Arc<ChunkStore>, reader: content::Reader }
impl ContentReader for SliceReader {
    fn len(&self) -> u64 { self.reader.len() }
    fn read_at(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>> {
        self.reader.read(&self.chunks, offset, count)
    }
}

pub(crate) struct SliceBackend {
    meta: SimpleBackend,
    content: Arc<dyn Content>,
    path: PathBuf,
    packed: Option<crate::packed_trees::PackedTrees>,
    // Keep the lease after the chunk store, and share with detached read streams.
    pool_guard: Option<Arc<crate::pool::PoolLease>>,
    readonly: bool,
    _reader_scratch: Option<Arc<tempfile::TempDir>>,
    _mirror_pin: Option<Arc<crate::pack_pin::PackPin>>,
}
impl fmt::Debug for SliceBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SliceBackend").field("meta", &self.meta).finish_non_exhaustive()
    }
}
impl SliceBackend {
    pub(crate) const NAME: &'static str = "slicevcs-content-v1";
    pub(crate) fn init(path: &Path, packed_mode:bool) -> Result<Self, BackendInitError> {
        Self::init_with_pool(path,packed_mode,None)
    }
    pub(crate) fn init_with_pool(path:&Path, packed_mode:bool, pool:Option<&Path>) -> Result<Self, BackendInitError> {
        crate::store_format::require_new(path).map_err(BackendInitError::new)?;
        let attached=pool.map(|p| crate::pool::attach(p,path)).transpose().map_err(BackendInitError::new)?;
        let chunk_path=attached.as_ref().map(|p| p.chunks.clone()).unwrap_or_else(||path.join("slice-chunks"));
        let meta = SimpleBackend::init(path);
        let chunks = ChunkStore::open(&chunk_path, Options::default()).map_err(BackendInitError::new)?;
        chunks.sync().map_err(BackendInitError::new)?;
        let packed=if packed_mode {Some(crate::packed_trees::PackedTrees::init(path).map_err(BackendInitError::new)?)}else{None};
        if attached.is_some() {crate::store_format::publish_pooled(path,packed_mode)}
        else if packed_mode {crate::store_format::publish_packed(path)}
        else {crate::store_format::publish(path)}.map_err(BackendInitError::new)?;
        Ok(Self { meta, content: Arc::new(SliceContent(Arc::new(chunks))), path: path.to_owned(),packed,
            pool_guard:attached.map(|p|Arc::new(p.guard)), readonly:false, _reader_scratch:None, _mirror_pin:None })
    }
    // Before publishing a local overlay root, flush each newly referenced
    // legacy ancestor metadata object. Packed-tree writes already sync their
    // data and index before returning; no changes to either store format.
    pub(crate) fn sync_projected_tree(&self, id: &TreeId) -> io::Result<()> {
        if self.readonly { return Err(io::Error::other("immutable pooled view cannot sync staged tree")); }
        if self.packed.is_some() && id != self.meta.empty_tree_id() { return Ok(()); }
        let directory=self.path.join("trees");
        std::fs::File::open(directory.join(id.hex()))?.sync_all()?;
        std::fs::File::open(directory)?.sync_all()
    }
    #[cfg(unix)]
    pub(crate) fn is_pooled_writer(&self)->bool { self.pool_guard.is_some() && !self.readonly }
    #[cfg(unix)]
    pub(crate) fn sync_pooled_commit(&self,id:&CommitId)->io::Result<()> {
        if !self.is_pooled_writer(){return Err(io::Error::other("exclusive pooled writer required"));}
        let directory=self.path.join("commits");
        std::fs::File::open(directory.join(id.hex()))?.sync_all()?;
        std::fs::File::open(directory)?.sync_all()
    }
    pub(crate) fn load(path: &Path) -> Result<Self, BackendLoadError> {
        // Validate without opening or creating anything in an incompatible store.
        let mode=crate::store_format::validate_mode(path).map_err(BackendLoadError::new)?;
        let attached=if mode.pooled {Some(crate::pool::load(path).map_err(BackendLoadError::new)?)}else{None};
        let packed=if mode.packed{Some(crate::packed_trees::PackedTrees::load(path).map_err(BackendLoadError::new)?)}else{None};
        let chunk_path=attached.as_ref().map(|p|p.chunks.clone()).unwrap_or_else(||path.join("slice-chunks"));
        let chunks = ChunkStore::open(&chunk_path, Options::default()).map_err(BackendLoadError::new)?;
        Ok(Self { meta: SimpleBackend::load(path), content: Arc::new(SliceContent(Arc::new(chunks))), path: path.to_owned(),packed,
            pool_guard:attached.map(|p|Arc::new(p.guard)), readonly:false, _reader_scratch:None, _mirror_pin:None })
    }
    // Never registered as the generic JJ backend factory. Only explicitly
    // immutable pooled views may acquire shared admission.
    pub(crate) fn load_pooled_readonly(path:&Path) -> Result<Self,BackendLoadError> {
        let mode=crate::store_format::validate_mode(path).map_err(BackendLoadError::new)?;
        if !mode.pooled { return Err(BackendLoadError::new(io::Error::other("not a native pooled repository"))); }
        let open=crate::pool::load_readonly(path).map_err(BackendLoadError::new)?;
        let packed=if mode.packed {Some(crate::packed_trees::PackedTrees::load(path).map_err(BackendLoadError::new)?)}else{None};
        // The pinned ChunkStore::prepare creates its scratch directory. Never
        // supply shared pool/local/scratch for this explicit read-only front.
        let scratch=Arc::new(tempfile::tempdir().map_err(BackendLoadError::new)?);
        let chunks=ChunkStore::read_only_dir(&open.chunks,Options{
            scratch:Some(scratch.path().to_owned()),..Options::default()
        }).map_err(BackendLoadError::new)?;
        Ok(Self{meta:SimpleBackend::load(path),content:Arc::new(SliceContent(Arc::new(chunks))),path:path.to_owned(),packed,
            pool_guard:Some(Arc::new(open.guard)),readonly:true,_reader_scratch:Some(scratch),_mirror_pin:None})
    }
    // Independent pack snapshot for a background projection prerequisite.
    // Never use the source directly or weaken native pool admission.
    #[cfg(unix)]
    pub(crate) fn load_mirror_pinned(path:&Path)->Result<Self,BackendLoadError>{
        fn source(path:&Path)->io::Result<(bool,PathBuf)>{
            let mode=crate::store_format::validate_mode(path)?;
            let source=if mode.pooled{crate::pool::mirror_pin_source(path)?}else{path.join("slice-chunks").canonicalize()?};
            Ok((mode.packed,source))
        }
        let (packed_mode,chunks_path)=source(path).map_err(BackendLoadError::new)?;
        let pin=Arc::new(crate::pack_pin::PackPin::acquire(&chunks_path).map_err(BackendLoadError::new)?);
        // Tracked pool binding and product format must still point at the same
        // depot. A concurrent writer can publish during these read-only checks.
        if source(path).map_err(BackendLoadError::new)?!=(packed_mode,chunks_path){
            return Err(BackendLoadError::new(io::Error::other("native mirror pin source changed")));
        }
        let packed=if packed_mode{Some(crate::packed_trees::PackedTrees::load(path).map_err(BackendLoadError::new)?)}else{None};
        let chunks=ChunkStore::read_only_dir(&pin.depot,Options{scratch:Some(pin.scratch.clone()),..Options::default()})
            .map_err(BackendLoadError::new)?;
        Ok(Self{meta:SimpleBackend::load(path),content:Arc::new(SliceContent(Arc::new(chunks))),path:path.to_owned(),packed,
            pool_guard:None,readonly:true,_reader_scratch:None,_mirror_pin:Some(pin)})
    }
    /// Standalone workspaces permit external CLI staging while mounted. A
    /// read-only refresh of their durable pack inventory must not acquire an
    /// overlapping writer lease or bypass a pooled repository's admission.
    pub(crate) fn standalone_chunk_path(&self) -> Option<PathBuf> {
        (!self.readonly && self.pool_guard.is_none()).then(|| self.path.join("slice-chunks"))
    }
    pub(crate) fn empty_file_id(&self) -> io::Result<FileId> {
        self.content.empty_key().map(|key| FileId::from_bytes(&key))
    }
    // Copy records of the exact renames, computed on each read. Nothing is saved.
    async fn commit_rename_records(&self, paths: Option<Vec<RepoPathBuf>>, root: &CommitId, head: &CommitId)
        -> BackendResult<Vec<CopyRecord>> {
        let head_commit = self.read_commit(head).await?;
        let Some(after) = head_commit.root_tree.as_resolved() else { return Ok(Vec::new()); };
        // `log` and `show` ask once for each parent of a merge. Each parent gets
        // the same records.
        let parents = &head_commit.parents;
        let sources = if parents.len() > 1 && parents.contains(root) { parents.as_slice() } else { std::slice::from_ref(root) };
        let mut from = Vec::new();
        for id in sources {
            let Some(tree) = self.read_commit(id).await?.root_tree.as_resolved().cloned() else { return Ok(Vec::new()); };
            from.push(tree);
        }
        let mut records = self.rename_records(&from, after, root, head).await?;
        if let Some(paths) = paths { records.retain(|record| paths.contains(&record.target)); }
        Ok(records)
    }
    // A merge is shown against the joined tree of its parents. Only paths that
    // are removed or added against every parent are paired. Other records can
    // hide a removed file.
    async fn rename_records(&self, from: &[TreeId], after: &TreeId, root: &CommitId, head: &CommitId)
        -> BackendResult<Vec<CopyRecord>> {
        let mut common: Option<Vec<Change>> = None;
        for before in from {
            let Some(changes) = self.tree_changes(before, after).await? else { return Ok(Vec::new()); };
            match &mut common {
                None => common = Some(changes),
                Some(common) => {
                    let by_path: HashMap<&RepoPathBuf, &Change> =
                        changes.iter().map(|change| (&change.path, change)).collect();
                    common.retain(|change| by_path.get(&change.path).is_some_and(|other| change.agrees(other)));
                }
            }
        }
        self.records(&common.unwrap_or_default(), root, head)
    }
    // None if a limit is passed: a command must still work for such trees.
    async fn tree_changes(&self, before: &TreeId, after: &TreeId) -> BackendResult<Option<Vec<Change>>> {
        match renames::collect(self, before, after, &Limits::default(), &mut Counts::default()).await {
            Ok(changes) => Ok(Some(changes)),
            Err(CollectError::Limit) => Ok(None),
            Err(CollectError::Read(e)) => Err(e),
        }
    }
    fn records(&self, changes: &[Change], root: &CommitId, head: &CommitId) -> BackendResult<Vec<CopyRecord>> {
        let empty = self.empty_file_id().map_err(other)?;
        Ok(renames::pair(changes, &empty).into_iter().filter_map(|(removed, added)| {
            let source_file = match removed.before.as_ref()? {
                TreeValue::File { id, .. } => id.clone(),
                // The field has the file ID type. The display does not read it.
                TreeValue::Symlink(id) => FileId::from_bytes(id.as_bytes()),
                _ => return None,
            };
            Some(CopyRecord { target: added.path.clone(), target_commit: head.clone(),
                source: removed.path.clone(), source_file, source_commit: root.clone() })
        }).collect())
    }
    // Projection refresh and retention need the chunk store itself.
    pub(crate) fn chunks(&self) -> Option<&ChunkStore> { self.content.chunk_store() }
    fn ensure_writable(&self)->BackendResult<()> {
        if self.readonly {Err(BackendError::Unsupported("immutable pooled view cannot write".into()))}else{Ok(())}
    }
}

// Bounded synchronous reads adapted to futures for the local proof. Production
// needs a bounded blocking executor and lease renewal; do not claim async scalability.
struct StreamReader {
    reader: Box<dyn ContentReader>,
    offset: u64,
    _pool_guard: Option<Arc<crate::pool::PoolLease>>,
    _reader_scratch: Option<Arc<tempfile::TempDir>>,
    _mirror_pin: Option<Arc<crate::pack_pin::PackPin>>,
}
impl io::Read for StreamReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = (out.len().min(1024 * 1024) as u64).min(self.reader.len().saturating_sub(self.offset)) as usize;
        if n == 0 { return Ok(0); }
        let bytes = self.reader.read_at(self.offset, n)?;
        if bytes.len() != n {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "short SliceFS read"));
        }
        out[..n].copy_from_slice(&bytes);
        self.offset += n as u64;
        Ok(n)
    }
}

#[async_trait]
impl Backend for SliceBackend {
    fn name(&self) -> &str { Self::NAME }
    fn commit_id_length(&self) -> usize { self.meta.commit_id_length() }
    fn change_id_length(&self) -> usize { self.meta.change_id_length() }
    fn root_commit_id(&self) -> &CommitId { self.meta.root_commit_id() }
    fn root_change_id(&self) -> &ChangeId { self.meta.root_change_id() }
    fn empty_tree_id(&self) -> &TreeId { self.meta.empty_tree_id() }
    fn concurrency(&self) -> usize { 1 }

    async fn read_file(&self, path: &RepoPath, id: &FileId) -> BackendResult<Pin<Box<dyn AsyncRead + Send>>> {
        #[cfg(test)] FILE_READ_TRACE.with(|trace|trace.borrow_mut().push(id.hex()));
        let bytes: [u8; 33] = id.as_bytes().try_into().map_err(|_| BackendError::InvalidHashLength {
            object_type: "file".into(), expected: 33, actual: id.as_bytes().len(), hash: id.hex()
        })?;
        CONTENT_READS.fetch_add(1, Ordering::Relaxed);
        let reader = self.content.reader(bytes)
            .map_err(|e| BackendError::ReadFile { path: path.to_owned(), id: id.clone(), source: e.into() })?;
        Ok(Box::pin(AllowStdIo::new(StreamReader { reader, offset: 0, _pool_guard:self.pool_guard.clone(), _reader_scratch:self._reader_scratch.clone(),_mirror_pin:self._mirror_pin.clone() })))
    }
    async fn write_file(&self, _path: &RepoPath, input: &mut (dyn AsyncRead + Send + Unpin)) -> BackendResult<FileId> {
        self.ensure_writable()?;
        let mut writer = self.content.writer();
        let mut buf = vec![0; 64 * 1024];
        loop {
            let n = input.read(&mut buf).await.map_err(other)?;
            if n == 0 { break; }
            writer.push(&buf[..n]).map_err(other)?;
        }
        let key = writer.finish().map_err(other)?;
        Ok(FileId::from_bytes(&key))
    }

    async fn read_symlink(&self, p: &RepoPath, id: &SymlinkId) -> BackendResult<String> {
        CONTENT_READS.fetch_add(1, Ordering::Relaxed);
        self.meta.read_symlink(p,id).await
    }
    async fn write_symlink(&self, p: &RepoPath, target: &str) -> BackendResult<SymlinkId> { self.ensure_writable()?; self.meta.write_symlink(p,target).await }
    async fn read_copy(&self, id: &CopyId) -> BackendResult<CopyHistory> { self.meta.read_copy(id).await }
    async fn write_copy(&self, c: &CopyHistory) -> BackendResult<CopyId> { self.ensure_writable()?; self.meta.write_copy(c).await }
    async fn get_related_copies(&self, id: &CopyId) -> BackendResult<Vec<RelatedCopy>> { self.meta.get_related_copies(id).await }
    async fn read_tree(&self, p: &RepoPath, id: &TreeId) -> BackendResult<Tree> {
        if let Some(packed)=&self.packed {
            // SimpleBackend initialization publishes the canonical empty tree.
            if id==self.meta.empty_tree_id(){return self.meta.read_tree(p,id).await;}
            return packed.read(id).map_err(other);
        }
        if let Some(tree) = crate::gitlink_tree::read(&self.path, id).map_err(other)? { return Ok(tree); }
        self.meta.read_tree(p,id).await
    }
    async fn write_tree(&self, p: &RepoPath, t: &Tree) -> BackendResult<TreeId> {
        self.ensure_writable()?;
        if let Some(packed)=&self.packed {
            if t.is_empty(){return Ok(self.meta.empty_tree_id().clone());}
            return packed.write(t).map_err(other);
        }
        if crate::gitlink_tree::contains_gitlink(t) { return crate::gitlink_tree::write(&self.path, t).map_err(other); }
        self.meta.write_tree(p,t).await
    }
    async fn read_commit(&self, id: &CommitId) -> BackendResult<Commit> { self.meta.read_commit(id).await }
    async fn write_commit(&self, c: Commit, sign: Option<&mut SigningFn>) -> BackendResult<(CommitId, Commit)> { self.ensure_writable()?; self.meta.write_commit(c,sign).await }
    fn get_copy_records(&self, p: Option<&[RepoPathBuf]>, root: &CommitId, head: &CommitId) -> BackendResult<BoxStream<'_,BackendResult<CopyRecord>>> {
        let (paths, root, head) = (p.map(<[_]>::to_vec), root.clone(), head.clone());
        Ok(stream::once(async move {
            let records = self.commit_rename_records(paths, &root, &head).await?;
            Ok::<_, BackendError>(stream::iter(records.into_iter().map(Ok::<_, BackendError>)))
        }).try_flatten().boxed())
    }
    async fn tree_copy_records(&self, from: &[Merge<TreeId>], to: &Merge<TreeId>) -> BackendResult<Option<Vec<CopyRecord>>> {
        let from: Option<Vec<TreeId>> = from.iter().map(|tree| tree.as_resolved().cloned()).collect();
        // A conflicted tree shows no renames.
        let (Some(from), Some(to)) = (from, to.as_resolved()) else { return Ok(Some(Vec::new())); };
        // The display does not read the commit IDs of the records.
        let root = self.root_commit_id();
        self.rename_records(&from, to, root, root).await.map(Some)
    }
    async fn gc(&self, _heads: &[CommitId], _keep_newer: SystemTime) -> BackendResult<()> {
        // Refuse maintenance instead of silently reporting collection success.
        Err(BackendError::Unsupported("GC disabled until history-aware retention is qualified".into()))
    }
}

#[cfg(all(test,unix))]
mod readonly_pool_tests {
    use super::*;
    #[test]
    fn direct_front_readers_reject_all_mutating_paths_and_keep_lease() {
        use futures::executor::block_on;
        let temp=tempfile::tempdir().unwrap();let root=temp.path();
        let pool=root.join("pool");crate::pool::create(&pool).unwrap();
        let path=root.join("a/.jj/repo/store");std::fs::create_dir_all(&path).unwrap();
        let initial=SliceBackend::init_with_pool(&path,true,Some(&pool)).unwrap();
        let bytes=b"immutable-pool-fixture";
        let mut data=futures::io::Cursor::new(bytes.to_vec());
        let id=block_on(initial.write_file(RepoPath::root(),&mut data)).unwrap();
        assert!(SliceBackend::load_pooled_readonly(&path).is_err());drop(initial);
        let a=SliceBackend::load_pooled_readonly(&path).unwrap();
        let b=SliceBackend::load_pooled_readonly(&path).unwrap();
        let mut read=block_on(a.read_file(RepoPath::root(),&id)).unwrap();
        assert!(SliceBackend::load(&path).is_err());
        let mut rejected=futures::io::Cursor::new(vec![1]);
        assert!(block_on(b.write_file(RepoPath::root(),&mut rejected)).is_err());
        assert!(block_on(b.write_tree(RepoPath::root(),&Tree::default())).is_err());
        assert!(block_on(b.write_symlink(RepoPath::root(),"rejected")).is_err());
        let copy=CopyHistory{current_path:RepoPathBuf::root(),parents:vec![],salt:vec![]};
        assert!(matches!(block_on(b.write_copy(&copy)),Err(BackendError::Unsupported(s)) if s=="immutable pooled view cannot write"));
        let root_commit=block_on(b.read_commit(b.root_commit_id())).unwrap();
        assert!(matches!(block_on(b.write_commit(root_commit,None)),Err(BackendError::Unsupported(s)) if s=="immutable pooled view cannot write"));
        assert!(block_on(b.gc(&[],SystemTime::now())).is_err());
        drop(a);drop(b);
        // Detached payload streams retain shared admission with their chunk front.
        assert!(SliceBackend::load(&path).is_err());
        let mut recovered=Vec::new();block_on(read.read_to_end(&mut recovered)).unwrap();
        assert_eq!(recovered.as_slice(),bytes);drop(read);
        assert!(SliceBackend::load(&path).is_ok());
    }
}

// One contract for every content store: a fake in memory, and SliceFS in each
// store format.
#[cfg(test)]
mod content_contract {
    use super::*;
    use std::{collections::HashSet, sync::Mutex};
    use futures::executor::block_on;
    use jj_lib::{backend::{MillisSinceEpoch, Signature, Timestamp}, merge::Merge,
        repo_path::RepoPathComponentBuf};

    // Keeps content in memory. A key holds the index of the first equal block.
    #[derive(Default)]
    pub(super) struct FakeContent(Mutex<Vec<Arc<[u8]>>>);
    fn fake_key(index: usize) -> [u8; 33] {
        let mut key = [0; 33];
        key[..8].copy_from_slice(&(index as u64).to_le_bytes());
        key
    }
    impl Content for FakeContent {
        fn writer(&self) -> Box<dyn ContentWriter + '_> {
            Box::new(FakeWriter { store: self, bytes: Vec::new() })
        }
        fn reader(&self, key: [u8; 33]) -> io::Result<Box<dyn ContentReader>> {
            let blocks = self.0.lock().unwrap();
            let index = (0..blocks.len()).find(|&index| fake_key(index) == key)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such content"))?;
            Ok(Box::new(FakeReader(blocks[index].clone())))
        }
        fn empty_key(&self) -> io::Result<[u8; 33]> { self.writer().finish() }
    }
    struct FakeWriter<'a> { store: &'a FakeContent, bytes: Vec<u8> }
    impl ContentWriter for FakeWriter<'_> {
        fn push(&mut self, data: &[u8]) -> io::Result<()> {
            self.bytes.extend_from_slice(data);
            Ok(())
        }
        fn finish(self: Box<Self>) -> io::Result<[u8; 33]> {
            let Self { store, bytes } = *self;
            let mut blocks = store.0.lock().unwrap();
            let found = blocks.iter().position(|block| block[..] == bytes[..]);
            let index = found.unwrap_or_else(|| {
                blocks.push(bytes.into());
                blocks.len() - 1
            });
            Ok(fake_key(index))
        }
    }
    struct FakeReader(Arc<[u8]>);
    impl ContentReader for FakeReader {
        fn len(&self) -> u64 { self.0.len() as u64 }
        fn read_at(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>> {
            let start = (offset as usize).min(self.0.len());
            let end = start.saturating_add(count).min(self.0.len());
            Ok(self.0[start..end].to_vec())
        }
    }
    impl SliceBackend {
        // As `init`, but with the given content and no pool.
        pub(super) fn with_content(path: &Path, packed_mode: bool, content: Arc<dyn Content>) -> Self {
            let meta = SimpleBackend::init(path);
            let packed = packed_mode.then(|| crate::packed_trees::PackedTrees::init(path).unwrap());
            Self { meta, content, path: path.to_owned(), packed,
                pool_guard: None, readonly: false, _reader_scratch: None, _mirror_pin: None }
        }
    }

    const TARGET: &str = "sub/inner";
    type FileReader = Pin<Box<dyn AsyncRead + Send>>;
    fn open(backend: &dyn Backend, id: &FileId) -> BackendResult<FileReader> {
        block_on(backend.read_file(RepoPath::root(), id))
    }
    fn read_all(mut reader: FileReader) -> Vec<u8> {
        let mut bytes = Vec::new();
        block_on(reader.read_to_end(&mut bytes)).unwrap();
        bytes
    }
    fn write(backend: &dyn Backend, bytes: &[u8]) -> FileId {
        let mut input = futures::io::Cursor::new(bytes);
        block_on(backend.write_file(RepoPath::root(), &mut input)).unwrap()
    }
    // Bytes that do not compress. A length always gives the same bytes.
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64 ^ len as u64;
        (0..len).map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        }).collect()
    }

    // What the suite saved, to read it again later.
    struct Saved {
        files: Vec<(FileId, Vec<u8>)>,
        trees: Vec<(TreeId, Tree)>,
        symlink: SymlinkId,
        commit: (CommitId, Commit),
    }
    fn check_saved(backend: &dyn Backend, saved: &Saved) {
        for (id, bytes) in &saved.files {
            assert!(read_all(open(backend, id).unwrap()) == *bytes, "file of {} bytes", bytes.len());
        }
        for (id, tree) in &saved.trees {
            assert_eq!(block_on(backend.read_tree(RepoPath::root(), id)).unwrap(), *tree);
        }
        assert_eq!(block_on(backend.read_symlink(RepoPath::root(), &saved.symlink)).unwrap(), TARGET);
        let (id, commit) = &saved.commit;
        assert_eq!(block_on(backend.read_commit(id)).unwrap(), *commit);
    }

    // File IDs are compared only inside `backend`, because SimpleBackend makes
    // other file IDs. All other IDs must be equal to those of SimpleBackend.
    fn suite(backend: &dyn Backend) -> Saved {
        let mut contents: Vec<_> = [0, 1, 64 * 1024 + 1, 1024 * 1024 + 1, 3 * 1024 * 1024]
            .into_iter().map(noise).collect();
        let mut changed = contents[2].clone();
        *changed.last_mut().unwrap() ^= 1;
        contents.push(changed);
        let files: Vec<(FileId, Vec<u8>)> = contents.into_iter().map(|bytes| {
            let id = write(backend, &bytes);
            assert_eq!(write(backend, &bytes), id, "same bytes");
            (id, bytes)
        }).collect();
        let ids = files.iter().map(|(id, _)| id).collect::<HashSet<_>>().len();
        assert_eq!(ids, files.len(), "different bytes");

        // A well-formed ID that no content has.
        let mut unknown = files[2].0.to_bytes();
        unknown[32] ^= 1;
        assert!(matches!(open(backend, &FileId::new(unknown)), Err(BackendError::ReadFile { .. })));
        assert!(matches!(open(backend, &FileId::from_bytes(&[0; 32])),
            Err(BackendError::InvalidHashLength { expected: 33, actual: 32, .. })));

        let reference_dir = tempfile::tempdir().unwrap();
        let reference = SimpleBackend::init(reference_dir.path());
        let save_tree = |entries: Vec<(&str, TreeValue)>| {
            let tree = Tree::from_sorted_entries(entries.into_iter()
                .map(|(name, value)| (RepoPathComponentBuf::new(name.to_owned()).unwrap(), value))
                .collect());
            let id = block_on(backend.write_tree(RepoPath::root(), &tree)).unwrap();
            assert_eq!(id, block_on(reference.write_tree(RepoPath::root(), &tree)).unwrap());
            (id, tree)
        };
        let file = |index: usize, executable| TreeValue::File {
            id: files[index].0.clone(), executable, copy_id: CopyId::placeholder() };
        let empty = save_tree(vec![]);
        assert_eq!(&empty.0, backend.empty_tree_id());
        let symlink = block_on(backend.write_symlink(RepoPath::root(), TARGET)).unwrap();
        assert_eq!(symlink, block_on(reference.write_symlink(RepoPath::root(), TARGET)).unwrap());
        let sub = save_tree(vec![("inner", file(4, true))]);
        let root = save_tree(vec![
            ("a", file(1, false)),
            ("link", TreeValue::Symlink(symlink.clone())),
            ("sub", TreeValue::Tree(sub.0.clone())),
        ]);

        let signature = Signature { name: "contract".into(), email: "contract".into(),
            timestamp: Timestamp { timestamp: MillisSinceEpoch(1000), tz_offset: 0 } };
        let commit = Commit {
            parents: vec![backend.root_commit_id().clone()], predecessors: vec![],
            root_tree: Merge::resolved(root.0.clone()), conflict_labels: Merge::resolved(String::new()),
            change_id: ChangeId::from_bytes(&[7; 16]), description: "contract".into(),
            author: signature.clone(), committer: signature, secure_sig: None,
        };
        let (id, written) = block_on(backend.write_commit(commit.clone(), None)).unwrap();
        assert_eq!(written, commit);
        assert_eq!(id, block_on(reference.write_commit(commit, None)).unwrap().0);

        let saved = Saved { files, trees: vec![empty, sub, root], symlink, commit: (id, written) };
        check_saved(backend, &saved);
        saved
    }
    // Run the suite, then read the largest file with the backend gone.
    fn run(backend: SliceBackend) -> Saved {
        let saved = suite(&backend);
        assert_eq!(backend.empty_file_id().unwrap(), saved.files[0].0, "empty file");
        let (id, bytes) = &saved.files[4];
        let reader = open(&backend, id).unwrap();
        drop(backend);
        assert!(read_all(reader) == *bytes, "read after the backend is dropped");
        saved
    }
    fn fake(packed: bool) {
        let dir = tempfile::tempdir().unwrap();
        run(SliceBackend::with_content(dir.path(), packed, Arc::new(FakeContent::default())));
    }
    // A real store, read again after it is opened a second time.
    fn slicefs_store(packed: bool, pooled: bool, version: u32) {
        let temp = tempfile::tempdir().unwrap();
        let pool = temp.path().join("pool");
        if pooled { crate::pool::create(&pool).unwrap(); }
        let store = temp.path().join("a/.jj/repo/store");
        std::fs::create_dir_all(&store).unwrap();
        let backend = SliceBackend::init_with_pool(&store, packed, pooled.then_some(pool.as_path())).unwrap();
        let marker = std::fs::read_to_string(store.join("slicevcs-format")).unwrap();
        assert!(marker.contains(&format!("\nversion={version}\n")), "{marker}");
        let saved = run(backend);
        check_saved(&SliceBackend::load(&store).unwrap(), &saved);
    }

    #[test]
    fn fake_plain() { fake(false) }
    #[test]
    fn fake_packed() { fake(true) }
    #[test]
    fn slicefs_format_1() { slicefs_store(false, false, 1) }
    #[test]
    fn slicefs_format_4() { slicefs_store(true, false, 4) }
    #[cfg(unix)]
    #[test]
    fn slicefs_format_5() { slicefs_store(false, true, 5) }
    #[cfg(unix)]
    #[test]
    fn slicefs_format_6() { slicefs_store(true, true, 6) }

    // Content with a fault: the last byte of a block is lost, or no block is saved.
    struct Broken(FakeContent, bool);
    struct ShortReader(Box<dyn ContentReader>);
    struct FullWriter;
    impl Content for Broken {
        fn writer(&self) -> Box<dyn ContentWriter + '_> {
            if self.1 { Box::new(FullWriter) } else { self.0.writer() }
        }
        fn reader(&self, key: [u8; 33]) -> io::Result<Box<dyn ContentReader>> {
            Ok(Box::new(ShortReader(self.0.reader(key)?)))
        }
        fn empty_key(&self) -> io::Result<[u8; 33]> { self.0.empty_key() }
    }
    impl ContentReader for ShortReader {
        fn len(&self) -> u64 { self.0.len() + 1 }
        fn read_at(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>> { self.0.read_at(offset, count) }
    }
    impl ContentWriter for FullWriter {
        fn push(&mut self, _data: &[u8]) -> io::Result<()> { Err(io::Error::other("no space for content")) }
        fn finish(self: Box<Self>) -> io::Result<[u8; 33]> { panic!("finished after a failed write") }
    }
    #[test]
    fn lost_bytes_and_failed_writes_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let backend = SliceBackend::with_content(dir.path(), false, Arc::new(Broken(FakeContent::default(), false)));
        let id = write(&backend, b"abc");
        let mut bytes = Vec::new();
        let error = block_on(open(&backend, &id).unwrap().read_to_end(&mut bytes)).unwrap_err();
        assert_eq!((error.kind(), error.to_string().as_str()), (io::ErrorKind::UnexpectedEof, "short SliceFS read"));
        let dir = tempfile::tempdir().unwrap();
        let backend = SliceBackend::with_content(dir.path(), false, Arc::new(Broken(FakeContent::default(), true)));
        let mut input = futures::io::Cursor::new(b"abc");
        let error = block_on(backend.write_file(RepoPath::root(), &mut input)).unwrap_err();
        assert!(matches!(&error, BackendError::Other(e) if e.to_string() == "no space for content"), "{error:?}");
    }

    // Copy histories are not saved. A caller must see that, not an empty history.
    #[test]
    fn copy_history_is_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let backend = SliceBackend::with_content(dir.path(), false, Arc::new(FakeContent::default()));
        let id = CopyId::from_bytes(&[1; 64]);
        assert!(matches!(block_on(backend.read_copy(&id)), Err(BackendError::Unsupported(_))));
        assert!(matches!(block_on(backend.get_related_copies(&id)), Err(BackendError::Unsupported(_))));
    }
}

// Copy records of merges, conflicts and limits, with content in memory.
#[cfg(test)]
mod rename_tests {
    use super::{*, content_contract::FakeContent};
    use futures::executor::block_on;
    use jj_lib::{backend::{MillisSinceEpoch, Signature, Timestamp}, merge::Merge,
        repo_path::RepoPathComponentBuf};

    fn repository() -> (tempfile::TempDir, SliceBackend) {
        let dir = tempfile::tempdir().unwrap();
        let backend = SliceBackend::with_content(dir.path(), false, Arc::new(FakeContent::default()));
        (dir, backend)
    }
    fn save(backend: &SliceBackend, entries: Vec<(&str, TreeValue)>) -> TreeId {
        let tree = Tree::from_sorted_entries(entries.into_iter()
            .map(|(name, value)| (RepoPathComponentBuf::new(name.to_owned()).unwrap(), value))
            .collect());
        block_on(backend.write_tree(RepoPath::root(), &tree)).unwrap()
    }
    fn file(backend: &SliceBackend, bytes: &str) -> TreeValue {
        let mut input = futures::io::Cursor::new(bytes.as_bytes());
        let id = block_on(backend.write_file(RepoPath::root(), &mut input)).unwrap();
        TreeValue::File { id, executable: false, copy_id: CopyId::placeholder() }
    }
    // A tree of files, given as (name, content) in name order.
    fn files(backend: &SliceBackend, entries: &[(&str, &str)]) -> TreeId {
        let entries = entries.iter().map(|&(name, bytes)| (name, file(backend, bytes))).collect();
        save(backend, entries)
    }
    fn commit(backend: &SliceBackend, parents: &[&CommitId], root_tree: Merge<TreeId>) -> CommitId {
        let signature = Signature { name: "renames".into(), email: "renames".into(),
            timestamp: Timestamp { timestamp: MillisSinceEpoch(1000), tz_offset: 0 } };
        let commit = Commit {
            parents: if parents.is_empty() { vec![backend.root_commit_id().clone()] }
                else { parents.iter().map(|&id| id.clone()).collect() },
            predecessors: vec![], root_tree, conflict_labels: Merge::resolved(String::new()),
            change_id: ChangeId::from_bytes(&[7; 16]), description: "renames".into(),
            author: signature.clone(), committer: signature, secure_sig: None,
        };
        block_on(backend.write_commit(commit, None)).unwrap().0
    }
    fn records(backend: &SliceBackend, root: &CommitId, head: &CommitId) -> Vec<String> {
        let stream = backend.get_copy_records(None, root, head).unwrap();
        block_on(stream.try_collect::<Vec<_>>()).unwrap().into_iter()
            .map(|r| format!("{}>{}", r.source.as_internal_file_string(), r.target.as_internal_file_string()))
            .collect()
    }

    #[test]
    fn merge_with_equal_bytes() {
        let (_dir, backend) = repository();
        let left = commit(&backend, &[], Merge::resolved(files(&backend, &[("x", "same")])));
        let right = commit(&backend, &[], Merge::resolved(files(&backend, &[("y", "same")])));
        let merge = commit(&backend, &[&left, &right], Merge::resolved(files(&backend, &[("z", "same")])));
        assert!(records(&backend, &left, &merge).is_empty());
        assert!(records(&backend, &right, &merge).is_empty());
    }

    #[test]
    fn merge_renames_common_file() {
        let (_dir, backend) = repository();
        let left = commit(&backend, &[], Merge::resolved(files(&backend, &[("a", "a"), ("f", "same")])));
        let right = commit(&backend, &[], Merge::resolved(files(&backend, &[("b", "b"), ("f", "same")])));
        let merge = commit(&backend, &[&left, &right],
            Merge::resolved(files(&backend, &[("a", "a"), ("b", "b"), ("g", "same")])));
        assert_eq!(records(&backend, &left, &merge), ["f>g"]);
        assert_eq!(records(&backend, &right, &merge), ["f>g"]);
    }

    #[test]
    fn unresolved_root_gives_nothing() {
        let (_dir, backend) = repository();
        let before = files(&backend, &[("f", "same")]);
        let after = files(&backend, &[("g", "same")]);
        let conflict = Merge::from_vec(vec![before.clone(), before.clone(), after.clone()]);
        let base = commit(&backend, &[], Merge::resolved(before.clone()));
        let conflicted = commit(&backend, &[], conflict.clone());
        // The same trees give a record if both roots are resolved.
        let child = commit(&backend, &[&base], Merge::resolved(after.clone()));
        assert_eq!(records(&backend, &base, &child), ["f>g"]);
        let conflicted_head = commit(&backend, &[&base], conflict);
        assert!(records(&backend, &base, &conflicted_head).is_empty());
        let conflicted_root = commit(&backend, &[&conflicted], Merge::resolved(after.clone()));
        assert!(records(&backend, &conflicted, &conflicted_root).is_empty());
        let merge = commit(&backend, &[&base, &conflicted], Merge::resolved(after));
        assert!(records(&backend, &base, &merge).is_empty());
        assert!(records(&backend, &conflicted, &merge).is_empty());
    }

    #[test]
    fn passed_limit_gives_nothing() {
        let (_dir, backend) = repository();
        // `x` moves to `y`, and a file below a chain of `depth` folders changes.
        let result = |depth: usize| {
            let chain = |bytes: &str| (0..depth).fold(file(&backend, bytes),
                |value, _| TreeValue::Tree(save(&backend, vec![("d", value)])));
            let before = save(&backend, vec![("d", chain("one")), ("x", file(&backend, "same"))]);
            let after = save(&backend, vec![("d", chain("two")), ("y", file(&backend, "same"))]);
            let base = commit(&backend, &[], Merge::resolved(before));
            let head = commit(&backend, &[&base], Merge::resolved(after));
            records(&backend, &base, &head)
        };
        assert_eq!(result(3), ["x>y"]);
        assert!(result(Limits::default().depth + 1).is_empty());
    }

    #[test]
    fn missing_tree_is_an_error_not_an_empty_list() {
        let (_dir, backend) = repository();
        let base = commit(&backend, &[], Merge::resolved(files(&backend, &[("f", "same")])));
        let head = commit(&backend, &[&base], Merge::resolved(TreeId::from_bytes(&[9; 64])));
        let stream = backend.get_copy_records(None, &base, &head).unwrap();
        assert!(matches!(block_on(stream.try_collect::<Vec<_>>()), Err(BackendError::ObjectNotFound { .. })));
    }
}
