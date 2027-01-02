//! Conditional local bookmark publication. The tracked operation head serves as
//! a conservative generation token (protects against ABA even if the bookmark
//! is unchanged or has been deleted and recreated).
//!
//! This is not a distributed CAS or security boundary. We only support the
//! concrete upstream SimpleOpHeadsStore on an exclusive trusted local disk.
use crate::backend::SliceBackend;
use jj_core::{backend::CommitId, object_id::ObjectId as _, op_store::{OperationId, RefTarget}, ref_name::RefName};
use jj_lib::{repo::{ReadonlyRepo, Repo as _, RepoLoader}, repo_path::RepoPathBuf,
    simple_op_heads_store::SimpleOpHeadsStore};
use serde::{Deserialize, Serialize};
use std::{io, sync::Arc};

const RECEIPT_ATTRIBUTE: &str = "slicevcs.ref-publication.v1";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Request {
    name: String,
    expected_operation: String,
    expected_head: Option<String>,
    target: String,
    request_id: String,
}

#[derive(Serialize)]
pub struct State {
    operation: String,
    head: Option<String>,
}

#[derive(Serialize)]
pub struct Receipt {
    status: &'static str,
    operation: String,
    head: String,
    request_id: String,
}

fn error(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

pub(crate) fn check_name(name: &str) -> io::Result<()> {
    // Deliberately restricted stable namespace for this protocol version.
    if name.is_empty() || name.len() > 255 || !name.split('/').all(|part| {
        !part.is_empty() && part.as_bytes()[0].is_ascii_alphanumeric()
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    }) {
        return Err(error("Invalid publication bookmark name"));
    }
    Ok(())
}

fn check_request_id(id: &str) -> io::Result<()> {
    if id.is_empty() || id.len() > 128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        return Err(error("Invalid publication request ID"));
    }
    Ok(())
}

fn concrete_lock_store(loader: &RepoLoader) -> io::Result<()> {
    // OpHeadsStore::lock() is optional in the general trait contract.
    // Do not silently use the conditional protocol on an unknown backend.
    if loader.op_heads_store().downcast_ref::<SimpleOpHeadsStore>().is_none() {
        return Err(error("Conditional publication requires the local SimpleOpHeadsStore"));
    }
    Ok(())
}

// Caller holds the concrete store lock. Never load_at_head(), which might
// resolve divergent operations (and would try to lock again).
async fn load_single(loader: &RepoLoader) -> io::Result<Arc<ReadonlyRepo>> {
    let heads = loader.op_heads_store().get_op_heads().await.map_err(io::Error::other)?;
    let [head] = heads.as_slice() else {
        return Err(error("Multiple or missing operation heads; publication refused, resolve explicitly"));
    };
    let operation = loader.load_operation(head).await.map_err(io::Error::other)?;
    let repo = loader.load_at(&operation).await.map_err(io::Error::other)?;
    if repo.store().backend_impl::<SliceBackend>().is_none() {
        return Err(error("Not a native SliceVCS repository"));
    }
    Ok(repo)
}

fn target_of(repo: &ReadonlyRepo, name: &str) -> io::Result<Option<String>> {
    let target = repo.view().get_local_bookmark(RefName::new(name));
    target.as_resolved()
        .map(|opt| opt.as_ref().map(|id| id.hex()))
        .ok_or_else(|| error("Bookmark target is conflicted; publication refused"))
}

pub async fn state(loader: &RepoLoader, name: &str) -> io::Result<State> {
    check_name(name)?;
    concrete_lock_store(loader)?;
    let _guard = loader.op_heads_store().lock().await.map_err(io::Error::other)?;
    let repo = load_single(loader).await?;
    Ok(State { operation: repo.operation().id().hex(), head: target_of(&repo, name)? })
}

fn commit_id(repo: &ReadonlyRepo, id: &str) -> io::Result<CommitId> {
    CommitId::try_from_hex(id)
        .filter(|value| value.as_bytes().len() == repo.store().commit_id_length() && value.hex() == id)
        .ok_or_else(|| error("Expected full lowercase native commit ID"))
}

fn operation_id(repo: &ReadonlyRepo, id: &str) -> io::Result<OperationId> {
    OperationId::try_from_hex(id)
        .filter(|value| value.as_bytes().len() == repo.operation().id().as_bytes().len() && value.hex() == id)
        .ok_or_else(|| error("Expected full lowercase operation ID"))
}

