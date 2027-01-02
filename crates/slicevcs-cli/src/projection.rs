//! Projected working-copy foundation. Jujutsu owns history; SliceFS owns
//! file manifests/chunks. Writable mode stages whole-file edits as immutable
//! overlay roots; writable FUSE callbacks consume this same staging contract.
use std::{fs, io::{self, Read, Write}, path::{Path, PathBuf}, sync::{Arc, Mutex}};
use async_trait::async_trait;
use jj_core::object_id::ObjectId;
use jj_lib::{
    backend::{CopyId, TreeId, TreeValue, FileId},
    commit::Commit,
    merged_tree::MergedTree,
    merged_tree_builder::MergedTreeBuilder,
    op_store::OperationId,
    ref_name::{WorkspaceName, WorkspaceNameBuf},
    repo_path::{RepoPath, RepoPathBuf},
    settings::UserSettings,
    store::Store,
    working_copy::{
        WorkingCopy, WorkingCopyFactory, LockedWorkingCopy, WorkingCopyStateError,
        SnapshotOptions, SnapshotError, SnapshotStats, CheckoutStats, CheckoutError, ResetError,
    },
};
use serde::{Deserialize, Serialize};
use slicefs::content;
use slicefs_traits::ObjectKey;
use crate::backend::SliceBackend;

pub const NAME: &str = "slice-projected-readonly-v1";
pub const WRITABLE_NAME: &str = "slice-projected-writable-v1";
const STATE: &str = "projection.json";

fn wc_err(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> WorkingCopyStateError {
    WorkingCopyStateError { message: "Projected working-copy state error".into(), err: e.into() }
}
fn unsupported(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, message.to_owned())
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    version: u8,
    tree: String,
    operation: String,
    workspace: String,
    // Version 2 is explicitly opt-in and rejected by older readers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    overlay: Option<String>,
}
fn read_state(state_path: &Path) -> io::Result<State> {
    let mut bytes = Vec::new();
    fs::File::open(state_path.join(STATE))?.take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 { return Err(io::Error::new(io::ErrorKind::InvalidData, "oversized projection state")); }
    let state: State = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if !matches!(state.version, 1 | 2) || state.workspace.is_empty()
        || (state.version == 1 && state.overlay.is_some()) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid projection state"));
    }
    Ok(state)
}
fn tree_id(store: &Store, state: &State) -> io::Result<TreeId> {
    parse_tree_id(store, &state.tree)
}
fn parse_tree_id(store: &Store, text: &str) -> io::Result<TreeId> {
    let id = TreeId::try_from_hex(text).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid root tree id"))?;
    if id.as_bytes().len() != store.backend().empty_tree_id().as_bytes().len() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "wrong root tree id length"));
    }
    Ok(id)
}
fn save_state(state_path: &Path, state: &State) -> io::Result<()> {
    // One atomic replacement for root, operation, and workspace name.
    let mut file = tempfile::NamedTempFile::new_in(state_path)?;
    serde_json::to_writer(file.as_file_mut(), state).map_err(io::Error::other)?;
    file.as_file_mut().flush()?;
    file.as_file().sync_all()?;
    file.persist(state_path.join(STATE)).map_err(|e| e.error)?;
    fs::File::open(state_path)?.sync_all()
}

pub struct Projected {
    state_path: PathBuf,
    workspace_path: PathBuf,
    operation: OperationId,
    name: WorkspaceNameBuf,
    tree: MergedTree,
    writable: bool,
    overlay: Option<MergedTree>,
    patterns: Vec<RepoPathBuf>,
}
impl Projected {
    fn load(store: Arc<Store>, workspace_path: PathBuf, state_path: PathBuf, writable: bool) -> Result<Self, WorkingCopyStateError> {
        let state = read_state(&state_path).map_err(wc_err)?;
        if (state.version == 2) != writable {
            return Err(wc_err(io::Error::new(io::ErrorKind::InvalidData, "projection mode/state version mismatch")));
        }
        let id = tree_id(&store, &state).map_err(wc_err)?;
        let overlay = state.overlay.as_deref().map(|text| parse_tree_id(&store, text)
            .map(|id| MergedTree::resolved(store.clone(), id))).transpose().map_err(wc_err)?;
        let operation = OperationId::try_from_hex(&state.operation)
            .filter(|id| !id.as_bytes().is_empty())
            .ok_or_else(|| wc_err(io::Error::new(io::ErrorKind::InvalidData, "invalid operation id")))?;
        Ok(Self {
            state_path, workspace_path, operation,
            name: state.workspace.into(),
            tree: MergedTree::resolved(store, id),
            writable, overlay,
            patterns: vec![RepoPathBuf::root()],
        })
    }

