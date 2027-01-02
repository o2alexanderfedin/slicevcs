//! Conservative, read-only inventory of the history reachable from every
//! published operation head. This is not a reclamation plan or a pin.
use std::{collections::{BTreeMap, BTreeSet}, io};
use jj_core::{
    backend::{CommitId, CopyId, FileId, SymlinkId, TreeId, TreeValue},
    content_hash::{ContentHash, DigestUpdate, blake2b_hash},
    object_id::ObjectId,
    op_store::{OperationId, ViewId},
    repo_path::RepoPath,
    view::View,
};
use jj_lib::repo::RepoLoader;
use serde::Serialize;

use crate::backend::SliceBackend;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

// SimpleBackend's symlink ID is BLAKE2b of the raw UTF-8 bytes, not the
// length-prefixed ContentHash impl for str.
struct RawBytes<'a>(&'a [u8]);
impl ContentHash for RawBytes<'_> {
    fn hash(&self, state: &mut impl DigestUpdate) {
        state.update(self.0);
    }
}

fn check_hash(id: &impl ObjectId, value: &impl ContentHash) -> io::Result<()> {
    if id.as_bytes() != &blake2b_hash(value)[..] {
        return Err(invalid(format!("content hash mismatch: {}", id.hex())));
    }
    Ok(())
}

fn check_len(id: &impl ObjectId, expected: usize) -> io::Result<()> {
    if id.as_bytes().len() != expected {
        return Err(invalid(format!("invalid object ID length: {}", id.hex())));
    }
    Ok(())
}

struct Budget {
    count: u64,
    max: u64,
}
impl Budget {
    fn insert<T: Ord>(&mut self, set: &mut BTreeSet<T>, id: T) -> io::Result<bool> {
        if set.contains(&id) {
            return Ok(false);
        }
        if self.count >= self.max {
            return Err(invalid("retention inventory object limit exceeded; no complete result"));
        }
        self.count += 1;
        set.insert(id);
        Ok(true)
    }
    fn enqueue<T: Clone + Ord>(&mut self, set: &mut BTreeSet<T>, pending: &mut Vec<T>, id: T) -> io::Result<()> {
        if self.insert(set, id.clone())? {
            pending.push(id);
        }
        Ok(())
    }
}
fn ids<T: ObjectId + Ord>(set: BTreeSet<T>) -> Vec<String> {
    set.into_iter().map(|id| id.hex()).collect()
}

#[derive(Debug, Serialize)]
pub(crate) struct Inventory {
    schema: &'static str,
    complete: bool,
    gc_eligible: bool,
    operation_heads: Vec<String>,
    operations: Vec<String>,
    views: Vec<String>,
    commits: Vec<String>,
    trees: Vec<String>,
    files: Vec<String>,
    symlinks: Vec<String>,
    external_gitlinks: Vec<String>,
    slice_objects: Vec<String>,
    distinct_chunk_bytes_verified: u64,
    typed_objects: u64,
}

