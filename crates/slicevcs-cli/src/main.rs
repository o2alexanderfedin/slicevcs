//! SliceVCS command-line entry point. Upstream Jujutsu supplies VCS semantics.
use jj_cli::{cli_util::{CliRunner, CommandHelper}, command_error::CommandError, ui::Ui};
use jj_lib::{repo_path::RepoPath, ref_name::WorkspaceName, signing_factory::signer_from_settings,
    store_factories::StoreFactories, workspace::{Workspace, WorkspaceInitError}};
use backend::SliceBackend;
mod backend;
mod store_format;
#[cfg(test)]
mod git_source;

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
    CliRunner::init().name("slicevcs").add_store_factories(factories)
        .add_working_copy_factories(wc_factories).add_subcommand(run_command).run().into()
}
