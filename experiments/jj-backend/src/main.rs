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

mod projection;
#[cfg(unix)]
mod projection_fuse;

#[derive(clap::Parser, Clone, Debug)]
enum Command {
    InitSlice,
    /// Add a read-only projected workspace to this native repository.
    ProjectAdd { destination: std::path::PathBuf, #[arg(long, default_value="projected")] name: String },
    /// Read the selected projected root through SliceFS range reads, not the local disk.
    ProjectRead { path: String, #[arg(long, default_value_t=0)] offset: u64, #[arg(long)] length: Option<u64> },
    /// Mount the current workspace's lazy, read-only view at an empty directory.
    #[cfg(unix)]
    ProjectMount { mountpoint: std::path::PathBuf },
}

async fn run_command(ui: &mut Ui, helper: &CommandHelper, cmd: Command) -> Result<(), CommandError> {
    use jj_cli::command_error::user_error;
    use jj_lib::{backend::TreeValue, repo::Repo as _};
    use std::io::Write;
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
        Command::ProjectAdd { destination, name } => {
            let source = helper.workspace_helper(ui).await?;
            if source.repo().store().backend_impl::<SliceBackend>().is_none() {
                return Err(user_error("Source repository must use SliceFS content backend"));
            }
            let path = helper.cwd().join(destination);
            if !path.exists() { std::fs::create_dir(&path).map_err(user_error)?; }
            if !path.is_dir() || std::fs::read_dir(&path).map_err(user_error)?.next().is_some() {
                return Err(user_error("Projection control directory must be empty"));
            }
            let name: jj_lib::ref_name::WorkspaceNameBuf = name.into();
            if name.as_str().is_empty() || source.repo().view().get_wc_commit_id(&name).is_some() {
                return Err(user_error("Empty or duplicate workspace name"));
            }
            Workspace::init_workspace_with_existing_repo(&path, source.repo_path(), source.repo(),
                &projection::Factory, name, Some(source.workspace_name())).await?;
            Ok(())
        }
        Command::ProjectRead { path, offset, length } => {
            let workspace = helper.load_workspace()?;
            let wc = workspace.working_copy().downcast_ref::<projection::Projected>()
                .ok_or_else(|| user_error("Not a projected workspace"))?;
            let view = wc.projection();
            let root = view.active_root().map_err(user_error)?;
            let path = RepoPath::from_internal_string(&path).map_err(user_error)?;
            let TreeValue::File { id, .. } = view.value(&root, path).await.map_err(user_error)? else {
                return Err(user_error("Not a regular file"));
            };
            let mut remaining = length.unwrap_or(u64::MAX);
            let mut at = offset;
            let mut writer = ui.stdout_formatter();
            while remaining > 0 {
                let bytes = view.range(&id, at, remaining.min(1024*1024) as usize).map_err(user_error)?;
                if bytes.is_empty() { break; }
                writer.write_all(&bytes).map_err(user_error)?;
                at = at.checked_add(bytes.len() as u64).ok_or_else(|| user_error("Offset overflow"))?;
                remaining -= bytes.len() as u64;
            }
            Ok(())
        }
        #[cfg(unix)]
        Command::ProjectMount { mountpoint } => {
            let workspace = helper.load_workspace()?;
            let wc = workspace.working_copy().downcast_ref::<projection::Projected>()
                .ok_or_else(|| user_error("Not a projected workspace"))?;
            let view = wc.projection();
            let path = helper.cwd().join(mountpoint);
            // The FUSE loop must not nest the CLI's async executor.
            std::thread::spawn(move || projection_fuse::mount(view, &path))
                .join().map_err(|_| user_error("Projection mount thread panicked"))?
                .map_err(user_error)?;
            Ok(())
        }
    }
}
fn main() -> std::process::ExitCode {
    let mut factories = StoreFactories::empty();
    factories.add_backend(SliceBackend::NAME, Box::new(|_, path| Ok(Box::new(SliceBackend::load(path)?))));
    let mut wc_factories = jj_lib::workspace::WorkingCopyFactories::new();
    wc_factories.insert(projection::NAME.to_owned(), Box::new(projection::Factory));
    CliRunner::init().name("slicevcs-spike").add_store_factories(factories)
        .add_working_copy_factories(wc_factories).add_subcommand(run_command).run().into()
}
