//! SliceVCS command-line entry point. Upstream Jujutsu supplies VCS semantics.
use jj_cli::{cli_util::{CliRunner, CommandHelper}, command_error::CommandError, ui::Ui};
use jj_lib::{repo_path::RepoPath, ref_name::WorkspaceName, signing_factory::signer_from_settings,
    store_factories::StoreFactories, workspace::{Workspace, WorkspaceInitError}};
use backend::SliceBackend;
mod backend;
mod store_format;
mod pool;
mod git_source;
mod git_import;
mod gitlink_tree;
mod packed_trees;
mod metadata_diff;

mod projection;
#[cfg(unix)]
mod projection_fuse;
#[cfg(unix)]
mod pooled_revision;
#[cfg(unix)]
mod pooled_overlay;

#[derive(clap::Parser, Clone, Debug)]
enum Command {
    /// Initialize a native repository, optionally attaching a trusted-local chunk pool.
    InitSlice { #[arg(long)] packed_trees: bool, #[arg(long)] pool: Option<std::path::PathBuf> },
    /// Initialize a new trusted-local shared content pool (no raw-object isolation).
    PoolInit { directory: std::path::PathBuf },
    /// Import a complete local bare SHA-1 Git mirror into a new native repository.
    ImportGit { source: std::path::PathBuf, destination: std::path::PathBuf, #[arg(long)] packed_trees: bool },
    /// Compare imported native history and exact bytes with its complete Git mirror.
    VerifyGitImport { source: std::path::PathBuf },
    /// Add a read-only projected workspace to this native repository.
    ProjectAdd { destination: std::path::PathBuf, #[arg(long, default_value="projected")] name: String },
    /// Read the selected projected root through SliceFS range reads, not the local disk.
    ProjectRead { path: String, #[arg(long, default_value_t=0)] offset: u64, #[arg(long)] length: Option<u64> },
    /// Mount the current workspace's lazy, read-only view at an empty directory.
    #[cfg(unix)]
    ProjectMount { mountpoint: std::path::PathBuf },
    /// Compare exact published native revisions as metadata-only JSONL (no checkout or payload reads).
    DiffRevisions { before: String, after: String, #[arg(long, default_value_t=1_000_000)] max_changes: u64 },
    /// Mount an exact immutable native commit read-only without making a working-copy commit.
    #[cfg(unix)]
    MountRevision { commit_id: String, mountpoint: std::path::PathBuf },
    /// Mount a currently reachable pooled revision with shared immutable admission.
    #[cfg(unix)]
    MountPooledRevision { commit_id:String, mountpoint:std::path::PathBuf, #[arg(long,default_value_t=100_000)] max_commits:usize },
    /// Create private durable staging for a pooled base revision; no checkout.
    #[cfg(unix)]
    OverlayInit { commit_id:String, directory:std::path::PathBuf },
    /// Stage a complete regular file locally (including new files in existing directories).
    #[cfg(unix)]
    OverlayPut { directory:std::path::PathBuf, path:String, source:std::path::PathBuf, #[arg(long)] executable:Option<bool> },
    /// Stage a regular-file deletion without touching the shared base.
    #[cfg(unix)]
    OverlayDelete { directory:std::path::PathBuf, path:String },
    /// Read effective regular-file bytes from staging or the immutable base.
    #[cfg(unix)]
    OverlayRead { directory:std::path::PathBuf, path:String, #[arg(long,default_value_t=0)] offset:u64, #[arg(long)] length:Option<u64 },
}

async fn run_command(ui: &mut Ui, helper: &CommandHelper, cmd: Command) -> Result<(), CommandError> {
    use jj_cli::command_error::user_error;
    use jj_lib::{backend::TreeValue, repo::Repo as _};
    use std::io::Write;
    match cmd {
        Command::PoolInit { directory } => {
            pool::create(&helper.cwd().join(directory)).map_err(user_error)?;
            Ok(())
        }
        Command::InitSlice { packed_trees, pool: shared_pool } => {
            let path = helper.cwd();
            let pool=shared_pool.map(|p| pool::preflight(&path.join(p),path)).transpose().map_err(user_error)?;
            let settings = helper.settings_for_new_workspace(ui,path)?.0;
            Workspace::init_with_backend(&settings, path, WorkspaceName::DEFAULT,
                &|_, p| Ok(Box::new(SliceBackend::init_with_pool(p,packed_trees,pool.as_deref())?)),
                signer_from_settings(&settings).map_err(WorkspaceInitError::SignInit)?,
            ).await?;
            Ok(())
        }
        Command::ImportGit { source, destination, packed_trees } => {
            let source=helper.cwd().join(source);
            let mirror=git_source::Mirror::open(&source).map_err(user_error)?;
            let path=helper.cwd().join(destination);
            // Never import into or overwrite an existing repository.
            std::fs::create_dir(&path).map_err(user_error)?;
            let settings=helper.settings_for_new_workspace(ui,&path)?.0;
            let (workspace,repo)=Workspace::init_with_backend(&settings,&path,WorkspaceName::DEFAULT,
                &|_,p| Ok(Box::new(SliceBackend::init(p,packed_trees)?)),
                signer_from_settings(&settings).map_err(WorkspaceInitError::SignInit)?,
            ).await?;
            git_import::import(&mirror,repo,workspace.repo_path()).await.map_err(user_error)?;
            Ok(())
        }
        Command::VerifyGitImport { source } => {
            let mirror=git_source::Mirror::open(&helper.cwd().join(source)).map_err(user_error)?;
            let workspace=helper.load_workspace()?;
            let repo=workspace.load_at_head().await.map_err(user_error)?;
            if repo.store().backend_impl::<SliceBackend>().is_none(){
                return Err(user_error("Not a native SliceVCS repository"));
            }
            git_import::verify(&mirror,&repo,workspace.repo_path()).await.map_err(user_error)?;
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
        Command::DiffRevisions { before, after, max_changes } => {
            use jj_core::object_id::ObjectId;
            use jj_lib::backend::CommitId;
            let workspace=helper.load_workspace()?;
            let loader=workspace.repo_loader();
            let heads=loader.op_heads_store().get_op_heads().await.map_err(user_error)?;
            let [head]=heads.as_slice() else {return Err(user_error("Repository has multiple or missing operation heads; resolve explicitly before diff"));};
            let op=loader.load_operation(head).await.map_err(user_error)?;
            let repo=workspace.load_at(&op).await.map_err(user_error)?;
            let store=repo.store().clone();
            if store.backend_impl::<SliceBackend>().is_none(){return Err(user_error("Not a native SliceVCS repository"));}
            let mut roots=Vec::new();
            for s in [before,after]{
                let id=CommitId::try_from_hex(&s).filter(|id|id.as_bytes().len()==store.commit_id_length()).ok_or_else(||user_error("Expected full native commit ID (not a prefix or Git ID)"))?;
                if !repo.index().has_id(&id).await.map_err(user_error)?{return Err(user_error("Commit not indexed in the published operation"));}
                let commit=store.get_commit_async(&id).await.map_err(user_error)?;
                let root=commit.tree().tree_ids().as_resolved().cloned().ok_or_else(||user_error("Unresolved conflict tree unsupported by metadata diff"))?;
                roots.push(root);
            }
            let mut writer=ui.stdout_formatter();
            metadata_diff::diff(&store,&roots[0],&roots[1],max_changes,&mut writer).await.map_err(user_error)
        }
        #[cfg(unix)]
        Command::MountRevision { commit_id, mountpoint } => {
            use jj_core::object_id::ObjectId;
            use jj_lib::{backend::CommitId, repo_path::RepoPathBuf};
            // Read the single published operation directly: unlike workspace_helper
            // this does not take a working-copy snapshot or reconcile divergent
            // operation heads. A concurrent operation conflict is explicit.
            let workspace = helper.load_workspace()?;
            let loader = workspace.repo_loader();
            let heads = loader.op_heads_store().get_op_heads().await.map_err(user_error)?;
            let [head] = heads.as_slice() else {
                return Err(user_error("Repository has multiple or missing operation heads; resolve explicitly before mounting"));
            };
            let op = loader.load_operation(head).await.map_err(user_error)?;
            let repo = workspace.load_at(&op).await.map_err(user_error)?;
            let store = repo.store().clone();
            if store.backend_impl::<SliceBackend>().is_none() {
                return Err(user_error("Not a native SliceVCS repository"));
            }
            let id = CommitId::try_from_hex(&commit_id)
                .filter(|id| id.as_bytes().len() == store.commit_id_length())
                .ok_or_else(|| user_error("Expected full native commit ID (not a prefix or Git ID)"))?;
            if !repo.index().has_id(&id).await.map_err(user_error)? {
                return Err(user_error("Commit not indexed in the published operation"));
            }
            let commit = store.get_commit_async(&id).await.map_err(user_error)?;
            let tree = commit.tree();
            let root = tree.tree_ids().as_resolved().cloned()
                .ok_or_else(|| user_error("Unresolved conflict tree cannot be projected"))?;
            // Verify the actual immutable root exists before creating a mount.
            store.get_tree(RepoPathBuf::root(), &root).await.map_err(user_error)?;
            let view = projection::Projection::fixed(store,root).map_err(user_error)?;
            let path = helper.cwd().join(mountpoint);
            std::thread::spawn(move || projection_fuse::mount(view,&path))
                .join().map_err(|_| user_error("Projection mount thread panicked"))?
                .map_err(user_error)?;
            Ok(())
        }
        #[cfg(unix)]
        Command::MountPooledRevision { commit_id, mountpoint, max_commits } => {
            // Only obtain the workspace path via the loader; calling load_workspace
            // would open an ordinary exclusive writer backend and may mutate indexes.
            let repo=helper.workspace_loader()?.repo_path().to_path_buf();
            let merge_options=helper.settings().merge_options().map_err(user_error)?;
            let view=pooled_revision::open(&repo,&commit_id,max_commits,merge_options).await.map_err(user_error)?;
            let path=helper.cwd().join(mountpoint);
            std::thread::spawn(move || projection_fuse::mount(view,&path))
                .join().map_err(|_|user_error("Projection mount thread panicked"))?
                .map_err(user_error)?;
            Ok(())
        }
        #[cfg(unix)]
        Command::OverlayInit { commit_id,directory } => {
            let repo=helper.workspace_loader()?.repo_path().to_path_buf();
            let options=helper.settings().merge_options().map_err(user_error)?;
            pooled_overlay::init(&repo,&helper.cwd().join(directory),&commit_id,options).await.map_err(user_error)
        }
        #[cfg(unix)]
        Command::OverlayPut { directory,path,source,executable } => {
            let repo=helper.workspace_loader()?.repo_path().to_path_buf();
            let options=helper.settings().merge_options().map_err(user_error)?;
            let overlay=pooled_overlay::Overlay::open(&repo,&helper.cwd().join(directory),options).await.map_err(user_error)?;
            let mut input=std::fs::File::open(helper.cwd().join(source)).map_err(user_error)?;
            overlay.put(&path,&mut input,executable).await.map_err(user_error)
        }
        #[cfg(unix)]
        Command::OverlayDelete { directory,path } => {
            let repo=helper.workspace_loader()?.repo_path().to_path_buf();
            let options=helper.settings().merge_options().map_err(user_error)?;
            let overlay=pooled_overlay::Overlay::open(&repo,&helper.cwd().join(directory),options).await.map_err(user_error)?;
            overlay.delete(&path).await.map_err(user_error)
        }
        #[cfg(unix)]
        Command::OverlayRead { directory,path,offset,length } => {
            let repo=helper.workspace_loader()?.repo_path().to_path_buf();
            let options=helper.settings().merge_options().map_err(user_error)?;
            let overlay=pooled_overlay::Overlay::open(&repo,&helper.cwd().join(directory),options).await.map_err(user_error)?;
            let mut output=ui.stdout_formatter();
            overlay.read(&path,offset,length,&mut output).await.map_err(user_error)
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
    CliRunner::init().name("slicevcs").add_store_factories(factories)
        .add_working_copy_factories(wc_factories).add_subcommand(run_command).run().into()
}