/// Walk every head, not just a resolved/current working-copy revision. This
/// never loads a workspace command (which might reconcile heads or snapshot
/// files), and does not invoke any native or SliceFS maintenance routine.
///
/// A repeated head check detects common concurrent publication races. It is NOT
/// a writer fence, and cannot prove the absence of an ABA, uncommitted writer,
/// detached mount, expired operation, or remote pin. Never use this result to
/// authorize collection. Even the success record says gc_eligible=false.
pub(crate) async fn inventory(
    loader: &RepoLoader,
    max_objects: u64,
    max_verified_bytes: u64,
) -> io::Result<Inventory> {
    let store = loader.store();
    let backend = store.backend_impl::<SliceBackend>()
        .ok_or_else(|| invalid("Not a native SliceVCS repository"))?;
    let chunk_store = backend.chunks()
        .ok_or_else(|| invalid("Not a native SliceVCS repository"))?;
    let op_store = loader.op_store();
    if op_store.name() != "simple_op_store" {
        return Err(invalid("unsupported operation store format"));
    }
    let mut heads = loader.op_heads_store().get_op_heads().await.map_err(io::Error::other)?;
    heads.sort();
    heads.dedup();
    if heads.is_empty() {
        return Err(invalid("no published operation heads"));
    }
    let root_op = op_store.root_operation_id();
    let op_len = root_op.as_bytes().len();
    let commit_len = store.commit_id_length();
    let tree_len = store.empty_tree_id().as_bytes().len();
    let mut budget = Budget { count: 0, max: max_objects };
    let mut operations = BTreeSet::<OperationId>::new();
    let mut views = BTreeSet::new();
    let mut commits = BTreeSet::<CommitId>::new();
    let mut trees = BTreeSet::<TreeId>::new();
    let mut files = BTreeSet::<FileId>::new();
    let mut symlinks = BTreeSet::<SymlinkId>::new();
    let mut gitlinks = BTreeSet::new();
    let mut slice_objects = BTreeSet::new();
    let mut op_todo = Vec::new();
    let mut commit_todo = Vec::new();
    let mut tree_todo = Vec::new();
    for head in &heads {
        check_len(head, op_len)?;
        budget.enqueue(&mut operations, &mut op_todo, head.clone())?;
    }
    while let Some(id) = op_todo.pop() {
        check_len(&id, op_len)?;
        let op = op_store.read_operation(&id).await.map_err(io::Error::other)?;
        if &id != root_op {
            check_hash(&id, &op)?;
            if op.parents.is_empty() {
                return Err(invalid("non-root operation lacks parents"));
            }
        }
        for parent in op.parents {
            check_len(&parent, op_len)?;
            budget.enqueue(&mut operations, &mut op_todo, parent)?;
        }
        // Modern rewritten/abandoned predecessors are now recorded on operations,
        // not just on commit objects. Include keys AND all old IDs.
        if let Some(rewrites) = op.commit_predecessors {
            for (new, old) in rewrites {
                budget.enqueue(&mut commits, &mut commit_todo, new)?;
                for predecessor in old {
                    budget.enqueue(&mut commits, &mut commit_todo, predecessor)?;
                }
            }
        }
        let view_id: ViewId = op.view_id;
        check_len(&view_id, op_len)?;
        if budget.insert(&mut views, view_id.clone())? {
            let view = op_store.read_view(&view_id).await.map_err(io::Error::other)?;
            // The simple op store's virtual root view has the all-zero ID, not
            // a content-derived ID. Its canonical synthesized content is fixed.
            if view_id.as_bytes().iter().all(|&b| b == 0) {
                if view != jj_core::op_store::View::make_root(store.root_commit_id().clone()) {
                    return Err(invalid("invalid virtual root view"));
                }
            } else {
                check_hash(&view_id, &view)?;
            }
            // Upstream deliberately covers every workspace, local/remote
            // bookmark/tag, git head/ref, and BOTH terms of conflicted refs.
            for commit in View::new(view, false).all_referenced_commit_ids() {
                budget.enqueue(&mut commits, &mut commit_todo, commit.clone())?;
            }
        }
    }
    // Do not certify an operation graph that never reaches its virtual root.
    if !operations.contains(root_op) {
        return Err(invalid("operation history does not reach root"));
    }
    while let Some(id) = commit_todo.pop() {
        check_len(&id, commit_len)?;
        // Direct backend read avoids accepting a cached entry on a corrupt store.
        let commit = store.backend().read_commit(&id).await.map_err(io::Error::other)?;
        if &id != store.root_commit_id() {
            check_hash(&id, &commit)?;
            if commit.parents.is_empty() {
                return Err(invalid("non-root commit lacks parents"));
            }
        }
        for parent in commit.parents.into_iter().chain(commit.predecessors) {
            budget.enqueue(&mut commits, &mut commit_todo, parent)?;
        }
        // Include removes and adds; conflict resolution may need either side.
        for root in commit.root_tree.iter() {
            check_len(root, tree_len)?;
            budget.enqueue(&mut trees, &mut tree_todo, root.clone())?;
        }
    }
    if !commits.contains(store.root_commit_id()) {
        return Err(invalid("commit history does not reach root"));
    }

    // SliceBackend's native v1 and packed v4 trees are content addressed and
    // path-independent. Read each unique tree once from the root context.
    // A future path-dependent backend must not reuse this policy blindly.
    while let Some(id) = tree_todo.pop() {
        check_len(&id, tree_len)?;
        let tree = store.backend().read_tree(RepoPath::root(), &id).await.map_err(io::Error::other)?;
        check_hash(&id, &tree)?;
        for entry in tree.entries() {
            match entry.value() {
                TreeValue::Tree(id) => budget.enqueue(&mut trees, &mut tree_todo, id.clone())?,
                TreeValue::File { id, copy_id, .. } => {
                    // Current SimpleBackend cannot persist actual copy objects.
                    // Fail closed if this assumption changes.
                    if copy_id != &CopyId::placeholder() {
                        return Err(invalid("copy history unsupported by native retention inventory"));
                    }
                    check_len(id, 33)?;
                    budget.insert(&mut files, id.clone())?;
                }
                TreeValue::Symlink(id) => {
                    check_len(id, 64)?;
                    if budget.insert(&mut symlinks, id.clone())? {
                        let target = store.backend().read_symlink(RepoPath::root(), id).await.map_err(io::Error::other)?;
                        check_hash(id, &RawBytes(target.as_bytes()))?;
                    }
                }
                TreeValue::GitSubmodule(id) => {
                    // External Gitlink IDs are deliberately not native commits.
                    check_len(id, 20)?;
                    budget.insert(&mut gitlinks, id.clone())?;
                }
            }
        }
    }

    // Validate every manifest edge and every unique payload chunk. A leaf
    // length is checked even when a shared chunk was already verified.
    let mut chunk_lengths = BTreeMap::<chunk_store::ObjectId, u64>::new();
    let mut verified = 0u64;
    for file in &files {
        let bytes: [u8; 33] = file.as_bytes().try_into()
            .map_err(|_| invalid("invalid SliceFS file root"))?;
        let root = chunk_store::ObjectId(bytes);
        let reader = chunk_store::file::FileReader::open(chunk_store, root).map_err(io::Error::other)?;
        let mut logical = 0u64;
        let mut failure = None;
        chunk_store::file::for_each_entry(chunk_store, root, |id, len| {
            if failure.is_some() {
                return;
            }
            let result = (|| -> io::Result<()> {
                logical = logical.checked_add(len).ok_or_else(|| invalid("file length overflow"))?;
                if let Some(&previous_len) = chunk_lengths.get(&id) {
                    if previous_len != len {
                        return Err(invalid("inconsistent shared chunk length"));
                    }
                } else {
                    let next = verified.checked_add(len).ok_or_else(|| invalid("verified byte count overflow"))?;
                    if next > max_verified_bytes {
                        return Err(invalid("retention inventory byte limit exceeded; no complete result"));
                    }
                    // Bound the unique object count before fetching bytes.
                    budget.insert(&mut slice_objects, id)?;
                    let data = chunk_store.read(&id).map_err(io::Error::other)?;
                    if u64::try_from(data.len()).map_err(io::Error::other)? != len {
                        return Err(invalid("payload chunk does not match manifest length"));
                    }
                    chunk_lengths.insert(id, len);
                    verified = next;
                }
                Ok(())
            })();
            if let Err(e) = result {
                failure = Some(e);
            }
        }).map_err(io::Error::other)?;
        if let Some(e) = failure {
            return Err(e);
        }
        if reader.len() != logical {
            return Err(invalid("manifest root length differs from leaf sum"));
        }
        // for_each_entry validates the hierarchy above. This second walk lists
        // every node as well (not merely the leaves). The callback retains at
        // most max_objects IDs; on overflow no manifest can be published.
        let mut failure = None;
        chunk_store::file::for_each_file_object(chunk_store, root, |id| {
            if failure.is_none() && let Err(e) = budget.insert(&mut slice_objects, id) {
                failure = Some(e);
            }
        }).map_err(io::Error::other)?;
        if let Some(e) = failure {
            return Err(e);
        }
        // The current file reader also enforces bounded payload access in
        // normal callers. It stays in scope only to verify the root length.
        drop(reader);
    }
    let mut after = loader.op_heads_store().get_op_heads().await.map_err(io::Error::other)?;
    after.sort();
    after.dedup();
    if heads != after {
        return Err(invalid("published operation heads changed during inventory; retry on a quiescent repository"));
    }
    Ok(Inventory {
        schema: "slicevcs-retention-inventory-v1",
        complete: true,
        gc_eligible: false,
        operation_heads: heads.into_iter().map(|id| id.hex()).collect(),
        operations: ids(operations),
        views: ids(views),
        commits: ids(commits),
        trees: ids(trees),
        files: ids(files),
        symlinks: ids(symlinks),
        external_gitlinks: ids(gitlinks),
        slice_objects: slice_objects.into_iter().map(|id| id.to_hex()).collect(),
        distinct_chunk_bytes_verified: verified,
        typed_objects: budget.count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_is_unique_and_fails_closed() {
        let mut budget = Budget { count: 0, max: 2 };
        let mut seen = BTreeSet::new();
        let mut todo = Vec::new();
        budget.enqueue(&mut seen, &mut todo, 1).unwrap();
        budget.enqueue(&mut seen, &mut todo, 1).unwrap();
        budget.enqueue(&mut seen, &mut todo, 2).unwrap();
        assert_eq!(todo, vec![1, 2]);
        assert!(budget.enqueue(&mut seen, &mut todo, 3).is_err());
        assert!(!seen.contains(&3));
    }

    #[test]
    fn raw_symlink_hash_matches_blake2b_of_empty_bytes() {
        // BLAKE2b-512 of empty bytes (rather than a serialized zero-length str).
        let expected = SymlinkId::try_from_hex("786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce").unwrap();
        check_hash(&expected, &RawBytes(b"")).unwrap();
        assert!(check_hash(&expected, &RawBytes(b"changed")).is_err());
    }

    use crate::native_ignore_tests::fixture;
    use futures::executor::block_on;
    use jj_core::{backend::Tree, merged_tree::MergedTree, repo_path::RepoPathComponentBuf};
    use jj_lib::{local_working_copy::LocalWorkingCopyFactory, repo::Repo as _, workspace::Workspace};

    // A repository with one commit, whose tree has the given file in folder "d".
    fn repository(file: impl FnOnce(&std::sync::Arc<jj_core::store::Store>) -> TreeValue) -> (tempfile::TempDir, Workspace) {
        let temp = tempfile::tempdir().unwrap();
        let (workspace, repo) = block_on(fixture(temp.path(), &LocalWorkingCopyFactory {}));
        let store = repo.store();
        let tree = |name: &str, value| {
            let name = RepoPathComponentBuf::new(name.to_owned()).unwrap();
            block_on(store.write_tree(RepoPath::root(), Tree::from_sorted_entries(vec![(name, value)]))).unwrap().id().clone()
        };
        let root = tree("d", TreeValue::Tree(tree("f", file(store))));
        let mut tx = repo.start_transaction();
        let tree = MergedTree::resolved(store.clone(), root);
        block_on(tx.repo_mut().new_commit(vec![store.root_commit_id().clone()], tree).write()).unwrap();
        block_on(tx.commit("fixture")).unwrap();
        (temp, workspace)
    }
    fn file(id: FileId, copy_id: CopyId) -> TreeValue {
        TreeValue::File { id, executable: false, copy_id }
    }

    #[test]
    fn object_limit_covers_the_manifest_of_a_large_file() {
        // Bytes that do not repeat, so the file has many chunks and a manifest.
        let mut state = 1_u64;
        let bytes: Vec<u8> = (0..3 * 1024 * 1024).map(|_| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 56) as u8
        }).collect();
        let (_temp, workspace) = repository(|store| {
            let mut input = futures::io::Cursor::new(bytes);
            file(block_on(store.write_file(RepoPath::root(), &mut input)).unwrap(), CopyId::placeholder())
        });
        let run = |max| block_on(inventory(workspace.repo_loader(), max, u64::MAX));
        let all = run(u64::MAX).unwrap();
        assert!(all.complete && !all.gc_eligible);
        // The empty tree, the folder and the root tree.
        assert_eq!((all.trees.len(), all.files.len(), all.distinct_chunk_bytes_verified), (3, 1, 3 * 1024 * 1024));
        assert!(all.slice_objects.len() > 2 && all.slice_objects.contains(&all.files[0]));
        for max in [0, 1, all.typed_objects / 2, all.typed_objects - 1] {
            let error = run(max).unwrap_err().to_string();
            assert_eq!(error, "retention inventory object limit exceeded; no complete result", "{max}");
        }
        assert_eq!(run(all.typed_objects).unwrap().typed_objects, all.typed_objects);
    }

    #[test]
    fn unknown_file_references_give_no_inventory() {
        for (id, copy_id, text) in [
            (33, CopyId::from_bytes(&[1; 64]), "copy history unsupported by native retention inventory"),
            (32, CopyId::placeholder(), "invalid object ID length"),
        ] {
            let (_temp, workspace) = repository(|_| file(FileId::from_bytes(&vec![1; id]), copy_id));
            let error = block_on(inventory(workspace.repo_loader(), u64::MAX, u64::MAX)).unwrap_err().to_string();
            assert!(error.starts_with(text), "{error}");
        }
    }
}
