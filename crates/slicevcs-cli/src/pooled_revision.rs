//! Explicit immutable pooled mount acquisition. Do not use the generic
//! Jujutsu workspace/repo loader under shared admission, since the pinned
//! DefaultIndexStore may rebuild or reinitialize the local index on load.
use std::{collections::{HashSet,VecDeque},fs,io::{self,Read},path::Path};
use jj_core::{backend::CommitId, files::MergeOptions, object_id::ObjectId,
    op_heads_store::OpHeadsStore, op_store::{OpStore,RootOperationData},
    repo_path::RepoPathBuf, signing::Signer, store::Store};
use jj_simple_stores::{simple_op_heads_store::SimpleOpHeadsStore,simple_op_store::SimpleOpStore};
use crate::{backend::SliceBackend,projection::Projection};

fn invalid(why:impl Into<String>)->io::Error {io::Error::new(io::ErrorKind::InvalidData,why.into())}
fn map(e:impl std::fmt::Display)->io::Error {invalid(e.to_string())}
fn dir(path:&Path)->io::Result<()> {
    if !fs::symlink_metadata(path)?.is_dir(){return Err(invalid("expected actual local metadata directory"));}
    Ok(())
}
fn check_type(path:&Path, expected:&str)->io::Result<()> {
    dir(path)?;
    let p=path.join("type");
    if !fs::symlink_metadata(&p)?.is_file(){return Err(invalid("expected regular metadata type marker"));}
    let mut buf=String::new();fs::File::open(p)?.take((expected.len()+1) as u64).read_to_string(&mut buf)?;
    if buf!=expected {return Err(invalid("unsupported metadata backend for immutable pooled view"));}
    Ok(())
}
pub(crate) async fn open(repo:&Path,id:&str, max_commits:usize, merge_options:MergeOptions)->io::Result<Projection> {
    open_bound(repo,id,max_commits,merge_options,None).await.map(|(view,_)|view)
}
// Optional bookmark admission checks the *same* immutable operation read
// used for ancestry. It cannot race another cooperating pooled writer.
pub(crate) async fn open_bound(repo:&Path,id:&str,max_commits:usize,merge_options:MergeOptions,bookmark:Option<&str>)->io::Result<(Projection,String)> {
    if !(1..=1_000_000).contains(&max_commits) {return Err(invalid("max-commits must be between 1 and 1000000"));}
    dir(repo)?;
    let path=repo.join("store");
    // The shared admission is retained in the native Store through all later
    // reads. No ordinary pooled command may open while it remains live.
    let backend=SliceBackend::load_pooled_readonly(&path).map_err(map)?;
    check_type(&path,SliceBackend::NAME)?;
    let store=Store::new(Box::new(backend),Signer::new(None,Vec::new()),merge_options);
    let id=CommitId::try_from_hex(id).filter(|i|i.as_bytes().len()==store.commit_id_length() && (bookmark.is_none() || i.hex()==id))
        .ok_or_else(||invalid("expected full native commit ID"))?;
    let heads_path=repo.join("op_heads");
    check_type(&heads_path,SimpleOpHeadsStore::NAME)?;
    dir(&heads_path.join("heads"))?;
    let operations=repo.join("op_store");
    check_type(&operations,SimpleOpStore::NAME)?;
    dir(&operations.join("operations"))?;dir(&operations.join("views"))?;
    // Only direct read methods: no reconciliation, index rebuild, workspace
    // snapshot, operation/commit creation, or mutation of ref metadata.
    let heads=SimpleOpHeadsStore::load(&heads_path).get_op_heads().await.map_err(map)?;
    let op_store=SimpleOpStore::load(&operations,RootOperationData{root_commit_id:store.root_commit_id().clone()});
    let [head]=heads.as_slice() else {return Err(invalid("resolve multiple published operation heads before mounting"));};
    if head.as_bytes().len()!=op_store.root_operation_id().as_bytes().len(){return Err(invalid("invalid operation head ID length"));}
    let op=op_store.read_operation(head).await.map_err(map)?;
    let view=op_store.read_view(&op.view_id).await.map_err(map)?;
    if let Some(name)=bookmark {
        crate::ref_publication::check_name(name)?;
        let found=view.local_bookmarks.iter().find(|(n,_)|n.as_str()==name)
            .and_then(|(_,target)|target.as_resolved())
            .and_then(|target|target.as_ref());
        if found!=Some(&id){return Err(invalid("overlay base is not the current resolved bookmark head"));}
    }
    let generation=head.hex();
    // Deliberately narrower than the regular mount-revision index lookup:
    // only visible heads in the current published operation and their actual
    // ancestors. A raw local commit file (including an orphan) is insufficient.
    let mut seeds:Vec<_>=view.head_ids.into_iter().collect();
    seeds.sort();
    if seeds.is_empty(){return Err(invalid("empty published head view"));}
    let mut queue=VecDeque::new();let mut seen=HashSet::new();
    fn enqueue(id:CommitId,id_len:usize,max:usize,seen:&mut HashSet<CommitId>,queue:&mut VecDeque<CommitId>)->io::Result<()> {
        if id.as_bytes().len()!=id_len{return Err(invalid("invalid published commit ID length"));}
        if seen.insert(id.clone()){
            if seen.len()>max {return Err(invalid("published ancestry exceeds max-commits budget"));}
            queue.push_back(id);
        }
        Ok(())
    }
    for seed in seeds{enqueue(seed,store.commit_id_length(),max_commits,&mut seen,&mut queue)?;}
    while let Some(next)=queue.pop_front() {
        let commit=store.get_commit_async(&next).await.map_err(map)?;
        if next==id {
            let root=commit.tree().tree_ids().as_resolved().cloned()
                .ok_or_else(||invalid("unresolved conflict tree cannot be projected"))?;
            store.get_tree(RepoPathBuf::root(),&root).await.map_err(map)?;
            return Ok((Projection::fixed(store,root)?,generation));
        }
        for parent in commit.parent_ids() {enqueue(parent.clone(),store.commit_id_length(),max_commits,&mut seen,&mut queue)?;}
    }
    Err(invalid("commit is not reachable from this repository's current published heads"))
}
