//! Read-only projected working-copy experiment. Jujutsu owns history; SliceFS
//! owns file manifests/chunks. No checkout copies or whole-directory snapshot.
use std::{fs, io::{self, Read, Write}, path::{Path, PathBuf}, sync::Arc};
use async_trait::async_trait;
use jj_core::object_id::ObjectId;
use jj_lib::{
    backend::{TreeId, TreeValue, FileId},
    commit::Commit,
    merged_tree::MergedTree,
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
}
fn read_state(state_path: &Path) -> io::Result<State> {
    let mut bytes = Vec::new();
    fs::File::open(state_path.join(STATE))?.take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 { return Err(io::Error::new(io::ErrorKind::InvalidData, "oversized projection state")); }
    let state: State = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if state.version != 1 || state.workspace.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid projection state"));
    }
    Ok(state)
}
fn tree_id(store: &Store, state: &State) -> io::Result<TreeId> {
    let id = TreeId::try_from_hex(&state.tree).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid root tree id"))?;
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
    patterns: Vec<RepoPathBuf>,
}
impl Projected {
    fn load(store: Arc<Store>, workspace_path: PathBuf, state_path: PathBuf) -> Result<Self, WorkingCopyStateError> {
        let state = read_state(&state_path).map_err(wc_err)?;
        let id = tree_id(&store, &state).map_err(wc_err)?;
        let operation = OperationId::try_from_hex(&state.operation)
            .filter(|id| !id.as_bytes().is_empty())
            .ok_or_else(|| wc_err(io::Error::new(io::ErrorKind::InvalidData, "invalid operation id")))?;
        Ok(Self {
            state_path, workspace_path, operation,
            name: state.workspace.into(),
            tree: MergedTree::resolved(store, id),
            patterns: vec![RepoPathBuf::root()],
        })
    }

    fn save(&self) -> Result<(), WorkingCopyStateError> {
        let id = self.tree.tree_ids().as_resolved().ok_or_else(|| wc_err(unsupported("conflicted roots are not supported by this read-only projection")))?;
        save_state(&self.state_path, &State {
            version: 1, tree: id.hex(), operation: self.operation.hex(), workspace: self.name.as_str().into(),
        }).map_err(wc_err)
    }

    // Do not silently ignore local writes. The control directory must contain
    // only .jj; the projection is a separate, read-only mount.
    fn ensure_control_only(&self) -> Result<(), WorkingCopyStateError> {
        for entry in fs::read_dir(&self.workspace_path).map_err(wc_err)? {
            if entry.map_err(wc_err)?.file_name() != ".jj" {
                return Err(wc_err(unsupported("projected workspace is read-only; unexpected file in control directory")));
            }
        }
        Ok(())
    }

    pub fn projection(&self) -> Projection {
        Projection { store: self.tree.store().clone(), root: ProjectionRoot::Workspace(self.state_path.clone()) }
    }
}

pub struct Factory;
impl WorkingCopyFactory for Factory {
    fn init_working_copy(&self, store: Arc<Store>, workspace_path: PathBuf, state_path: PathBuf,
        operation: OperationId, name: WorkspaceNameBuf, _: &UserSettings) -> Result<Box<dyn WorkingCopy>, WorkingCopyStateError> {
        let wc = Projected { state_path, workspace_path, operation, name,
            tree: store.empty_merged_tree(), patterns: vec![RepoPathBuf::root()] };
        wc.ensure_control_only()?;
        wc.save()?;
        Ok(Box::new(wc))
    }
    fn load_working_copy(&self, store: Arc<Store>, workspace_path: PathBuf, state_path: PathBuf,
        _: &UserSettings) -> Result<Box<dyn WorkingCopy>, WorkingCopyStateError> {
        Ok(Box::new(Projected::load(store, workspace_path, state_path)?))
    }
}
#[async_trait(?Send)]
impl WorkingCopy for Projected {
    fn name(&self) -> &str { NAME }
    fn workspace_name(&self) -> &WorkspaceName { &self.name }
    fn operation_id(&self) -> &OperationId { &self.operation }
    fn tree(&self) -> Result<&MergedTree, WorkingCopyStateError> { Ok(&self.tree) }
    fn sparse_patterns(&self) -> Result<&[RepoPathBuf], WorkingCopyStateError> { Ok(&self.patterns) }
    async fn start_mutation(&self) -> Result<Box<dyn LockedWorkingCopy>, WorkingCopyStateError> {
        let lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
            .open(self.state_path.join("projection.lock")).map_err(wc_err)?;
        lock.lock().map_err(wc_err)?;
        // Reload under the process lock. No stale writer may publish a root.
        let wc = Projected::load(self.tree.store().clone(), self.workspace_path.clone(), self.state_path.clone())?;
        wc.ensure_control_only()?;
        Ok(Box::new(Locked {
            old_tree: wc.tree.clone(), old_operation: wc.operation.clone(), wc, _lock: lock,
        }))
    }
}
struct Locked { wc: Projected, old_tree: MergedTree, old_operation: OperationId, _lock: fs::File }
impl Locked {
    fn select(&mut self, commit: &Commit) -> Result<(), WorkingCopyStateError> {
        self.wc.ensure_control_only()?;
        let tree = commit.tree();
        if tree.tree_ids().as_resolved().is_none() {
            return Err(wc_err(unsupported("unresolved root: read-only proof supports resolved trees only")));
        }
        self.wc.tree = tree;
        Ok(())
    }
}
#[async_trait]
impl LockedWorkingCopy for Locked {
    fn old_operation_id(&self) -> &OperationId { &self.old_operation }
    fn old_tree(&self) -> &MergedTree { &self.old_tree }
    async fn snapshot(&mut self, _: &SnapshotOptions) -> Result<(MergedTree, SnapshotStats), SnapshotError> {
        self.wc.ensure_control_only()?;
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
        if self.wc.tree.tree_ids_and_labels() != commit.tree().tree_ids_and_labels() {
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
enum ProjectionRoot { Workspace(PathBuf), Fixed(TreeId) }
#[derive(Clone)]
pub struct Projection { pub store: Arc<Store>, root: ProjectionRoot }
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
        Ok(Self { store, root: ProjectionRoot::Fixed(id) })
    }
    pub fn active_root(&self) -> io::Result<TreeId> {
        match &self.root {
            ProjectionRoot::Workspace(path) => tree_id(&self.store, &read_state(path)?),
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
            .map(|b| b.chunks.as_ref())
            .ok_or_else(|| unsupported("not the SliceFS content backend"))
    }
    pub fn reader(&self, id: &FileId) -> io::Result<content::Reader> {
        let key: [u8; 33] = id.as_bytes().try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid SliceFS file id"))?;
        content::Reader::open(self.chunks()?, &ObjectKey(key))
    }
    pub fn range(&self, id: &FileId, offset: u64, count: usize) -> io::Result<Vec<u8>> {
        let mut reader = self.reader(id)?;
        let n = (count.min(1024 * 1024) as u64).min(reader.len().saturating_sub(offset)) as usize;
        if n == 0 { return Ok(Vec::new()); }
        let data = reader.read(self.chunks()?, offset, n)?;
        if data.len() != n { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "short projected read")); }
        Ok(data)
    }
}
