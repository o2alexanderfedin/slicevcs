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

fn check_name(name: &str) -> io::Result<()> {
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
}
