//! SliceVCS command-line entry point. Upstream Jujutsu supplies VCS semantics.
use jj_cli::{cli_util::{CliRunner, CommandHelper}, command_error::CommandError, ui::Ui};
use jj_lib::{repo_path::RepoPath, ref_name::WorkspaceName, signing_factory::signer_from_settings,
    store_factories::StoreFactories, workspace::{Workspace, WorkspaceInitError}};
use backend::SliceBackend;
mod backend;
#[cfg(test)]
mod native_ignore_tests;
mod store_format;
mod pool;
mod git_source;
mod git_import;
mod native_git;
mod pack_pin;
mod gitlink_tree;
mod packed_trees;
mod metadata_diff;
mod renames;
mod ref_publication;
mod retention;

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
    InitSlice { #[arg(long)] packed_trees: bool, #[arg(long)] pool: Option<std::path::PathBuf>,
        /// Explicitly retain the old JJ .gitignore-based local snapshot policy.
        #[arg(long)] legacy_git_ignore: bool },
    /// Explicitly migrate a local native workspace from legacy .gitignore to .slicevcsignore.
    NativeIgnoreEnable,
    /// Initialize a new trusted-local shared content pool (no raw-object isolation).
    PoolInit { directory: std::path::PathBuf },
    /// Import a complete local bare SHA-1 Git mirror into a new native repository.
    ImportGit { source: std::path::PathBuf, destination: std::path::PathBuf, #[arg(long)] packed_trees: bool },
    /// Compare imported native history and exact bytes with its complete Git mirror.
    VerifyGitImport { source: std::path::PathBuf },
    /// Reconstruct a frozen imported SHA-1 mirror into a new bare Git repository.
    ExportGit { destination: std::path::PathBuf, #[arg(long)] imported_history_only: bool },
    /// Configure and explicitly sync a local Git projection of a published bookmark.
    Mirror { #[command(subcommand)] command: MirrorCommand },
    /// Add a projected workspace; writable staging requires explicit opt-in.
    ProjectAdd { destination: std::path::PathBuf, #[arg(long, default_value="projected")] name: String, #[arg(long)] writable: bool },
    /// Stage an entire regular file from a local source into a writable projection.
    ProjectWrite { path: String, source: std::path::PathBuf, #[arg(long)] replace: bool, #[arg(long)] executable: bool },
    /// Stage removal of one regular file from a writable projection.
    ProjectRemove { path: String },
    /// Report baseline and staged tree IDs without snapshotting or publishing anything.
    ProjectOverlayStatus,
    /// Read the selected projected root through SliceFS range reads, not the local disk.
    ProjectRead { path: String, #[arg(long, default_value_t=0)] offset: u64, #[arg(long)] length: Option<u64> },
    /// Mount the lazy view read-only by default; --writable enables bounded regular-file staging.
    #[cfg(unix)]
    ProjectMount { mountpoint: std::path::PathBuf, #[arg(long)] writable: bool },
    /// Inventory all reachable native history; read-only, never a reclamation plan.
    RetentionInventory {
        #[arg(long, default_value_t=1_000_000)]
        max_objects: u64,
        #[arg(long, default_value_t=4_398_046_511_104)]
        max_verified_bytes: u64,
    },
    /// Compare exact published native revisions as metadata-only JSONL (no checkout or payload reads).
    DiffRevisions { before: String, after: String, #[arg(long, default_value_t=1_000_000)] max_changes: u64 },
    /// Read a local bookmark and its exact operation generation without snapshotting.
    RefState { name: String },
    /// Conditionally create or fast-forward a local bookmark in a trusted repository.
    PublishRef {
        name: String,
        #[arg(long)] expected_operation: String,
        #[arg(long)] expected_head: String,
        #[arg(long)] target: String,
        #[arg(long)] request_id: String,
    },
    /// Mount an exact immutable native commit read-only without making a working-copy commit.
    #[cfg(unix)]
    MountRevision { commit_id: String, mountpoint: std::path::PathBuf },
    /// Mount a currently reachable pooled revision with shared immutable admission.
    #[cfg(unix)]
    MountPooledRevision { commit_id:String, mountpoint:std::path::PathBuf, #[arg(long,default_value_t=100_000)] max_commits:usize },
    /// Create private durable staging for a pooled base revision; no checkout.
    #[cfg(unix)]
    OverlayInit { commit_id:String, directory:std::path::PathBuf, #[arg(long)] bookmark:Option<String> },
    /// Publish bound staged regular-file changes as one conditional child commit and bookmark advance.
    #[cfg(unix)]
    OverlayPublish { directory:std::path::PathBuf, #[arg(long)] message:String, #[arg(long)] request_id:String },
    /// Stage a complete regular file locally (including new files in existing directories).
    #[cfg(unix)]
    OverlayPut { directory:std::path::PathBuf, path:String, source:std::path::PathBuf, #[arg(long)] executable:Option<bool> },
    /// Stage a regular-file deletion without touching the shared base.
    #[cfg(unix)]
    OverlayDelete { directory:std::path::PathBuf, path:String },
    /// Read effective regular-file bytes from staging or the immutable base.
    #[cfg(unix)]
    OverlayRead { directory:std::path::PathBuf, path:String, #[arg(long,default_value_t=0)] offset:u64, #[arg(long)] length:Option<u64> },
}

#[derive(clap::ValueEnum,Clone,Copy,Debug,PartialEq,Eq)]
enum MirrorMode{Gitignore,Full}
#[cfg(target_os="linux")]
#[derive(clap::Subcommand,Clone,Debug)]
enum RemoteMirrorCommand{
    /// Explicitly authorize one endpoint/ref; no connection is made by configure.
    Configure { #[arg(long)] url:Option<String>,#[arg(long)] local_path:Option<std::path::PathBuf>,
        #[arg(long="ref")] reference:String,#[arg(long)] credential_helper:Option<std::path::PathBuf> },
    Status,
    Enable,
    Disable,
    Outbox,
    /// Independently supervised scoped remote worker; never chooses an endpoint.
    Worker { #[arg(long)] once:bool,#[arg(long)] retry:bool,
        #[arg(long,default_value_t=1000)] interval_ms:u64,#[arg(long,default_value_t=120)] timeout_secs:u64 },
}
#[derive(clap::Subcommand, Clone, Debug)]
enum MirrorCommand {
    /// Configure or operate an explicitly authorized scoped remote transport.
    #[cfg(target_os="linux")]
    Remote { #[command(subcommand)] command:RemoteMirrorCommand },
    /// Select a new local bare destination; does not sync or push.
    Configure { destination:std::path::PathBuf,#[arg(long)] bookmark:String,
        #[arg(long,value_enum,default_value_t=MirrorMode::Gitignore)] mode:MirrorMode },
    /// Force-add exact file paths from a not-yet-projected committed native revision.
    Add { #[arg(short='f',long)] force:bool,#[arg(long)] commit:String,#[arg(required=true,last=true)] paths:Vec<String> },
    /// Show policy and configuration; enabled by default, unconfigured is inert.
    Status,
    /// Disable mirroring without deleting mirror history.
    Disable,
    /// Enable mirroring (still inert until configured).
    Enable,
    /// Manually update the explicitly configured local published bookmark.
    Sync,
    /// Observe the latest published selected bookmark and durably coalesce a local intent.
    Observe,
    /// Show the eligible local intent; stale policy generations are never eligible.
    Outbox,
    /// Experimental immutable local payload pin read (no Git effects; qualification only).
    #[cfg(unix)]
    PinRead { #[arg(long)] bookmark:String, #[arg(long)] expected_operation:String, #[arg(long)] expected_head:String, path:String },
    /// Supervised local mirror worker; no remote transport or implicit daemon installation.
    #[cfg(target_os="linux")]
    Worker { #[arg(long)] once:bool, #[arg(long)] retry:bool, #[arg(long,default_value_t=1000)] interval_ms:u64, #[arg(long,default_value_t=16_u64*1024*1024*1024)] max_stage_bytes:u64 },
    /// Poll published operations without opening a native backend or performing Git writes.
    Watch { #[arg(long,default_value_t=1000)] interval_ms:u64, #[arg(long)] observations:Option<u64> },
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
        Command::InitSlice { packed_trees, pool: shared_pool, legacy_git_ignore } => {
            let path = helper.cwd();
            let pool=shared_pool.map(|p| pool::preflight(&path.join(p),path)).transpose().map_err(user_error)?;
            let settings = helper.settings_for_new_workspace(ui,path)?.0;
            let factories = jj_lib::store_factories::StoreInitializers {
                backend: &|_, p| Ok(Box::new(SliceBackend::init_with_pool(p,packed_trees,pool.as_deref())?)),
                ..jj_lib::default_backend_factories::default_store_initializers()
            };
            let native = jj_lib::local_working_copy::NativeIgnoreWorkingCopyFactory;
            let legacy = jj_lib::local_working_copy::LocalWorkingCopyFactory {};
            let wc_factory: &dyn jj_lib::working_copy::WorkingCopyFactory = if legacy_git_ignore {
                &legacy
            } else {
                &native
            };
            Workspace::init_with_factories(&settings, path, WorkspaceName::DEFAULT, &factories,
                signer_from_settings(&settings).map_err(WorkspaceInitError::SignInit)?, wc_factory,
            ).await?;
            Ok(())
        }
        Command::NativeIgnoreEnable => {
            if !helper.is_at_head_operation() {
                return Err(user_error("Native ignore migration requires the current operation"));
            }
            // No workspace_helper(): changing the policy must not take a legacy snapshot.
            let workspace = helper.load_workspace()?;
            if workspace.repo_loader().store().backend_impl::<SliceBackend>().is_none() {
                return Err(user_error("Native ignore migration requires a native SliceVCS repository"));
            }
            let wc = workspace.working_copy()
                .downcast_ref::<jj_lib::local_working_copy::LocalWorkingCopy>()
                .ok_or_else(|| user_error("Native automatic ignore rules apply to local disk workspaces, not explicit projected staging"))?;
            wc.enable_native_ignore().map_err(user_error)?;
            writeln!(ui.status(), "Native .slicevcsignore policy enabled; no snapshot or history was changed.")?;
            Ok(())
        }
        Command::ImportGit { source, destination, packed_trees } => {
            let source=helper.cwd().join(source);
            let mirror=git_source::Mirror::open(&source).map_err(user_error)?;
            let path=helper.cwd().join(destination);
            // Never import into or overwrite an existing repository.
            std::fs::create_dir(&path).map_err(user_error)?;
            let settings=helper.settings_for_new_workspace(ui,&path)?.0;
            let factories = jj_lib::store_factories::StoreInitializers {
                backend: &|_, p| Ok(Box::new(SliceBackend::init(p,packed_trees)?)),
                ..jj_lib::default_backend_factories::default_store_initializers()
            };
            let (workspace,repo)=Workspace::init_with_factories(&settings,&path,WorkspaceName::DEFAULT,
                &factories, signer_from_settings(&settings).map_err(WorkspaceInitError::SignInit)?,
                &jj_lib::local_working_copy::NativeIgnoreWorkingCopyFactory,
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
        Command::ExportGit { destination, imported_history_only } => {
            if !imported_history_only { return Err(user_error("Export is limited to frozen imported history; pass --imported-history-only to explicitly exclude native worktree and native-only history")); }
            // Do not snapshot working-copy files or merge divergent operations.
            let workspace=helper.load_workspace()?;
            let loader=workspace.repo_loader();
            let heads=loader.op_heads_store().get_op_heads().await.map_err(user_error)?;
            let [head]=heads.as_slice() else {
                return Err(user_error("Repository has multiple or missing operation heads; resolve explicitly before export"));
            };
            let op=loader.load_operation(head).await.map_err(user_error)?;
            let repo=workspace.load_at(&op).await.map_err(user_error)?;
            if repo.store().backend_impl::<SliceBackend>().is_none(){
                return Err(user_error("Not a native SliceVCS repository"));
            }
            git_import::export(&repo,workspace.repo_path(),&helper.cwd().join(destination)).await.map_err(user_error)?;
            Ok(())
        }
        Command::Mirror { command } => {
            #[cfg(target_os="linux")]
            if let MirrorCommand::Remote{command:remote}=&command {
                use native_git::remote as transport;
                if !helper.is_at_head_operation(){return Err(user_error("Remote mirror requires current published operations"));}
                let repo_path=helper.workspace_loader()?.repo_path().to_path_buf();
                let mut writer=ui.stdout_formatter();
                let value=match remote{
                    RemoteMirrorCommand::Configure{url,local_path,reference,credential_helper}=>{
                        let local=local_path.as_ref().map(|p|helper.cwd().join(p));
                        let credential=credential_helper.as_ref().map(|p|helper.cwd().join(p));
                        serde_json::to_value(transport::configure(&repo_path,url.as_deref(),local.as_deref(),reference.clone(),credential.as_deref()).map_err(user_error)?)
                    }
                    RemoteMirrorCommand::Status=>serde_json::to_value(transport::status(&repo_path).map_err(user_error)?),
                    RemoteMirrorCommand::Enable=>serde_json::to_value(transport::set_enabled(&repo_path,true).map_err(user_error)?),
                    RemoteMirrorCommand::Disable=>serde_json::to_value(transport::set_enabled(&repo_path,false).map_err(user_error)?),
                    RemoteMirrorCommand::Outbox=>Ok(transport::outbox(&repo_path).map_err(user_error)?),
                    RemoteMirrorCommand::Worker{once,retry,interval_ms,timeout_secs}=>{
                        if !(100..=60_000).contains(interval_ms)||(*retry&& !*once)||!(1..=300).contains(timeout_secs){
                            return Err(user_error("Remote worker interval 100..60000 ms; timeout 1..300 seconds; --retry requires --once"));
                        }
                        loop{
                            let value=match transport::run_once(&repo_path,*timeout_secs,*retry).await{
                                Ok(outcome)=>serde_json::to_value(outcome).map_err(user_error)?,
                                Err(_)=>serde_json::json!({"state":"remote_worker_error","reason":"local_configuration_or_receipt_unavailable"}),
                            };
                            serde_json::to_writer(&mut writer,&value).map_err(user_error)?;
                            writer.write_all(b"\n").map_err(user_error)?;writer.flush().map_err(user_error)?;
                            if *once{return Ok(());}
                            std::thread::sleep(std::time::Duration::from_millis(*interval_ms));
                        }
                    }
                }.map_err(user_error)?;
                serde_json::to_writer(&mut writer,&value).map_err(user_error)?;
                writer.write_all(b"\n").map_err(user_error)?;
                return Ok(());
            }
            #[cfg(unix)]
            if let MirrorCommand::PinRead{bookmark,expected_operation,expected_head,path}=&command {
                if !helper.is_at_head_operation(){return Err(user_error("Pinned mirror read requires current published operation"));}
                let repo_path=helper.workspace_loader()?.repo_path().to_path_buf();
                let options=helper.settings().merge_options().map_err(user_error)?;
                let mut writer=ui.stdout_formatter();
                native_git::read_pinned(&repo_path,bookmark,expected_operation,expected_head,path,options,&mut writer).await.map_err(user_error)?;
                return Ok(());
            }
            #[cfg(target_os="linux")]
            if let MirrorCommand::Worker{once,retry,interval_ms,max_stage_bytes}=&command {
                if !helper.is_at_head_operation(){return Err(user_error("Mirror worker requires current published operations"));}
                if !(100..=60_000).contains(interval_ms)||(*retry&& !*once){return Err(user_error("Worker interval must be 100..60000 ms; --retry requires --once"));}
                if !(1..=4_u64*1024*1024*1024*1024).contains(max_stage_bytes){return Err(user_error("Worker max-stage-bytes outside 1..4TiB"));}
                let repo_path=helper.workspace_loader()?.repo_path().to_path_buf();
                let mut writer=ui.stdout_formatter();
                loop{
                    let options=helper.settings().merge_options().map_err(user_error)?;
                    let value=match native_git::worker::run_once(&repo_path,options,*max_stage_bytes,*retry).await {
                        Ok(v)=>serde_json::to_value(v).map_err(user_error)?,
                        Err(e) if *once=>return Err(user_error(e)),
                        Err(e)=>serde_json::json!({"state":"observation_error","error":e.to_string()}),
                    };
                    serde_json::to_writer(&mut writer,&value).map_err(user_error)?;
                    writer.write_all(b"\n").map_err(user_error)?;writer.flush().map_err(user_error)?;
                    if *once{return Ok(());}
                    std::thread::sleep(std::time::Duration::from_millis(*interval_ms));
                }
            }
            // Observer avoids workspace loading entirely: generic loading can
            // rebuild an index or refuse a concurrent native pool writer.
            if matches!(&command,MirrorCommand::Observe|MirrorCommand::Outbox|MirrorCommand::Watch{..}) {
                if !helper.is_at_head_operation(){return Err(user_error("Mirror observation uses current published operations only"));}
                let repo_path=helper.workspace_loader()?.repo_path().to_path_buf();
                let mut writer=ui.stdout_formatter();
                match command {
                    MirrorCommand::Observe=>serde_json::to_writer(&mut writer,&native_git::observe(&repo_path).await.map_err(user_error)?).map_err(user_error)?,
                    MirrorCommand::Outbox=>serde_json::to_writer(&mut writer,&native_git::outbox_status(&repo_path).map_err(user_error)?).map_err(user_error)?,
                    MirrorCommand::Watch{interval_ms,observations}=>{
                        if !(100..=60_000).contains(&interval_ms)||observations==Some(0){return Err(user_error("Watch interval must be 100..60000 ms and observations must be positive"));}
                        let mut done=0u64;
                        loop {
                            // In the foreground, stdout is intended for a service supervisor.
                            // An unavailable/conflicted operation is retried, never sent.
                            let value=match native_git::observe(&repo_path).await {
                                Ok(observation)=>serde_json::to_value(observation).map_err(user_error)?,
                                Err(e)=>serde_json::json!({"state":"observation_error","error":e.to_string(),"sender_supported":false}),
                            };
                            serde_json::to_writer(&mut writer,&value).map_err(user_error)?;
                            writer.write_all(b"\n").map_err(user_error)?;
                            writer.flush().map_err(user_error)?;
                            done=done.saturating_add(1);
                            if observations==Some(done){return Ok(());}
                            std::thread::sleep(std::time::Duration::from_millis(interval_ms));
                        }
                    }
                    _=>unreachable!(),
                }
                writer.write_all(b"\n").map_err(user_error)?;
                return Ok(());
            }
            // Policy-only control must work while native writers and both
            // supervised mirror workers run. Validate the native metadata
            // marker without instantiating a backend or taking its writer lease.
            if matches!(&command,MirrorCommand::Status|MirrorCommand::Enable|MirrorCommand::Disable){
                if !helper.is_at_head_operation(){return Err(user_error("Mirror policy uses current published operations only"));}
                let repo_path=helper.workspace_loader()?.repo_path().to_path_buf();
                native_git::validate_policy_root(&repo_path).map_err(user_error)?;
                let value=match command{
                    MirrorCommand::Status=>native_git::status(&repo_path),
                    MirrorCommand::Enable=>native_git::set_enabled(&repo_path,true),
                    MirrorCommand::Disable=>native_git::set_enabled(&repo_path,false),
                    _=>unreachable!(),
                }.map_err(user_error)?;
                let mut writer=ui.stdout_formatter();
                serde_json::to_writer(&mut writer,&value).map_err(user_error)?;
                writer.write_all(b"\n").map_err(user_error)?;
                return Ok(());
            }
            let workspace=helper.load_workspace()?;
            let loader=workspace.repo_loader();
            if loader.store().backend_impl::<SliceBackend>().is_none(){
                return Err(user_error("Not a native SliceVCS repository"));
            }
            let repo_path=workspace.repo_path();
            let value=match command {
                MirrorCommand::Configure{destination,bookmark,mode} =>{
                    use native_git::projection_policy::Projection;
                    let projection=match mode{MirrorMode::Full=>Projection::Full,MirrorMode::Gitignore=>Projection::Gitignore};
                    serde_json::to_value(native_git::configure(repo_path,workspace.workspace_root(),&helper.cwd().join(destination),bookmark,projection).map_err(user_error)?)
                },
                MirrorCommand::Add{force,commit,paths}=>{
                    if !force{return Err(user_error("mirror add requires -f")); }
                    serde_json::to_value(native_git::force_add(loader,repo_path,&commit,paths).await.map_err(user_error)?)
                },
                MirrorCommand::Status|MirrorCommand::Disable|MirrorCommand::Enable=>unreachable!(),
                MirrorCommand::Sync=>serde_json::to_value(native_git::sync(loader,repo_path).await.map_err(user_error)?),
                MirrorCommand::Observe|MirrorCommand::Outbox|MirrorCommand::Watch{..}=>unreachable!(),
                #[cfg(unix)]
                MirrorCommand::PinRead{..}=>unreachable!(),
                #[cfg(target_os="linux")]
                MirrorCommand::Worker{..}=>unreachable!(),
                #[cfg(target_os="linux")]
                MirrorCommand::Remote{..}=>unreachable!(),
            }.map_err(user_error)?;
            let mut writer=ui.stdout_formatter();
            serde_json::to_writer(&mut writer,&value).map_err(user_error)?;
            writer.write_all(b"\n").map_err(user_error)?;
            Ok(())
        }
        Command::ProjectAdd { destination, name, writable } => {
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
                &projection::Factory { writable }, name, Some(source.workspace_name())).await?;
            Ok(())
        }
        Command::ProjectWrite { path, source, replace, executable } => {
            // Load the control workspace without taking an implicit JJ snapshot.
            let workspace=helper.load_workspace()?;
            let wc=workspace.working_copy().downcast_ref::<projection::Projected>()
                .ok_or_else(||user_error("Not a projected workspace"))?;
            let path=RepoPath::from_internal_string(&path).map_err(user_error)?;
            let source=helper.cwd().join(source);
            if !std::fs::metadata(&source).map_err(user_error)?.is_file() {
                return Err(user_error("Source must be a regular file"));
            }
            let file=std::fs::File::open(source).map_err(user_error)?;
            wc.stage_file(path,projection::FileEdit::Put { source:file,replace,executable }).await.map_err(user_error)?;
            Ok(())
        }
        Command::ProjectRemove { path } => {
            let workspace=helper.load_workspace()?;
            let wc=workspace.working_copy().downcast_ref::<projection::Projected>()
                .ok_or_else(||user_error("Not a projected workspace"))?;
            let path=RepoPath::from_internal_string(&path).map_err(user_error)?;
            wc.stage_file(path,projection::FileEdit::Remove).await.map_err(user_error)?;
            Ok(())
        }
        Command::ProjectOverlayStatus => {
            let workspace=helper.load_workspace()?;
            let wc=workspace.working_copy().downcast_ref::<projection::Projected>()
                .ok_or_else(||user_error("Not a projected workspace"))?;
            let (baseline,overlay)=wc.overlay_roots().map_err(user_error)?;
            let mut writer=ui.stdout_formatter();
            serde_json::to_writer(&mut writer,&serde_json::json!({"baseline":baseline,"overlay":overlay})).map_err(user_error)?;
            writer.write_all(b"\n").map_err(user_error)?;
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
        Command::RetentionInventory { max_objects, max_verified_bytes } => {
            if !helper.is_at_head_operation() {
                return Err(user_error("Retention inventory uses every published operation head; --at-op is unsupported"));
            }
            let workspace = helper.load_workspace()?;
            let inventory = retention::inventory(workspace.repo_loader(), max_objects, max_verified_bytes)
                .await.map_err(user_error)?;
            // No partial JSON is emitted on traversal failure.
            let mut writer = ui.stdout_formatter();
            serde_json::to_writer(&mut writer, &inventory).map_err(user_error)?;
            writer.write_all(b"\n").map_err(user_error)?;
            Ok(())
        }
        Command::RefState { name } => {
            let workspace = helper.load_workspace()?;
            let result = ref_publication::state(workspace.repo_loader(), &name).await.map_err(user_error)?;
            let mut writer = ui.stdout_formatter();
            serde_json::to_writer(&mut writer, &result).map_err(user_error)?;
            writer.write_all(b"\n").map_err(user_error)?;
            Ok(())
        }
        Command::PublishRef { name, expected_operation, expected_head, target, request_id } => {
            let workspace = helper.load_workspace()?;
            let result = ref_publication::publish(workspace.repo_loader(), name, expected_operation, expected_head, target, request_id).await.map_err(user_error)?;
            let mut writer = ui.stdout_formatter();
            serde_json::to_writer(&mut writer, &result).map_err(user_error)?;
            writer.write_all(b"\n").map_err(user_error)?;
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
            let Some(backend)=store.backend_impl::<SliceBackend>() else {return Err(user_error("Not a native SliceVCS repository"));};
            let mut roots=Vec::new();
            for s in [before,after]{
                let id=CommitId::try_from_hex(&s).filter(|id|id.as_bytes().len()==store.commit_id_length()).ok_or_else(||user_error("Expected full native commit ID (not a prefix or Git ID)"))?;
                if !repo.index().has_id(&id).await.map_err(user_error)?{return Err(user_error("Commit not indexed in the published operation"));}
                let commit=store.get_commit_async(&id).await.map_err(user_error)?;
                let root=commit.tree().tree_ids().as_resolved().cloned().ok_or_else(||user_error("Unresolved conflict tree unsupported by metadata diff"))?;
                roots.push(root);
            }
            let mut writer=ui.stdout_formatter();
            metadata_diff::diff(backend,&roots[0],&roots[1],max_changes,&mut writer).await.map_err(user_error)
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
        Command::OverlayInit { commit_id,directory,bookmark } => {
            let repo=helper.workspace_loader()?.repo_path().to_path_buf();
            let options=helper.settings().merge_options().map_err(user_error)?;
            pooled_overlay::init(&repo,&helper.cwd().join(directory),&commit_id,options,bookmark).await.map_err(user_error)
        }
        #[cfg(unix)]
        Command::OverlayPublish { directory,message,request_id } => {
            let repo=helper.workspace_loader()?.repo_path().to_path_buf();
            let options=helper.settings().merge_options().map_err(user_error)?;
            let overlay=pooled_overlay::Overlay::open(&repo,&helper.cwd().join(directory),options).await.map_err(user_error)?;
            let prepared=overlay.prepare().await.map_err(user_error)?;
            // All shared pool leases owned by this command have been dropped.
            // The independent staging lock survives; now ordinary workspace
            // load acquires the nonblocking exclusive pool writer admission.
            let workspace=helper.load_workspace()?;
            let result=ref_publication::publish_overlay(workspace.repo_loader(),&repo,prepared,message,request_id).await.map_err(user_error)?;
            let mut writer=ui.stdout_formatter();
            serde_json::to_writer(&mut writer,&result).map_err(user_error)?;
            writer.write_all(b"\n").map_err(user_error)?;
            Ok(())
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
        Command::ProjectMount { mountpoint,writable } => {
            let workspace = helper.load_workspace()?;
            let wc = workspace.working_copy().downcast_ref::<projection::Projected>()
                .ok_or_else(|| user_error("Not a projected workspace"))?;
            let view = wc.projection();
            let path = helper.cwd().join(mountpoint);
            // The FUSE loop must not nest the CLI's async executor.
            std::thread::spawn(move || projection_fuse::mount_mode(view, &path,writable))
                .join().map_err(|_| user_error("Projection mount thread panicked"))?
                .map_err(user_error)?;
            Ok(())
        }
    }
}
// The pinned upstream util gc calls op_store().gc() BEFORE backend.gc().
// A refusing SliceBackend alone cannot protect the operation log. Intercept
// native maintenance before workspace_helper() snapshots/reconciles anything.
async fn guard_native_maintenance(
    ui: &mut Ui,
    helper: &CommandHelper,
    dispatch: jj_cli::cli_util::BoxedAsyncCliDispatch<'_>,
) -> Result<(), CommandError> {
    let destructive = matches!(
        helper.matches().subcommand().and_then(|(outer, args)|
            args.subcommand_name().map(|inner| (outer, inner))),
        Some(("util", "gc") | ("operation" | "op", "abandon"))
    );
    if destructive {
        let workspace = helper.load_workspace()?;
        if workspace.repo_loader().store().backend_impl::<SliceBackend>().is_some() {
            return Err(jj_cli::command_error::user_error(
                "Native GC and operation-history pruning are disabled until retention and reader safety are qualified; use retention-inventory for a read-only audit"
            ));
        }
    }
    let result = dispatch.call(ui, helper).await;
    // A test aid: how many times the command opened file content.
    if std::env::var_os("SLICEVCS_REPORT_CONTENT_READS").is_some_and(|value| value == "1") {
        use std::io::Write as _;
        // A failed write does not change the result of the command.
        let _ = writeln!(ui.stderr(), "slicevcs: content_reads={}", backend::content_reads());
    }
    result
}

fn main() -> std::process::ExitCode {
    let mut factories = StoreFactories::empty();
    factories.add_backend(SliceBackend::NAME, Box::new(|_, path| Ok(Box::new(SliceBackend::load(path)?))));
    let mut wc_factories = jj_lib::workspace::WorkingCopyFactories::new();
    wc_factories.insert(jj_lib::local_working_copy::LocalWorkingCopy::NATIVE_IGNORE_NAME.to_owned(),
        Box::new(jj_lib::local_working_copy::NativeIgnoreWorkingCopyFactory));
    wc_factories.insert(projection::NAME.to_owned(), Box::new(projection::Factory { writable: false }));
    wc_factories.insert(projection::WRITABLE_NAME.to_owned(),Box::new(projection::Factory { writable:true }));
    CliRunner::init().name("slicevcs").version(env!("CARGO_PKG_VERSION")).add_store_factories(factories)
        .add_working_copy_factories(wc_factories).add_dispatch_hook(guard_native_maintenance).add_subcommand(run_command).run().into()
}