    fn save(&self) -> Result<(), WorkingCopyStateError> {
        let id = self.tree.tree_ids().as_resolved().ok_or_else(|| wc_err(unsupported("conflicted roots are not supported by this projection")))?;
        let overlay = self.overlay.as_ref().map(|tree| tree.tree_ids().as_resolved().map(|id| id.hex())
            .ok_or_else(|| wc_err(unsupported("unresolved overlay tree")))).transpose()?;
        save_state(&self.state_path, &State {
            version: if self.writable { 2 } else { 1 }, tree: id.hex(), operation: self.operation.hex(), workspace: self.name.as_str().into(), overlay,
        }).map_err(wc_err)
    }

    // Do not silently ignore local writes. The control directory must contain
    // only .jj; edits to writable projections go through explicit stage APIs.
    fn ensure_control_only(&self) -> Result<(), WorkingCopyStateError> {
        for entry in fs::read_dir(&self.workspace_path).map_err(wc_err)? {
            if entry.map_err(wc_err)?.file_name() != ".jj" {
                return Err(wc_err(unsupported("unexpected file in projected workspace control directory")));
            }
        }
        Ok(())
    }

    fn lock_mutation(&self) -> Result<(Self, fs::File), WorkingCopyStateError> {
        let lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
            .open(self.state_path.join("projection.lock")).map_err(wc_err)?;
        lock.lock().map_err(wc_err)?;
        let wc = Projected::load(self.tree.store().clone(), self.workspace_path.clone(), self.state_path.clone(), self.writable)?;
        wc.ensure_control_only()?;
        Ok((wc, lock))
    }

    /// Stage one regular file replacement/creation/deletion. Publication is
    /// separate: the ordinary JJ snapshot observes and integrates this root.
    /// No local checkout, recursive removal, symlink following, or implicit
    /// directory replacement. The old on-disk root is intact if staging fails.
    pub async fn stage_file(&self, path: &RepoPath, edit: FileEdit) -> Result<(),WorkingCopyStateError> {
        self.stage_file_at(path,edit,None).await.map(|_| ())
    }

    /// Compare and publish under the same interprocess mutation lock. A mount
    /// may never overwrite a newer revision or overlay using an older handle.
    async fn stage_file_at(&self, path: &RepoPath, edit: FileEdit, expected: Option<(&TreeId,&str)>) -> Result<TreeId,WorkingCopyStateError> {
        let (mut wc, _lock) = self.lock_mutation()?;
        if !wc.writable { return Err(wc_err(unsupported("project-add --writable is required for staging edits"))); }
        validate_edit_path(path).map_err(wc_err)?;
        let base = wc.overlay.as_ref().unwrap_or(&wc.tree).clone();
        if expected.is_some_and(|(id,op)| base.tree_ids().as_resolved() != Some(id) || wc.operation.hex() != op) {
            return Err(wc_err(io::Error::new(io::ErrorKind::WouldBlock,"stale projection generation")));
        }
        // Ensure no implicit replacement of an ancestor file, symlink or
        // Gitlink by a directory. Missing ancestors may be created.
        for ancestor in path.ancestors().skip(1).filter(|p| !p.is_root()) {
            let value = base.path_value(ancestor).await.map_err(wc_err)?.into_resolved()
                .map_err(|_| wc_err(unsupported("conflicted parent path")))?;
            if !matches!(value, None | Some(TreeValue::Tree(_))) {
                return Err(wc_err(unsupported("parent is not a directory")));
            }
        }
        let existing = base.path_value(path).await.map_err(wc_err)?.into_resolved()
            .map_err(|_| wc_err(unsupported("conflicted target path")))?;
        if matches!(existing, Some(ref v) if !matches!(v, TreeValue::File { .. })) {
            return Err(wc_err(unsupported("only regular files may be edited or removed")));
        }
        let replacement = match edit {
            FileEdit::Put { source, replace, executable } => {
                if existing.is_some() && !replace { return Err(wc_err(io::Error::new(io::ErrorKind::AlreadyExists, "target exists; pass --replace explicitly"))); }
                let inherited_exec = matches!(&existing, Some(TreeValue::File { executable: true, .. }));
                let copy_id = if let Some(TreeValue::File { copy_id, .. }) = existing { copy_id } else { CopyId::placeholder() };
                if !source.metadata().map_err(wc_err)?.is_file() {return Err(wc_err(unsupported("input must be a regular file")));}
                let mut reader=futures::io::AllowStdIo::new(source);
                let id=base.store().write_file(path,&mut reader).await.map_err(wc_err)?;
                Some(TreeValue::File { id, executable: executable || inherited_exec, copy_id })
            }
            FileEdit::Remove => {
                if existing.is_none() { return Err(wc_err(io::Error::new(io::ErrorKind::NotFound,"target does not exist"))); }
                None
            }
        };
        let mut builder=MergedTreeBuilder::new(base);
        builder.set_or_remove(path.to_owned(),replacement);
        let next=builder.write_tree().await.map_err(wc_err)?;
        wc.publish_changed_tree(path,next).await
    }

