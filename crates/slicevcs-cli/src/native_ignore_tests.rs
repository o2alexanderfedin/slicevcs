use jj_lib::config::{ConfigLayer, ConfigSource, StackedConfig};
use jj_lib::default_backend_factories::default_store_initializers;
use jj_lib::fsmonitor::FsmonitorSettings;
use jj_lib::gitignore::GitIgnoreFile;
use jj_lib::local_working_copy::{LocalWorkingCopy, LocalWorkingCopyFactory, LockedLocalWorkingCopy, NativeIgnoreWorkingCopyFactory};
use jj_lib::matchers::{EverythingMatcher, NothingMatcher};
use jj_lib::ref_name::WorkspaceName;
use jj_lib::repo_path::RepoPath;
use jj_lib::settings::UserSettings;
use jj_lib::signing_factory::signer_from_settings;
use jj_lib::store_factories::StoreInitializers;
use jj_lib::working_copy::{SnapshotOptions, WorkingCopyFactory};
use jj_lib::workspace::Workspace;
use std::{fs, path::{Path, PathBuf}};

pub(crate) fn settings() -> UserSettings {
    let mut config = StackedConfig::with_defaults();
    config.extend_layers(jj_cli::config::default_config_layers());
    let layer = ConfigLayer::parse(ConfigSource::User,
        "[user]\nname = 'Fixture'\nemail = 'fixture@example.invalid'\n[operation]\nhostname = 'fixture'\nusername = 'fixture'\n")
        .unwrap();
    config.add_layer(layer);
    UserSettings::from_config_and_home_dir(config, None).unwrap()
}

pub(crate) async fn fixture(root: &Path, factory: &dyn WorkingCopyFactory) -> (Workspace, std::sync::Arc<jj_lib::repo::ReadonlyRepo>) {
    let settings = settings();
    let stores = StoreInitializers {
        backend: &|_, p| Ok(Box::new(crate::backend::SliceBackend::init(p, false)?)),
        ..default_store_initializers()
    };
    Workspace::init_with_factories(&settings, root, WorkspaceName::DEFAULT, &stores,
        signer_from_settings(&settings).unwrap(), factory).await.unwrap()
}

fn path(value: &str) -> &RepoPath {
    RepoPath::from_internal_string(value).unwrap()
}

#[test]
fn native_ignore_rescans_subtree_for_ignore_file_only_notification() {
    futures::executor::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let (workspace, repo) = fixture(&root, &NativeIgnoreWorkingCopyFactory).await;
        fs::create_dir(root.join("nested")).unwrap();
        fs::write(root.join("nested/.slicevcsignore"), "*.ignored\n").unwrap();
        fs::write(root.join("nested/file.ignored"), "retained on disk").unwrap();
        fs::write(root.join("nested/.gitignore"), "*.ignored\n").unwrap();

        let mut locked = workspace.working_copy().start_mutation().await.unwrap();
        locked.downcast_mut::<LockedLocalWorkingCopy>().unwrap().replace_fsmonitor_settings(
            FsmonitorSettings::Test { changed_files: vec![
                PathBuf::from("nested/.slicevcsignore"),
                PathBuf::from("nested/file.ignored"),
                PathBuf::from("nested/.gitignore"),
            ]});
        let opts = SnapshotOptions {
            base_ignores: GitIgnoreFile::empty(),
            progress: None,
            start_tracking_matcher: &EverythingMatcher,
            force_tracking_matcher: &NothingMatcher,
            max_new_file_size: u64::MAX,
        };
        let (tree, _) = locked.snapshot(&opts).await.unwrap();
        assert!(tree.path_value(path("nested/file.ignored")).await.unwrap().into_resolved().unwrap().is_none());
        let wc = locked.finish(repo.op_id().clone()).await.unwrap();

        // The monitor reports only a changed rule file, not the file whose
        // ignore status changed. Native capture must revisit that directory.
        fs::write(root.join("nested/.slicevcsignore"), "").unwrap();
        let mut locked = wc.start_mutation().await.unwrap();
        locked.downcast_mut::<LockedLocalWorkingCopy>().unwrap().replace_fsmonitor_settings(
            FsmonitorSettings::Test { changed_files: vec![PathBuf::from("nested/.slicevcsignore")] });
        let (tree, _) = locked.snapshot(&opts).await.unwrap();
        assert!(tree.path_value(path("nested/file.ignored")).await.unwrap().into_resolved().unwrap().is_some());
    });
}

#[test]
fn legacy_reader_opened_before_migration_cannot_snapshot_after_marker_change() {
    futures::executor::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let (workspace, _repo) = fixture(&root, &LocalWorkingCopyFactory {}).await;
        let wc = workspace.working_copy().downcast_ref::<LocalWorkingCopy>().unwrap();
        wc.enable_native_ignore().unwrap();
        assert!(workspace.working_copy().start_mutation().await.is_err());
        assert_eq!(fs::read_to_string(root.join(".jj/working_copy/type")).unwrap(), LocalWorkingCopy::NATIVE_IGNORE_NAME);
    });
}

/// A commit on the root commit whose root tree is an unresolved conflict.
pub(crate) async fn conflicted_commit(repo: &std::sync::Arc<jj_lib::repo::ReadonlyRepo>) -> jj_lib::commit::Commit {
    use jj_lib::backend::{self, ChangeId, CopyId, MillisSinceEpoch, Signature, Timestamp, TreeValue};
    use jj_lib::{merge::Merge, repo::Repo as _, repo_path::RepoPathComponentBuf};
    let store = repo.store();
    let mut trees = Vec::new();
    for content in ["left", "base", "right"] {
        let mut input = futures::io::Cursor::new(content.as_bytes());
        let id = store.write_file(path("f"), &mut input).await.unwrap();
        let value = TreeValue::File { id, executable: false, copy_id: CopyId::placeholder() };
        let tree = backend::Tree::from_sorted_entries(vec![(RepoPathComponentBuf::new("f".to_owned()).unwrap(), value)]);
        trees.push(store.write_tree(RepoPath::root(), tree).await.unwrap().id().clone());
    }
    let signature = Signature { name: "Fixture".into(), email: "fixture@example.invalid".into(),
        timestamp: Timestamp { timestamp: MillisSinceEpoch(1000), tz_offset: 0 } };
    store.write_commit(backend::Commit {
        parents: vec![store.root_commit_id().clone()], predecessors: vec![], root_tree: Merge::from_vec(trees),
        conflict_labels: Merge::resolved(String::new()), change_id: ChangeId::from_bytes(&[7; 16]),
        description: "conflict".into(), author: signature.clone(), committer: signature, secure_sig: None,
    }, None).await.unwrap()
}