fn retry_at_head(repo: &ReadonlyRepo, req: &Request) -> io::Result<Option<Receipt>> {
    if let Some(raw) = repo.operation().metadata().attributes.get(RECEIPT_ATTRIBUTE) {
        let prior: Request = serde_json::from_str(raw).map_err(io::Error::other)?;
        if prior.request_id == req.request_id {
            // Request IDs are scoped to the latest publication operation only.
            if prior != *req {
                return Err(error("Request ID already used for a different publication"));
            }
            if target_of(repo, &req.name)?.as_deref() != Some(req.target.as_str()) {
                return Err(error("Publication receipt does not match current bookmark"));
            }
            if repo.operation().parent_ids().len() != 1 ||
                repo.operation().parent_ids()[0].hex() != req.expected_operation
            {
                return Err(error("Publication receipt does not match its operation parent"));
            }
            return Ok(Some(Receipt {
                status: "already_published",
                operation: repo.operation().id().hex(),
                head: req.target.clone(),
                request_id: req.request_id.clone(),
            }));
        }
    }
    Ok(None)
}

fn check_expected(repo: &ReadonlyRepo, req: &Request) -> io::Result<()> {
    let generation = operation_id(repo, &req.expected_operation)?;
    if generation != *repo.operation().id() {
        return Err(error("Stale publication operation; read ref-state and retry with a new request ID"));
    }
    if let Some(id) = &req.expected_head {
        commit_id(repo, id)?;
    }
    if target_of(repo, &req.name)? != req.expected_head {
        return Err(error("Stale publication bookmark head"));
    }
    Ok(())
}

pub async fn publish(
    loader: &RepoLoader, name: String, expected_operation: String,
    expected_head: String, target: String, request_id: String,
) -> io::Result<Receipt> {
    check_name(&name)?;
    check_request_id(&request_id)?;
    concrete_lock_store(loader)?;
    let req = Request {
        name, expected_operation, expected_head: if expected_head == "absent" { None } else { Some(expected_head) }, target, request_id,
    };

    // Snapshot the operation under lock. Release it before staging immutable
    // objects so concurrent writers are not blocked by index construction.
    let base = {
        let _guard = loader.op_heads_store().lock().await.map_err(io::Error::other)?;
        let repo = load_single(loader).await?;
        if let Some(receipt) = retry_at_head(&repo, &req)? {
            return Ok(receipt);
        }
        check_expected(&repo, &req)?;
        repo
    };

    let new_id = commit_id(&base, &req.target)?;
    if !base.index().has_id(&new_id).await.map_err(io::Error::other)? {
        return Err(error("Target commit is not indexed in the expected operation"));
    }
    if let Some(old) = &req.expected_head {
        let old_id = commit_id(&base, old)?;
        if !base.index().has_id(&old_id).await.map_err(io::Error::other)? ||
           !base.index().is_ancestor(&old_id, &new_id).await.map_err(io::Error::other)?
        {
            return Err(error("Publication requires a fast-forward; forced updates are not supported"));
        }
    }
    let commit = base.store().get_commit_async(&new_id).await.map_err(io::Error::other)?;
    let tree = commit.tree();
    let root = tree.tree_ids().as_resolved().cloned()
        .ok_or_else(|| error("Unresolved target tree cannot be published"))?;
    base.store().get_tree(RepoPathBuf::root(), &root).await.map_err(io::Error::other)?;

    // Stage the immutable operation and index. No ref has been changed yet.
    let mut tx = base.start_transaction();
    tx.repo_mut().set_local_bookmark_target(RefName::new(&req.name), RefTarget::normal(new_id));
    tx.set_attribute(RECEIPT_ATTRIBUTE.to_owned(), serde_json::to_string(&req).map_err(io::Error::other)?);
    let staged = tx.write(format!("conditional ref publication {}", req.name)).await.map_err(io::Error::other)?;
    // Retain the staged operation without publishing. A losing request leaves
    // unreachable immutable staging data; GC remains disabled.
    let prepared = staged.leave_unpublished();
    let old_op = base.operation().id().clone();
    let new_op = prepared.operation().id().clone();

    let _guard = loader.op_heads_store().lock().await.map_err(io::Error::other)?;
    let current = load_single(loader).await?;
    if let Some(receipt) = retry_at_head(&current, &req)? {
        return Ok(receipt);
    }
    check_expected(&current, &req)?;
    // Transaction::publish would lock the store a second time. The same
    // store lock is already held *across* the comparison and this update.
    loader.op_heads_store().update_op_heads(&[old_op], &new_op).await
        .map_err(|err| error(format!("Operation-head write failed; outcome unknown, inspect ref-state: {err}")))?;
    let heads = loader.op_heads_store().get_op_heads().await.map_err(io::Error::other)?;
    if heads.as_slice() != std::slice::from_ref(&new_op) {
        return Err(error("Operation-head update outcome ambiguous; publication not acknowledged"));
    }
    // Check the persisted op and receipt, not only the staged objects.
    let published = load_single(loader).await?;
    let mut receipt = retry_at_head(&published, &req)?
        .ok_or_else(|| error("Publication outcome unknown: receipt not found"))?;
    receipt.status = "published";
    Ok(receipt)
}