    // Rename only sibling regular files. Both names are validated against the
    // very same locked root, and neither mutation may publish independently.
    #[cfg(unix)]
    async fn rename_file_at(&self, from: &RepoPath, to: &RepoPath,
        expected: (&TreeId,&str)) -> Result<TreeId,WorkingCopyStateError> {
        let (mut wc,_lock)=self.lock_mutation()?;
        if !wc.writable {return Err(wc_err(unsupported("project-add --writable is required for renames")));}
        validate_edit_path(from).map_err(wc_err)?;
        validate_edit_path(to).map_err(wc_err)?;
        if from.parent()!=to.parent() {return Err(wc_err(unsupported("only sibling regular-file renames are supported")));}
        let base=wc.overlay.as_ref().unwrap_or(&wc.tree).clone();
        if base.tree_ids().as_resolved()!=Some(expected.0) || wc.operation.hex()!=expected.1 {
            return Err(wc_err(io::Error::new(io::ErrorKind::WouldBlock,"stale projection generation")));
        }
        for ancestor in from.ancestors().skip(1).filter(|p|!p.is_root()) {
            let value=base.path_value(ancestor).await.map_err(wc_err)?.into_resolved()
                .map_err(|_|wc_err(unsupported("conflicted parent path")))?;
            if !matches!(value,Some(TreeValue::Tree(_))) {
                return Err(wc_err(unsupported("rename parent is not a directory")));
            }
        }
        let source=base.path_value(from).await.map_err(wc_err)?.into_resolved()
            .map_err(|_|wc_err(unsupported("conflicted source path")))?
            .ok_or_else(||wc_err(io::Error::new(io::ErrorKind::NotFound,"rename source does not exist")))?;
        if !matches!(&source,TreeValue::File{..}) {return Err(wc_err(unsupported("rename source must be a regular file")));}
        if from==to {return Ok(expected.0.clone());}
        let target=base.path_value(to).await.map_err(wc_err)?.into_resolved()
            .map_err(|_|wc_err(unsupported("conflicted target path")))?;
        if !matches!(target,None|Some(TreeValue::File{..})) {
            return Err(wc_err(unsupported("rename target may only be absent or a regular file")));
        }
        // Preserve the source's exact content ID, executable bit and copy ID.
        // No file payload is copied and the overwritten target's old tree
        // remains available. Both edits become one immutable tree root.
        let mut builder=MergedTreeBuilder::new(base);
        builder.set_or_remove(from.to_owned(),None);
        builder.set_or_remove(to.to_owned(),Some(source));
        let next=builder.write_tree().await.map_err(wc_err)?;
        wc.publish_changed_tree(from,next).await
    }

    async fn publish_changed_tree(&mut self,path:&RepoPath,next:MergedTree)->Result<TreeId,WorkingCopyStateError> {
        // The backend syncs file manifests before return. Legacy tree objects
        // need explicit sync of rewritten ancestor entries before the state
        // points at them; v4 packed tree writes already sync data/index.
        let backend=next.store().backend_impl::<SliceBackend>().ok_or_else(||wc_err(unsupported("not a native SliceVCS backend")))?;
        for ancestor in path.ancestors().skip(1) {
            match next.path_value(ancestor).await.map_err(wc_err)?.into_resolved()
                .map_err(|_| wc_err(unsupported("conflicted rewritten ancestor")))? {
                Some(TreeValue::Tree(id)) => backend.sync_projected_tree(&id).map_err(wc_err)?,
                None => {}, // Removing the last file prunes empty ancestors.
                _ => return Err(wc_err(unsupported("rewritten ancestor is not a tree"))),
            }
        }
        let root=next.tree_ids().as_resolved().cloned().ok_or_else(||wc_err(unsupported("unresolved staged tree")))?;
        self.overlay = if next.tree_ids_and_labels() == self.tree.tree_ids_and_labels() { None } else { Some(next) };
        self.save()?;
        Ok(root)
    }

    /// Inspect local staged state without creating a VCS operation.
    pub fn overlay_roots(&self) -> Result<(String,Option<String>),WorkingCopyStateError> {
        let (wc,_lock)=self.lock_mutation()?;
        Ok((wc.tree.tree_ids().as_resolved().ok_or_else(||wc_err(unsupported("unresolved baseline")))?.hex(),
            wc.overlay.as_ref().map(|tree| tree.tree_ids().as_resolved().map(|id|id.hex())
                .ok_or_else(||wc_err(unsupported("unresolved overlay")))).transpose()?))
    }

    pub fn projection(&self) -> Projection {
        Projection { store: self.tree.store().clone(), root: ProjectionRoot::Workspace { state: self.state_path.clone(), control: self.workspace_path.clone() }, refreshed: Arc::default() }
    }
}

