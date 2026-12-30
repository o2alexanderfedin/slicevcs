//! Jujutsu backend adapter. File content is native SliceFS; metadata uses the
//! pinned interim SimpleBackend until the production metadata milestone.
use std::{fmt, io, path::{Path, PathBuf}, pin::Pin, sync::Arc, time::SystemTime};
use async_trait::async_trait;
use futures::{AsyncRead, AsyncReadExt, io::AllowStdIo, stream::BoxStream};
use jj_core::object_id::ObjectId;
use jj_lib::{
    backend::{Backend, BackendError, BackendInitError, BackendLoadError, BackendResult, ChangeId,
        Commit, CommitId, CopyHistory, CopyId, CopyRecord, FileId, RelatedCopy, SigningFn, SymlinkId, Tree, TreeId},
    repo_path::{RepoPath, RepoPathBuf},
};
use jj_simple_stores::simple_backend::SimpleBackend;
use chunk_store::{ChunkStore, Options};
use slicefs::content;
use slicefs_traits::ObjectKey;

fn other(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> BackendError {
    BackendError::Other(e.into())
}

pub(crate) struct SliceBackend {
    meta: SimpleBackend,
    pub(crate) chunks: Arc<ChunkStore>,
    path: PathBuf,
    packed: Option<crate::packed_trees::PackedTrees>,
    // Keep the lease after the chunk store, and share with detached read streams.
    pool_guard: Option<Arc<std::fs::File>>,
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
        Ok(Self { meta, chunks: Arc::new(chunks), path: path.to_owned(),packed,
            pool_guard:attached.map(|p|Arc::new(p.guard)) })
    }
    // Before publishing a local overlay root, flush each newly referenced
    // legacy ancestor metadata object. Packed-tree writes already sync their
    // data and index before returning; no changes to either store format.
    pub(crate) fn sync_projected_tree(&self, id: &TreeId) -> io::Result<()> {
        if self.packed.is_some() && id != self.meta.empty_tree_id() { return Ok(()); }
        let directory=self.path.join("trees");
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
        Ok(Self { meta: SimpleBackend::load(path), chunks: Arc::new(chunks), path: path.to_owned(),packed,
            pool_guard:attached.map(|p|Arc::new(p.guard)) })
    }
}

// Bounded synchronous reads adapted to futures for the local proof. Production
// needs a bounded blocking executor and lease renewal; do not claim async scalability.
struct StreamReader {
    chunks: Arc<ChunkStore>,
    reader: content::Reader,
    offset: u64,
    _pool_guard: Option<Arc<std::fs::File>>,
}
impl io::Read for StreamReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = (out.len().min(1024 * 1024) as u64).min(self.reader.len().saturating_sub(self.offset)) as usize;
        if n == 0 { return Ok(0); }
        let bytes = self.reader.read(&self.chunks, self.offset, n)?;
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
        let bytes: [u8; 33] = id.as_bytes().try_into().map_err(|_| BackendError::InvalidHashLength {
            object_type: "file".into(), expected: 33, actual: id.as_bytes().len(), hash: id.hex()
        })?;
        let reader = content::Reader::open(&self.chunks, &ObjectKey(bytes))
            .map_err(|e| BackendError::ReadFile { path: path.to_owned(), id: id.clone(), source: e.into() })?;
        Ok(Box::pin(AllowStdIo::new(StreamReader { chunks: self.chunks.clone(), reader, offset: 0, _pool_guard:self.pool_guard.clone() })))
    }
    async fn write_file(&self, _path: &RepoPath, input: &mut (dyn AsyncRead + Send + Unpin)) -> BackendResult<FileId> {
        let mut stream = content::Stream::default();
        let mut buf = vec![0; 64 * 1024];
        loop {
            let n = input.read(&mut buf).await.map_err(other)?;
            if n == 0 { break; }
            stream.push(&self.chunks, &buf[..n]).map_err(other)?;
        }
        let key = stream.finish(&self.chunks).map_err(other)?;
        // Do not let the Jujutsu tree reference a file until all chunks and
        // manifest writes have been durably flushed.
        self.chunks.sync().map_err(other)?;
        Ok(FileId::from_bytes(&key.0))
    }

    async fn read_symlink(&self, p: &RepoPath, id: &SymlinkId) -> BackendResult<String> { self.meta.read_symlink(p,id).await }
    async fn write_symlink(&self, p: &RepoPath, target: &str) -> BackendResult<SymlinkId> { self.meta.write_symlink(p,target).await }
    async fn read_copy(&self, id: &CopyId) -> BackendResult<CopyHistory> { self.meta.read_copy(id).await }
    async fn write_copy(&self, c: &CopyHistory) -> BackendResult<CopyId> { self.meta.write_copy(c).await }
    async fn get_related_copies(&self, id: &CopyId) -> BackendResult<Vec<RelatedCopy>> { self.meta.get_related_copies(id).await }
    async fn read_tree(&self, p: &RepoPath, id: &TreeId) -> BackendResult<Tree> {
        if let Some(packed)=&self.packed {
            // SimpleBackend initialization publishes the canonical empty tree.
            if id==self.meta.empty_tree_id(){return self.meta.read_tree(p,id).await;}
            return packed.read(&self.chunks,id).map_err(other);
        }
        if let Some(tree) = crate::gitlink_tree::read(&self.path, id).map_err(other)? { return Ok(tree); }
        self.meta.read_tree(p,id).await
    }
    async fn write_tree(&self, p: &RepoPath, t: &Tree) -> BackendResult<TreeId> {
        if let Some(packed)=&self.packed {
            if t.is_empty(){return Ok(self.meta.empty_tree_id().clone());}
            return packed.write(&self.chunks,t).map_err(other);
        }
        if crate::gitlink_tree::contains_gitlink(t) { return crate::gitlink_tree::write(&self.path, t).map_err(other); }
        self.meta.write_tree(p,t).await
    }
    async fn read_commit(&self, id: &CommitId) -> BackendResult<Commit> { self.meta.read_commit(id).await }
    async fn write_commit(&self, c: Commit, sign: Option<&mut SigningFn>) -> BackendResult<(CommitId, Commit)> { self.meta.write_commit(c,sign).await }
    fn get_copy_records(&self, p: Option<&[RepoPathBuf]>, root: &CommitId, head: &CommitId) -> BackendResult<BoxStream<'_,BackendResult<CopyRecord>>> {
        self.meta.get_copy_records(p,root,head)
    }
    async fn gc(&self, _heads: &[CommitId], _keep_newer: SystemTime) -> BackendResult<()> {
        // Refuse maintenance instead of silently reporting collection success.
        Err(BackendError::Unsupported("GC disabled until history-aware retention is qualified".into()))
    }
}
