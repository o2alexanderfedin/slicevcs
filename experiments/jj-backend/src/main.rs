// Experimental bridge. The CLI and DAG operations are upstream Jujutsu.
// Only file contents use SliceFS; trees/commits remain in the test SimpleBackend.
// Single-client local experiment: no collection, remote, or projected checkout.
use std::{fmt, io, path::Path, pin::Pin, sync::Arc, time::SystemTime};
use async_trait::async_trait;
use futures::{AsyncRead, AsyncReadExt, io::AllowStdIo, stream::BoxStream};
use jj_cli::{cli_util::{CliRunner, CommandHelper}, command_error::CommandError, ui::Ui};
use jj_core::object_id::ObjectId;
use jj_lib::{
    backend::{Backend, BackendError, BackendInitError, BackendLoadError, BackendResult, ChangeId,
        Commit, CommitId, CopyHistory, CopyId, CopyRecord, FileId, RelatedCopy, SigningFn, SymlinkId, Tree, TreeId},
    ref_name::WorkspaceName,
    repo_path::{RepoPath, RepoPathBuf},
    signing_factory::signer_from_settings,
    store_factories::StoreFactories,
    workspace::{Workspace, WorkspaceInitError},
};
use jj_simple_stores::simple_backend::SimpleBackend;
use chunk_store::{ChunkStore, Options};
use slicefs::content;
use slicefs_traits::ObjectKey;

fn other(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> BackendError {
    BackendError::Other(e.into())
}

struct SliceBackend {
    meta: SimpleBackend,
    chunks: Arc<ChunkStore>,
}
impl fmt::Debug for SliceBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SliceBackend").field("meta", &self.meta).finish_non_exhaustive()
    }
}
impl SliceBackend {
    const NAME: &'static str = "slicefs-spike-v1";
    fn init(path: &Path) -> Result<Self, BackendInitError> {
        let meta = SimpleBackend::init(path);
        let chunks = ChunkStore::open(&path.join("slice-chunks"), Options::default())
            .map_err(BackendInitError::new)?;
        Ok(Self { meta, chunks: Arc::new(chunks) })
    }
    fn load(path: &Path) -> Result<Self, BackendLoadError> {
        let chunk_path = path.join("slice-chunks");
        if !chunk_path.is_dir() {
            return Err(BackendLoadError::new(io::Error::new(io::ErrorKind::NotFound, "missing SliceFS chunk store")));
        }
        let chunks = ChunkStore::open(&chunk_path, Options::default()).map_err(BackendLoadError::new)?;
        Ok(Self { meta: SimpleBackend::load(path), chunks: Arc::new(chunks) })
    }
}

// Bounded synchronous reads adapted to futures for the local proof. Production
// needs a bounded blocking executor and lease renewal; do not claim async scalability.
struct StreamReader {
    chunks: Arc<ChunkStore>,
    reader: content::Reader,
    offset: u64,
}
impl io::Read for StreamReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = out.len().min(1024 * 1024).min(self.reader.len().saturating_sub(self.offset) as usize);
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
        Ok(Box::pin(AllowStdIo::new(StreamReader { chunks: self.chunks.clone(), reader, offset: 0 })))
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
    async fn read_tree(&self, p: &RepoPath, id: &TreeId) -> BackendResult<Tree> { self.meta.read_tree(p,id).await }
    async fn write_tree(&self, p: &RepoPath, t: &Tree) -> BackendResult<TreeId> { self.meta.write_tree(p,t).await }
    async fn read_commit(&self, id: &CommitId) -> BackendResult<Commit> { self.meta.read_commit(id).await }
    async fn write_commit(&self, c: Commit, sign: Option<&mut SigningFn>) -> BackendResult<(CommitId, Commit)> { self.meta.write_commit(c,sign).await }
    fn get_copy_records(&self, p: Option<&[RepoPathBuf]>, root: &CommitId, head: &CommitId) -> BackendResult<BoxStream<'_,BackendResult<CopyRecord>>> {
        self.meta.get_copy_records(p,root,head)
    }
    async fn gc(&self, _heads: &[CommitId], _keep_newer: SystemTime) -> BackendResult<()> {
        // Refuse maintenance instead of silently reporting collection success.
        Err(BackendError::Unsupported("GC disabled in the isolated SliceVCS experiment".into()))
    }
}

#[derive(clap::Parser, Clone, Debug)]
enum Command { InitSlice }

async fn run_command(ui: &mut Ui, helper: &CommandHelper, cmd: Command) -> Result<(), CommandError> {
    match cmd {
        Command::InitSlice => {
            let path = helper.cwd();
            let settings = helper.settings_for_new_workspace(ui,path)?.0;
            Workspace::init_with_backend(&settings, path, WorkspaceName::DEFAULT,
                &|_, p| Ok(Box::new(SliceBackend::init(p)?)),
                signer_from_settings(&settings).map_err(WorkspaceInitError::SignInit)?,
            ).await?;
            Ok(())
        }
    }
}

fn main() -> std::process::ExitCode {
    let mut factories = StoreFactories::empty();
    factories.add_backend(SliceBackend::NAME, Box::new(|_, path| Ok(Box::new(SliceBackend::load(path)?))));
    CliRunner::init().name("slicevcs-spike").add_store_factories(factories).add_subcommand(run_command).run().into()
}