pub enum FileEdit { Put { source: fs::File, replace: bool, executable: bool }, Remove }
fn validate_edit_path(path: &RepoPath) -> io::Result<()> {
    if path.is_root() { return Err(io::Error::new(io::ErrorKind::InvalidInput,"cannot edit the root")); }
    for component in path.components() {
        let name=component.to_fs_name().map_err(io::Error::other)?;
        if matches!(name,".jj"|".git") { return Err(io::Error::new(io::ErrorKind::InvalidInput,"reserved projection path")); }
    }
    Ok(())
}

pub struct Factory { pub writable: bool }
impl WorkingCopyFactory for Factory {
    fn init_working_copy(&self, store: Arc<Store>, workspace_path: PathBuf, state_path: PathBuf,
        operation: OperationId, name: WorkspaceNameBuf, _: &UserSettings) -> Result<Box<dyn WorkingCopy>, WorkingCopyStateError> {
        let wc = Projected { state_path, workspace_path, operation, name,
            tree: store.empty_merged_tree(), writable: self.writable, overlay: None, patterns: vec![RepoPathBuf::root()] };
        wc.ensure_control_only()?;
        wc.save()?;
        Ok(Box::new(wc))
    }
    fn load_working_copy(&self, store: Arc<Store>, workspace_path: PathBuf, state_path: PathBuf,
        _: &UserSettings) -> Result<Box<dyn WorkingCopy>, WorkingCopyStateError> {
        Ok(Box::new(Projected::load(store, workspace_path, state_path, self.writable)?))
    }
}
#[async_trait(?Send)]
impl WorkingCopy for Projected {
    fn name(&self) -> &str { if self.writable { WRITABLE_NAME } else { NAME } }
    fn workspace_name(&self) -> &WorkspaceName { &self.name }
    fn operation_id(&self) -> &OperationId { &self.operation }
    fn tree(&self) -> Result<&MergedTree, WorkingCopyStateError> { Ok(&self.tree) }
    fn sparse_patterns(&self) -> Result<&[RepoPathBuf], WorkingCopyStateError> { Ok(&self.patterns) }
    // `status` and `diff` show the overlay of a writable projection and leave it staged.
    fn keeps_staged_edits(&self) -> bool { self.writable }
    async fn start_mutation(&self) -> Result<Box<dyn LockedWorkingCopy>, WorkingCopyStateError> {
        // Reload under the process lock. No stale writer may publish a root.
        let (wc, lock) = self.lock_mutation()?;
        Ok(Box::new(Locked {
            old_tree: wc.tree.clone(), old_operation: wc.operation.clone(), wc, _lock: lock,
        }))
    }
}
struct Locked { wc: Projected, old_tree: MergedTree, old_operation: OperationId, _lock: fs::File }
impl Locked {
    fn select(&mut self, commit: &Commit) -> Result<(), WorkingCopyStateError> {
        self.wc.ensure_control_only()?;
        if self.wc.overlay.is_some() { return Err(wc_err(unsupported("pending overlay; snapshot edits before selecting another revision"))); }
        let tree = commit.tree();
        if tree.tree_ids().as_resolved().is_none() {
            return Err(wc_err(unsupported("unresolved root: projection supports resolved trees only")));
        }
        self.wc.tree = tree;
        Ok(())
    }
}
#[async_trait]
impl LockedWorkingCopy for Locked {
    fn old_operation_id(&self) -> &OperationId { &self.old_operation }
    fn old_tree(&self) -> &MergedTree { &self.old_tree }
    fn staged_tree(&self) -> Option<&MergedTree> { self.wc.overlay.as_ref() }
    async fn snapshot(&mut self, _: &SnapshotOptions) -> Result<(MergedTree, SnapshotStats), SnapshotError> {
        self.wc.ensure_control_only()?;
        if let Some(overlay) = self.wc.overlay.take() {
            // Only in memory until finish(); if the repo transaction fails,
            // the previous staged root remains available after reopening.
            self.wc.tree = overlay;
        }
        Ok((self.wc.tree.clone(), SnapshotStats::default()))
    }
    async fn check_out(&mut self, commit: &Commit) -> Result<CheckoutStats, CheckoutError> {
        self.select(commit)?;
        // No physical file was created/removed/updated. The root is published
        // only in finish(), atomically with the operation id.
        Ok(CheckoutStats::default())
    }
    fn rename_workspace(&mut self, name: WorkspaceNameBuf) { self.wc.name = name; }
    async fn reset(&mut self, commit: &Commit) -> Result<(), ResetError> {
        // reset is not checkout: it must leave existing file contents alone.
        // A different baseline needs a write overlay; fail rather than hide changes.
        if self.wc.overlay.is_some() || self.wc.tree.tree_ids_and_labels() != commit.tree().tree_ids_and_labels() {
            return Err(wc_err(unsupported("reset to a different tree requires a writable overlay")).into());
        }
        Ok(())
    }
    async fn recover(&mut self, commit: &Commit) -> Result<(), ResetError> {
        self.select(commit)?;
        Ok(())
    }
    fn sparse_patterns(&self) -> Result<&[RepoPathBuf], WorkingCopyStateError> { self.wc.sparse_patterns() }
    async fn set_sparse_patterns(&mut self, patterns: Vec<RepoPathBuf>) -> Result<CheckoutStats, CheckoutError> {
        if patterns != self.wc.patterns {
            return Err(wc_err(unsupported("sparse patterns not supported; the entire namespace is projected")).into());
        }
        Ok(CheckoutStats::default())
    }
    async fn finish(mut self: Box<Self>, operation_id: OperationId) -> Result<Box<dyn WorkingCopy>, WorkingCopyStateError> {
        if self.wc.overlay.is_some() { return Err(wc_err(unsupported("pending overlay must be snapshotted before finishing mutation"))); }
        self.wc.operation = operation_id;
        self.wc.save()?;
        // File lock drops after durable publication.
        let Locked { wc, _lock, .. } = *self;
        drop(_lock);
        Ok(Box::new(wc))
    }
}

