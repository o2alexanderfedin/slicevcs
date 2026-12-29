//! Metadata-only immutable revision diff. No file/chunk reads or worktree
//! snapshots. Equal native tree IDs prune entire subtrees.
use std::{cmp::Ordering,io::{self,Write},sync::Arc};
use jj_core::backend::{TreeId,TreeValue};
use jj_lib::{repo_path::{RepoPath,RepoPathBuf},store::Store};
use serde::Serialize;
use serde_json::{Value,json};

const MAX_DEPTH:usize=256;
const MAX_TREE_READS:u64=1_000_000;
#[derive(Default,Serialize)]
struct Counts{
    tree_reads:u64,
    entries_compared:u64,
    equal_subtrees_skipped:u64,
    changes:u64,
}
fn err(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidData,s.to_owned())}
fn emit(out:&mut dyn Write,v:&Value)->io::Result<()>{
    serde_json::to_writer(&mut *out,v).map_err(io::Error::other)?;
    out.write_all(b"\n")
}
fn kind(v:Option<&TreeValue>)->&'static str{
    match v{
        None=>"absent",
        Some(TreeValue::File{..})=>"file",
        Some(TreeValue::Symlink(_))=>"symlink",
        Some(TreeValue::Tree(_))=>"directory",
        Some(TreeValue::GitSubmodule(_))=>"gitlink",
    }
}
fn describe(v:Option<&TreeValue>)->Value{
    match v{
        None=>Value::Null,
        Some(TreeValue::File{executable,..})=>json!({"kind":"file","executable":executable}),
        v=>json!({"kind":kind(v)}),
    }
}
fn dir(v:Option<&TreeValue>)->Option<&TreeId>{
    match v{Some(TreeValue::Tree(id))=>Some(id),_=>None}
}
fn content_changed(a:Option<&TreeValue>,b:Option<&TreeValue>)->Option<bool>{
    match (a,b){
        (Some(TreeValue::File{id:a,..}),Some(TreeValue::File{id:b,..}))=>Some(a!=b),
        (Some(TreeValue::Symlink(a)),Some(TreeValue::Symlink(b)))=>Some(a!=b),
        (Some(TreeValue::GitSubmodule(a)),Some(TreeValue::GitSubmodule(b)))=>Some(a!=b),
        _=>None,
    }
}
async fn walk(
    store:&Arc<Store>,path:&RepoPath,a:Option<&TreeId>,b:Option<&TreeId>,
    depth:usize,max_changes:u64,counts:&mut Counts,out:&mut dyn Write,
)->io::Result<()>{
    if a==b{
        if a.is_some(){counts.equal_subtrees_skipped+=1;}
        return Ok(())
    }
    if depth>MAX_DEPTH{return Err(err("metadata diff depth exceeds limit"))}
    let requested=a.is_some() as u64+b.is_some() as u64;
    if counts.tree_reads+requested>MAX_TREE_READS{return Err(err("metadata diff tree read limit exceeded"))}
    // These count requests to Store::get_tree, not physical IO or cache misses.
    let left=if let Some(id)=a{
        counts.tree_reads+=1;
        Some(store.get_tree(path.to_owned(),id).await.map_err(io::Error::other)?)
    }else{None};
    let right=if let Some(id)=b{
        counts.tree_reads+=1;
        Some(store.get_tree(path.to_owned(),id).await.map_err(io::Error::other)?)
    }else{None};
    // Merge join existing sorted metadata iterators: no cloning an entire wide
    // directory into a new work queue. At most MAX_DEPTH active tree frames.
    let mut x=left.iter().flat_map(|t|t.entries_non_recursive()).peekable();
    let mut y=right.iter().flat_map(|t|t.entries_non_recursive()).peekable();
    loop{
        let order=match (x.peek(),y.peek()){
            (None,None)=>break,
            (Some(_),None)=>Ordering::Less,
            (None,Some(_))=>Ordering::Greater,
            (Some(l),Some(r))=>l.name().cmp(r.name()),
        };
        let l=if order!=Ordering::Greater{x.next()}else{None};
        let r=if order!=Ordering::Less{y.next()}else{None};
        let name=l.as_ref().map(|e|e.name()).or_else(||r.as_ref().map(|e|e.name())).ok_or_else(||err("empty diff pair"))?;
        let lv=l.as_ref().map(|e|e.value());
        let rv=r.as_ref().map(|e|e.value());
        counts.entries_compared+=1;
        let (ld,rd)=(dir(lv),dir(rv));
        if lv==rv{
            if ld.is_some(){counts.equal_subtrees_skipped+=1;}
            continue
        }
        let child=path.join(name);
        // A modified directory itself is not a change record solely because
        // descendants differ. Added/removed/type transitions are explicit.
        if ld.is_none()||rd.is_none(){
            if counts.changes>=max_changes{return Err(err("metadata diff change limit exceeded; output incomplete"))}
            let change=if lv.is_none(){"added"}else if rv.is_none(){"removed"}else if kind(lv)!=kind(rv){"type_changed"}else{"modified"};
            let mode_changed=match(lv,rv){
                (Some(TreeValue::File{executable:a,..}),Some(TreeValue::File{executable:b,..}))=>Some(a!=b),_=>None,
            };
            let copy_metadata_changed=match(lv,rv){
                (Some(TreeValue::File{copy_id:a,..}),Some(TreeValue::File{copy_id:b,..}))=>Some(a!=b),_=>None,
            };
            emit(out,&json!({"record":"change","path":child.as_internal_file_string(),"change":change,
                "before":describe(lv),"after":describe(rv),"content_changed":content_changed(lv,rv),
                "executable_changed":mode_changed,"copy_metadata_changed":copy_metadata_changed}))?;
            counts.changes+=1;
        }
        if ld.is_some()||rd.is_some(){
            Box::pin(walk(store,&child,ld,rd,depth+1,max_changes,counts,out)).await?;
        }
    }
    Ok(())
}
pub(crate) async fn diff(store:&Arc<Store>,a:&TreeId,b:&TreeId,max_changes:u64,out:&mut dyn Write)->io::Result<()>{
    if max_changes==0||max_changes>1_000_000{return Err(err("max-changes must be 1..=1000000"))}
    let mut counts=Counts::default();
    emit(out,&json!({"record":"header","format":"slicevcs-metadata-diff-v1","trusted_local_only":true}))?;
    walk(store,RepoPathBuf::root().as_ref(),Some(a),Some(b),0,max_changes,&mut counts,out).await?;
    emit(out,&json!({"record":"complete","counts":counts,"file_payload_reads":0}))
}