/// Create the immutable child commit and advance its bookmark in ONE
/// unpublished Jujutsu operation, then publish exactly that operation with the
/// same generation/head comparison as ordinary ref CAS. Caller has already
/// dropped the prepared overlay's entire shared SliceFS front and opened an
/// exclusive pooled writer; the local staging lock stays held until return.
/// A stale/blocked request does not move any ref, and staging is NEVER deleted.
#[cfg(unix)]
pub(crate) async fn publish_overlay(
    loader:&RepoLoader,repo_path:&std::path::Path,prepared:crate::pooled_overlay::Prepared,
    message:String,request_id:String
)->io::Result<Receipt>{
    use crate::pooled_overlay::StagedChange;
    use jj_core::{backend::{CopyId,TreeValue},merged_tree_builder::MergedTreeBuilder};
    use futures::io::AllowStdIo;
    use std::collections::BTreeSet;
    check_name(&prepared.publication.bookmark)?;
    check_request_id(&request_id)?;
    concrete_lock_store(loader)?;
    let mut req=Request{
        name:prepared.publication.bookmark.clone(),
        expected_operation:prepared.publication.operation.clone(),
        expected_head:Some(prepared.commit.clone()),target:String::new(),request_id,
    };

    let base={
        let _guard=loader.op_heads_store().lock().await.map_err(io::Error::other)?;
        let repo=load_single(loader).await?;
        let backend=repo.store().backend_impl::<SliceBackend>().ok_or_else(||error("native SliceFS backend required"))?;
        if !backend.is_pooled_writer(){return Err(error("exclusive pooled writer required"));}
        if crate::pool::overlay_binding(repo_path,&prepared.root)?!=prepared.binding{
            return Err(error("staging pool/repository binding changed"));
        }
        check_expected(&repo,&req)?;
        // Only the ordinary CAS path supports an idempotent receipt retry
        // when the caller supplies the prior target ID. Here the staged
        // records might have changed since success, so never infer a retry.
        if let Some(raw)=repo.operation().metadata().attributes.get(RECEIPT_ATTRIBUTE){
            let prior:Request=serde_json::from_str(raw).map_err(io::Error::other)?;
            if prior.request_id==req.request_id{return Err(error("Request ID already used"));}
        }
        repo
    };
    let old_id=commit_id(&base,&prepared.commit)?;
    if !base.index().has_id(&old_id).await.map_err(io::Error::other)? {
        return Err(error("Overlay base not indexed in current published operation"));
    }
    let old=base.store().get_commit_async(&old_id).await.map_err(io::Error::other)?;
    let old_tree=old.tree();
    if old_tree.tree_ids().as_resolved().is_none(){return Err(error("Unresolved overlay base tree"));}
    let mut builder=MergedTreeBuilder::new(old_tree.clone());
    let mut ancestors=BTreeSet::new();
    for (path,change) in prepared.changes.iter(){
        let path=RepoPathBuf::from_internal_string(path.clone()).map_err(io::Error::other)?;
        let mut parent=path.parent();
        while let Some(p)=parent{ancestors.insert(p.to_owned());parent=p.parent();}
        // Re-read the old immutable entry to preserve its existing copy ID.
        let old_value=old_tree.path_value(&path).await.map_err(io::Error::other)?
            .into_resolved().map_err(|_|error("Conflicted overlay entry"))?;
        let copy_id=match old_value{
            Some(TreeValue::File{copy_id,..})=>copy_id,
            None=>CopyId::placeholder(),
            _=>return Err(error("Unsupported non-regular overlay entry")),
        };
        let value=match change{
            StagedChange::Delete=>None,
            StagedChange::File{executable,file}=>{
                // The detached File handle points to a completed local record
                // after its 2-byte header, protected by the same stage lock.
                let mut input=AllowStdIo::new(file.try_clone()?);
                let id=base.store().write_file(&path,&mut input).await.map_err(io::Error::other)?;
                Some(TreeValue::File{id,executable:*executable,copy_id})
            }
        };
        builder.set_or_remove(path,value);
    }
    let tree=builder.write_tree().await.map_err(io::Error::other)?;
    let root=tree.tree_ids().as_resolved().ok_or_else(||error("Unresolved staged tree"))?;
    if tree.tree_ids_and_labels()==old_tree.tree_ids_and_labels(){
        return Err(error("Staged changes produce the original tree"));
    }
    let backend=base.store().backend_impl::<SliceBackend>().ok_or_else(||error("native backend required"))?;
    backend.sync_projected_tree(root)?;
    // Sync newly referenced ancestor metadata in v5. Packed v6 already syncs
    // records/indexes inside write_tree. Deleted empty parents are absent.
    for path in ancestors{
        if path.is_root(){continue;}
        match tree.path_value(&path).await.map_err(io::Error::other)?.into_resolved()
            .map_err(|_|error("Conflicted staged ancestor"))?{
            Some(TreeValue::Tree(id))=>backend.sync_projected_tree(&id)?,
            None=>{},
            _=>return Err(error("Non-directory staged ancestor")),
        }
    }

    let mut tx=base.start_transaction();
    let commit=tx.repo_mut().new_commit(vec![old_id],tree).set_description(message).write().await.map_err(io::Error::other)?;
    backend.sync_pooled_commit(commit.id())?;
    req.target=commit.id().hex();
    tx.repo_mut().set_local_bookmark_target(RefName::new(&req.name),RefTarget::normal(commit.id().clone()));
    tx.set_attribute(RECEIPT_ATTRIBUTE.to_owned(),serde_json::to_string(&req).map_err(io::Error::other)?);
    let staged=tx.write(format!("conditional overlay publication {}",req.name)).await.map_err(io::Error::other)?;
    let written=staged.leave_unpublished();
    let new_op=written.operation().id().clone();
    let old_op=base.operation().id().clone();
    // Recheck under concrete operation-head lock. Neither the new commit nor
    // its bookmark became visible when staged.write() created its operation.
    let _guard=loader.op_heads_store().lock().await.map_err(io::Error::other)?;
    let current=load_single(loader).await?;
    check_expected(&current,&req)?;
    loader.op_heads_store().update_op_heads(&[old_op],&new_op).await
        .map_err(|e|error(format!("Operation-head write failed; outcome unknown, inspect ref-state: {e}")))?;
    let heads=loader.op_heads_store().get_op_heads().await.map_err(io::Error::other)?;
    if heads.as_slice()!=std::slice::from_ref(&new_op){
        return Err(error("Overlay publication outcome ambiguous; inspect ref-state"));
    }
    let published=load_single(loader).await?;
    let mut receipt=retry_at_head(&published,&req)?.ok_or_else(||error("Overlay publication outcome unknown: receipt absent"))?;
    receipt.status="published";
    // prepared (and thus its local lock) drops after durable staging remains
    // untouched. This path does NOT assert operation/index power-loss safety.
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_protocol_names() {
        for name in ["", "/main", "a//b", "a/..", "a/.", "a@b", "a b", "-a", "main\nextra"] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
        for name in ["main", "release/v1.2", "team_1/feature-xyz"] {
            check_name(name).unwrap();
        }
        assert!(check_name(&"x".repeat(256)).is_err());
    }

    #[test]
    fn request_id_validation() {
        for id in ["", "a/b", "a\n", "a b"] { assert!(check_request_id(id).is_err()); }
        assert!(check_request_id(&"x".repeat(129)).is_err());
        check_request_id("client-1.retry_2").unwrap();
    }

    use crate::native_ignore_tests::{conflicted_commit, fixture};
    use futures::executor::block_on;
    use jj_lib::{local_working_copy::LocalWorkingCopyFactory, workspace::Workspace};

    fn repository() -> (tempfile::TempDir, Workspace, Arc<ReadonlyRepo>) {
        let temp = tempfile::tempdir().unwrap();
        let (workspace, repo) = block_on(fixture(temp.path(), &LocalWorkingCopyFactory {}));
        (temp, workspace, repo)
    }
    // Two sibling commits, in one new operation that `change` also edits.
    fn commits(repo: &Arc<ReadonlyRepo>, change: impl FnOnce(&mut jj_lib::transaction::Transaction, [CommitId; 2]))
        -> Arc<ReadonlyRepo> {
        let mut tx = repo.start_transaction();
        let ids = ["a", "b"].map(|description| {
            let builder = tx.repo_mut().new_commit(vec![repo.store().root_commit_id().clone()], repo.store().empty_merged_tree());
            block_on(builder.set_description(description).write()).unwrap().id().clone()
        });
        change(&mut tx, ids);
        block_on(tx.commit("fixture")).unwrap()
    }
    // Publishes `req`. A refusal must leave the one operation head of `repo`.
    fn refusal(loader: &RepoLoader, repo: &ReadonlyRepo, req: &Request) -> String {
        let req = req.clone();
        let result = block_on(publish(loader, req.name, req.expected_operation,
            req.expected_head.unwrap_or_else(|| "absent".into()), req.target, req.request_id));
        let heads = block_on(loader.op_heads_store().get_op_heads()).unwrap();
        assert_eq!(heads, std::slice::from_ref(repo.operation().id()));
        result.err().unwrap().to_string()
    }

    #[test]
    fn conflicted_bookmark_has_no_state_and_is_not_moved() {
        let (_temp, workspace, repo) = repository();
        let mut target = String::new();
        let repo = commits(&repo, |tx, [a, b]| {
            target = a.hex();
            let root = repo.store().root_commit_id().clone();
            tx.repo_mut().set_local_bookmark_target(RefName::new("main"), RefTarget::from_legacy_form([root], [a, b]));
        });
        let text = "Bookmark target is conflicted; publication refused";
        assert_eq!(block_on(state(workspace.repo_loader(), "main")).err().unwrap().to_string(), text);
        let req = Request { name: "main".into(), expected_operation: repo.operation().id().hex(),
            expected_head: None, target, request_id: "r1".into() };
        assert_eq!(refusal(workspace.repo_loader(), &repo, &req), text);
    }

    #[test]
    fn receipt_must_match_its_bookmark_and_operation() {
        let (_temp, workspace, repo) = repository();
        let receipt = |repo: &Arc<ReadonlyRepo>, parent: String, bookmark: bool| {
            let mut req = None;
            let repo = commits(repo, |tx, [a, _]| {
                let request = Request { name: "main".into(), expected_operation: parent,
                    expected_head: None, target: a.hex(), request_id: "r1".into() };
                let target = if bookmark { RefTarget::normal(a) } else { RefTarget::absent() };
                tx.repo_mut().set_local_bookmark_target(RefName::new("main"), target);
                tx.set_attribute(RECEIPT_ATTRIBUTE.to_owned(), serde_json::to_string(&request).unwrap());
                req = Some(request);
            });
            (repo, req.unwrap())
        };
        let (repo, req) = receipt(&repo, repo.operation().id().hex(), false);
        assert_eq!(refusal(workspace.repo_loader(), &repo, &req), "Publication receipt does not match current bookmark");
        let (repo, req) = receipt(&repo, "00".repeat(64), true);
        assert_eq!(refusal(workspace.repo_loader(), &repo, &req), "Publication receipt does not match its operation parent");
        // With both correct, the same request is known as published.
        let (repo, req) = receipt(&repo, repo.operation().id().hex(), true);
        let known = retry_at_head(&repo, &req).unwrap().unwrap();
        assert_eq!((known.status, known.head), ("already_published", req.target));
    }

    #[test]
    fn conflicted_commit_is_not_published() {
        let (_temp, workspace, repo) = repository();
        let commit = block_on(conflicted_commit(&repo));
        let mut tx = repo.start_transaction();
        block_on(tx.repo_mut().add_head(&commit)).unwrap();
        let repo = block_on(tx.commit("conflict")).unwrap();
        let req = Request { name: "main".into(), expected_operation: repo.operation().id().hex(),
            expected_head: None, target: commit.id().hex(), request_id: "r1".into() };
        assert_eq!(refusal(workspace.repo_loader(), &repo, &req), "Unresolved target tree cannot be published");
        assert_eq!(block_on(state(workspace.repo_loader(), "main")).ok().unwrap().head, None);
    }
}