/// The same path/range interface used by the CLI probe and the FUSE adapter.
/// Nodes pin an immutable tree id; a new root lookup sees a newly published id.
#[derive(Clone)]
enum ProjectionRoot { Workspace { state: PathBuf, control: PathBuf }, Fixed(TreeId) }
#[derive(Clone)]
pub struct Projection {
    pub store: Arc<Store>,
    root: ProjectionRoot,
    refreshed: Arc<Mutex<Option<RefreshedChunks>>>,
}
// A separately opened read-only inventory must keep its private scratch alive.
// GC remains disabled; immutable objects from an earlier root remain readable.
struct RefreshedChunks { chunks: chunk_store::ChunkStore, _scratch: tempfile::TempDir }
impl Projection {
    /// A fixed immutable tree does not publish a working-copy operation.
    /// GC remains disabled in the current store format.
    #[cfg(unix)]
    pub fn fixed(store: Arc<Store>, id: TreeId) -> io::Result<Self> {
        if store.backend_impl::<SliceBackend>().is_none() {
            return Err(unsupported("not the SliceFS content backend"));
        }
        if id.as_bytes().len() != store.backend().empty_tree_id().as_bytes().len() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "wrong root tree id length"));
        }
        Ok(Self { store, root: ProjectionRoot::Fixed(id), refreshed: Arc::default() })
    }
    #[cfg(unix)]
    pub fn require_writable(&self) -> io::Result<()> {
        let ProjectionRoot::Workspace { state, .. } = &self.root else { return Err(unsupported("fixed revision is immutable")); };
        if read_state(state)?.version != 2 { return Err(unsupported("project-add --writable is required")); }
        Ok(())
    }
    #[cfg(unix)]
    pub fn generation(&self) -> io::Result<(TreeId,String)> {
        let ProjectionRoot::Workspace { state, .. } = &self.root else { return Err(unsupported("fixed revision")); };
        let state=read_state(state)?;
        let baseline=tree_id(&self.store,&state)?;
        let active=state.overlay.as_deref().map(|s|parse_tree_id(&self.store,s)).transpose()?.unwrap_or(baseline);
        Ok((active,state.operation))
    }
    #[cfg(unix)]
    pub async fn stage_at(&self, root: &TreeId, operation: &str, path: &RepoPath, edit: FileEdit) -> io::Result<TreeId> {
        self.require_writable()?;
        let ProjectionRoot::Workspace { state, control } = &self.root else { return Err(unsupported("fixed revision")); };
        let wc=Projected::load(self.store.clone(),control.clone(),state.clone(),true).map_err(io::Error::other)?;
        wc.stage_file_at(path,edit,Some((root,operation))).await.map_err(|e| {
            match e.err.downcast::<io::Error>() { Ok(err)=>*err, Err(err)=>io::Error::other(err) }
        })
    }
    #[cfg(unix)]
    pub async fn rename_at(&self,root:&TreeId,operation:&str,from:&RepoPath,to:&RepoPath)->io::Result<TreeId> {
        self.require_writable()?;
        let ProjectionRoot::Workspace {state,control}=&self.root else {return Err(unsupported("fixed revision"));};
        let wc=Projected::load(self.store.clone(),control.clone(),state.clone(),true).map_err(io::Error::other)?;
        wc.rename_file_at(from,to,(root,operation)).await.map_err(|e| {
            match e.err.downcast::<io::Error>() {Ok(err)=>*err,Err(err)=>io::Error::other(err)}
        })
    }
    pub fn active_root(&self) -> io::Result<TreeId> {
        match &self.root {
            ProjectionRoot::Workspace { state: path, .. } => {
                let state=read_state(path)?;
                // Validate both baseline and staged root on every live lookup.
                let baseline=tree_id(&self.store,&state)?;
                state.overlay.as_deref().map(|s| parse_tree_id(&self.store,s)).transpose().map(|root|root.unwrap_or(baseline))
            },
            ProjectionRoot::Fixed(id) => Ok(id.clone()),
        }
    }
    pub async fn value(&self, root: &TreeId, path: &RepoPath) -> io::Result<TreeValue> {
        MergedTree::resolved(self.store.clone(), root.clone()).path_value(path).await
            .map_err(io::Error::other)?.into_resolved()
            .map_err(|_| unsupported("conflicted entry"))?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "projected path not found"))
    }
    pub fn chunks(&self) -> io::Result<&chunk_store::ChunkStore> {
        self.store.backend_impl::<SliceBackend>()
            .and_then(SliceBackend::chunks)
            .ok_or_else(|| unsupported("not the SliceFS content backend"))
    }
    pub fn reader(&self, id: &FileId) -> io::Result<content::Reader> {
        let key: [u8; 33] = id.as_bytes().try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid SliceFS file id"))?;
        content::Reader::open(self.chunks()?, &ObjectKey(key))
    }
    // The writer front indexes durable packs when it opens. An external CLI
    // stage can publish a new immutable file while that front is still mounted.
    // On a typed missing-object error only, retry through a fresh read-only
    // inventory (never suppress corruption/I/O errors or change the root).
    // Reuse the last refreshed inventory, rebuilding only on a further miss.
    fn with_read_front<T>(&self, mut read: impl FnMut(&chunk_store::ChunkStore) -> io::Result<T>) -> io::Result<T> {
        fn missing(e: &io::Error) -> bool {
            matches!(e.get_ref().and_then(|err| err.downcast_ref::<chunk_store::Error>()),
                Some(chunk_store::Error::Missing(_)))
        }
        let original = match read(self.chunks()?) {
            Ok(value) => return Ok(value),
            Err(e) if missing(&e) => e,
            Err(e) => return Err(e),
        };
        let ProjectionRoot::Workspace {state, ..} = &self.root else {return Err(original);};
        if read_state(state)?.version != 2 {return Err(original);}
        let Some(path) = self.store.backend_impl::<SliceBackend>()
            .and_then(SliceBackend::standalone_chunk_path) else {return Err(original);};
        let mut cached = self.refreshed.lock().map_err(|_|io::Error::other("read-front cache poisoned"))?;
        if let Some(front) = cached.as_ref() {
            match read(&front.chunks) {
                Ok(value) => return Ok(value),
                Err(e) if missing(&e) => {},
                Err(e) => return Err(e),
            }
        }
        let scratch = tempfile::tempdir()?;
        let chunks = chunk_store::ChunkStore::read_only_dir(&path, chunk_store::Options {
            scratch: Some(scratch.path().to_owned()), ..Default::default()
        }).map_err(io::Error::other)?;
        let result = read(&chunks)?;
        *cached = Some(RefreshedChunks {chunks, _scratch: scratch});
        Ok(result)
    }

    pub fn file_len(&self, id: &FileId) -> io::Result<u64> {
        let key: [u8; 33] = id.as_bytes().try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid SliceFS file id"))?;
        self.with_read_front(|chunks| content::Reader::open(chunks, &ObjectKey(key)).map(|reader|reader.len()))
    }
    pub fn range(&self, id: &FileId, offset: u64, count: usize) -> io::Result<Vec<u8>> {
        let key: [u8; 33] = id.as_bytes().try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid SliceFS file id"))?;
        self.with_read_front(|chunks| {
            let mut reader = content::Reader::open(chunks, &ObjectKey(key))?;
            let n = (count.min(1024 * 1024) as u64).min(reader.len().saturating_sub(offset)) as usize;
            if n == 0 { return Ok(Vec::new()); }
            let data = reader.read(chunks, offset, n)?;
            if data.len() != n { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "short projected read")); }
            Ok(data)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_state_requires_opt_in_version() {
        let directory=tempfile::tempdir().unwrap();
        let mut state=State {version:1,tree:"aaa".into(),operation:"bbb".into(),workspace:"test".into(),overlay:None};
        save_state(directory.path(),&state).unwrap();
        let bytes=fs::read_to_string(directory.path().join(STATE)).unwrap();
        assert!(!bytes.contains("overlay"));
        assert!(read_state(directory.path()).is_ok());
        state.overlay=Some("ccc".into());
        save_state(directory.path(),&state).unwrap();
        assert!(read_state(directory.path()).is_err());
        state.version=2;
        save_state(directory.path(),&state).unwrap();
        assert_eq!(read_state(directory.path()).unwrap().overlay.as_deref(),Some("ccc"));
        state.version=3;
        save_state(directory.path(),&state).unwrap();
        assert!(read_state(directory.path()).is_err());
    }

    #[test]
    fn root_and_reserved_components_cannot_be_staged() {
        for path in ["",".jj","outer/.jj/data",".git","outer/.git/data"] {
            assert!(validate_edit_path(RepoPath::from_internal_string(path).unwrap()).is_err(),"{path}");
        }
        assert!(validate_edit_path(RepoPath::from_internal_string("src/new.bin").unwrap()).is_ok());
    }

    #[test]
    fn refuses_unknown_state_version_and_fields() {
        let directory=tempfile::tempdir().unwrap();
        let path=directory.path().join(STATE);
        let mut state=State {version:1,tree:"aaa".into(),operation:"bbb".into(),workspace:"test".into(),overlay:None};
        save_state(directory.path(),&state).unwrap();
        assert!(read_state(directory.path()).is_ok());
        let valid=fs::read(&path).unwrap();
        for version in [0,3] {
            state.version=version;
            save_state(directory.path(),&state).unwrap();
            let before=fs::read(&path).unwrap();
            let error=read_state(directory.path()).unwrap_err().to_string();
            assert!(error.contains("invalid projection state"),"{version}: {error}");
            assert_eq!(fs::read(&path).unwrap(),before);
        }
        let mut extra:serde_json::Value=serde_json::from_slice(&valid).unwrap();
        extra["future"]=serde_json::json!(1);
        let before=serde_json::to_vec(&extra).unwrap();
        fs::write(&path,&before).unwrap();
        let error=read_state(directory.path()).unwrap_err().to_string();
        assert!(error.contains("unknown field `future`"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),before);
    }

    use futures::executor::block_on;
    use jj_lib::{gitignore::GitIgnoreFile,matchers::{EverythingMatcher,NothingMatcher},
        repo::{ReadonlyRepo,Repo as _},workspace::Workspace};
    use crate::native_ignore_tests::{conflicted_commit,fixture};

    fn repo_path(text:&str)->&RepoPath {RepoPath::from_internal_string(text).unwrap()}
    fn put(text:&str)->FileEdit {
        let mut source=tempfile::tempfile().unwrap();
        source.write_all(text.as_bytes()).unwrap();
        io::Seek::rewind(&mut source).unwrap();
        FileEdit::Put {source,replace:false,executable:false}
    }
    fn workspace(writable:bool)->(tempfile::TempDir,Workspace,Arc<ReadonlyRepo>) {
        let temp=tempfile::tempdir().unwrap();
        let (workspace,repo)=block_on(fixture(temp.path(),&Factory {writable}));
        (temp,workspace,repo)
    }
    fn projected(workspace:&Workspace)->&Projected {workspace.working_copy().downcast_ref().unwrap()}
    fn is_error(error:&io::Error,kind:io::ErrorKind,text:&str) {
        assert!(error.kind()==kind && error.to_string().contains(text),"{error:?}");
    }

    #[test]
    fn stale_or_impossible_edits_change_nothing() {
        let (temp,workspace,_repo)=workspace(true);
        let view=projected(&workspace).projection();
        let (empty,op)=view.generation().unwrap();
        let root=block_on(view.stage_at(&empty,&op,repo_path("d/f"),put("one"))).unwrap();
        assert_eq!(view.active_root().unwrap(),root);
        let state=temp.path().join(".jj/working_copy").join(STATE);
        let before=fs::read(&state).unwrap();
        let rename=|root,op:&str,from,to|block_on(view.rename_at(root,op,repo_path(from),repo_path(to))).unwrap_err();
        let (stale,absent)=(io::ErrorKind::WouldBlock,io::ErrorKind::NotFound);
        // A handle from before the first edit, then one from another operation.
        for (root,op) in [(&empty,op.as_str()),(&root,"00")] {
            let error=block_on(view.stage_at(root,op,repo_path("d/f"),FileEdit::Remove)).unwrap_err();
            is_error(&error,stale,"stale projection generation");
            is_error(&rename(root,op,"d/f","d/g"),stale,"stale projection generation");
        }
        is_error(&rename(&root,&op,"d/absent","d/g"),absent,"rename source does not exist");
        is_error(&rename(&root,&op,"d/f/x","d/f/y"),io::ErrorKind::Unsupported,"rename parent is not a directory");
        assert_eq!(fs::read(&state).unwrap(),before);
        let renamed=block_on(view.rename_at(&root,&op,repo_path("d/f"),repo_path("d/g"))).unwrap();
        assert!(block_on(view.value(&renamed,repo_path("d/g"))).is_ok());
        is_error(&block_on(view.value(&renamed,repo_path("d/f"))).unwrap_err(),absent,"projected path not found");
    }

    #[test]
    fn staged_edits_are_never_lost_by_a_mutation() {
        let (temp,workspace,repo)=workspace(true);
        let wc=projected(&workspace);
        let view=wc.projection();
        let (empty,op)=view.generation().unwrap();
        let root=block_on(view.stage_at(&empty,&op,repo_path("f"),put("one"))).unwrap();
        let state=temp.path().join(".jj/working_copy").join(STATE);
        let before=fs::read(&state).unwrap();
        let operation=wc.operation_id().clone();
        let start=||block_on(wc.start_mutation()).unwrap();
        let root_commit=block_on(repo.store().root_commit());

        let error=format!("{:?}",block_on(start().finish(operation.clone())).err().unwrap());
        assert!(error.contains("pending overlay must be snapshotted"),"{error}");
        let error=format!("{:?}",block_on(start().recover(&root_commit)).unwrap_err());
        assert!(error.contains("pending overlay; snapshot edits"),"{error}");
        assert_eq!(fs::read(&state).unwrap(),before);

        let mut locked=start();
        let options=SnapshotOptions {base_ignores:GitIgnoreFile::empty(),progress:None,
            start_tracking_matcher:&EverythingMatcher,force_tracking_matcher:&NothingMatcher,max_new_file_size:u64::MAX};
        let (tree,_)=block_on(locked.snapshot(&options)).unwrap();
        assert_eq!(tree.tree_ids().as_resolved(),Some(&root));
        let error=format!("{:?}",block_on(locked.reset(&root_commit)).unwrap_err());
        assert!(error.contains("reset to a different tree requires a writable overlay"),"{error}");
        let error=format!("{:?}",block_on(locked.set_sparse_patterns(vec![repo_path("d").to_owned()])).unwrap_err());
        assert!(error.contains("sparse patterns not supported"),"{error}");
        let all=locked.sparse_patterns().unwrap().to_vec();
        assert_eq!(all,[RepoPathBuf::root()]);
        block_on(locked.set_sparse_patterns(all)).unwrap();
        locked.rename_workspace("renamed".into());
        let wc=block_on(locked.finish(operation.clone())).unwrap();
        assert_eq!(wc.workspace_name().as_str(),"renamed");
        let saved=read_state(state.parent().unwrap()).unwrap();
        assert_eq!((saved.workspace.as_str(),saved.tree,saved.overlay),("renamed",root.hex(),None));

        // The edit is now the baseline: a reset to the same tree is allowed,
        // and another revision can be selected, but not a conflict.
        let mut tx=repo.start_transaction();
        let tree=MergedTree::resolved(repo.store().clone(),root.clone());
        let same=block_on(tx.repo_mut().new_commit(vec![root_commit.id().clone()],tree).write()).unwrap();
        let conflict=block_on(conflicted_commit(&repo));
        let mut locked=block_on(wc.start_mutation()).unwrap();
        block_on(locked.reset(&same)).unwrap();
        let error=format!("{:?}",block_on(locked.recover(&conflict)).unwrap_err());
        assert!(error.contains("projection supports resolved trees only"),"{error}");
        block_on(locked.recover(&root_commit)).unwrap();
        block_on(locked.finish(operation)).unwrap();
        assert_eq!(view.active_root().unwrap(),empty);
    }

    #[test]
    fn fixed_and_read_only_views_refuse_edits() {
        let (_temp,workspace,repo)=workspace(false);
        let view=projected(&workspace).projection();
        let (root,op)=view.generation().unwrap();
        let unsupported=io::ErrorKind::Unsupported;
        let edit=|view:&Projection|block_on(view.stage_at(&root,&op,repo_path("f"),put("one"))).unwrap_err();
        is_error(&edit(&view),unsupported,"project-add --writable is required");
        let fixed=Projection::fixed(repo.store().clone(),root.clone()).unwrap();
        is_error(&edit(&fixed),unsupported,"fixed revision is immutable");
        is_error(&fixed.generation().unwrap_err(),unsupported,"fixed revision");
        assert_eq!(fixed.active_root().unwrap(),root);
        let error=Projection::fixed(repo.store().clone(),TreeId::from_bytes(&[1;32])).err().unwrap();
        is_error(&error,io::ErrorKind::InvalidData,"wrong root tree id length");
        assert_eq!(view.active_root().unwrap(),root);
    }

    #[test]
    fn malformed_ids_in_the_state_are_refused() {
        let (temp,_workspace,repo)=workspace(true);
        let directory=temp.path().join(".jj/working_copy");
        let load=||Projected::load(repo.store().clone(),temp.path().to_owned(),directory.clone(),true);
        load().unwrap();
        let change:[(fn(&mut State),&str);4]=[
            (|s|s.tree="ab".into(),"wrong root tree id length"),
            (|s|s.overlay=Some("xyz".into()),"invalid root tree id"),
            (|s|s.operation="xyz".into(),"invalid operation id"),
            (|s|s.operation=String::new(),"invalid operation id"),
        ];
        for (change,text) in change {
            let mut state=read_state(&directory).unwrap();
            let valid=fs::read(directory.join(STATE)).unwrap();
            change(&mut state);
            save_state(&directory,&state).unwrap();
            let before=fs::read(directory.join(STATE)).unwrap();
            let error=format!("{:?}",load().err().unwrap());
            assert!(error.contains(text),"{error}");
            assert_eq!(fs::read(directory.join(STATE)).unwrap(),before);
            fs::write(directory.join(STATE),valid).unwrap();
        }
        load().unwrap();
    }
}
