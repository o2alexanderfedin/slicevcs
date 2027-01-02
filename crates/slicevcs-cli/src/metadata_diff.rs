//! Metadata-only immutable revision diff, with exact renames. No file/chunk
//! reads or worktree snapshots. Equal native tree IDs prune entire subtrees.
use std::{collections::HashSet,io::{self,Write}};
use jj_core::backend::{TreeId,TreeValue};
use jj_lib::{backend::FileId,repo_path::RepoPathBuf};
use serde_json::{Value,json};
use crate::{backend::SliceBackend,renames::{self,Change,CollectError,Counts,Limits}};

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
// The folder side of a value.
fn folder(v:Option<&TreeValue>)->Option<&TreeValue>{
    v.filter(|v|matches!(v,TreeValue::Tree(_)))
}
fn content_changed(a:Option<&TreeValue>,b:Option<&TreeValue>)->Option<bool>{
    match (a,b){
        (Some(TreeValue::File{id:a,..}),Some(TreeValue::File{id:b,..}))=>Some(a!=b),
        (Some(TreeValue::Symlink(a)),Some(TreeValue::Symlink(b)))=>Some(a!=b),
        (Some(TreeValue::GitSubmodule(a)),Some(TreeValue::GitSubmodule(b)))=>Some(a!=b),
        _=>None,
    }
}
// One change record. `old_path` is set for a rename only.
struct Row<'a>{
    path:&'a str,
    old_path:Option<&'a str>,
    before:Option<&'a TreeValue>,
    after:Option<&'a TreeValue>,
}
impl Row<'_>{
    fn change(&self)->&'static str{
        if self.old_path.is_some(){"renamed"}
        else if self.before.is_none(){"added"}
        else if self.after.is_none(){"removed"}
        else if kind(self.before)!=kind(self.after){"type_changed"}
        else{"modified"}
    }
    fn json(&self)->Value{
        let (a,b)=(self.before,self.after);
        let mode_changed=match(a,b){
            (Some(TreeValue::File{executable:a,..}),Some(TreeValue::File{executable:b,..}))=>Some(a!=b),_=>None,
        };
        let copy_metadata_changed=match(a,b){
            (Some(TreeValue::File{copy_id:a,..}),Some(TreeValue::File{copy_id:b,..}))=>Some(a!=b),_=>None,
        };
        let mut v=json!({"record":"change","path":self.path,"change":self.change(),
            "before":describe(a),"after":describe(b),"content_changed":content_changed(a,b),
            "executable_changed":mode_changed,"copy_metadata_changed":copy_metadata_changed});
        if let Some(old_path)=self.old_path{v["old_path"]=json!(old_path);}
        v
    }
}
// Pairs the renames and puts the records in the order of their paths.
fn rows<'a>(changes:&'a [Change],empty:&FileId)->Vec<Row<'a>>{
    let pairs=renames::pair(changes,empty);
    let paired:HashSet<&RepoPathBuf>=pairs.iter()
        .flat_map(|&(removed,added)|[&removed.path,&added.path]).collect();
    let mut rows=Vec::new();
    for change in changes{
        let (mut before,mut after)=(change.before.as_ref(),change.after.as_ref());
        // A rename takes the file side of a change. A folder side stays.
        if paired.contains(&change.path){
            (before,after)=(folder(before),folder(after));
            if before.is_none()&&after.is_none(){continue}
        }
        rows.push(Row{path:change.path.as_internal_file_string(),old_path:None,before,after});
    }
    for (removed,added) in pairs{
        rows.push(Row{path:added.path.as_internal_file_string(),
            old_path:Some(removed.path.as_internal_file_string()),
            before:removed.before.as_ref(),after:added.after.as_ref()});
    }
    // Byte order of the path. A removed folder comes before a file at its path.
    rows.sort_by_key(|row|(row.path,row.change()!="removed"));
    rows
}
pub(crate) async fn diff(backend:&SliceBackend,a:&TreeId,b:&TreeId,max_changes:u64,out:&mut dyn Write)->io::Result<()>{
    if max_changes==0||max_changes>1_000_000{return Err(err("max-changes must be 1..=1000000"))}
    // A rename is one record for two changes, so the walk may collect twice the limit.
    let limits=Limits{changes:max_changes*2,..Limits::default()};
    let mut counts=Counts::default();
    let changes=renames::collect(backend,a,b,&limits,&mut counts).await.map_err(|e|match e{
        CollectError::Limit=>err("metadata diff limit exceeded (changes, depth or tree reads); nothing printed"),
        CollectError::Read(e)=>io::Error::other(e),
    })?;
    let rows=rows(&changes,&backend.empty_file_id()?);
    if rows.len() as u64>max_changes{return Err(err("metadata diff change limit exceeded; nothing printed"))}
    counts.changes=rows.len() as u64;
    emit(out,&json!({"record":"header","format":"slicevcs-metadata-diff-v2","trusted_local_only":true}))?;
    for row in &rows{emit(out,&row.json())?;}
    emit(out,&json!({"record":"complete","counts":counts,"file_payload_reads":crate::backend::content_reads()}))
}

#[cfg(test)]
mod tests{
    use super::*;
    use futures::executor::block_on;
    use jj_lib::{backend::{Backend,CopyId,Tree},repo_path::{RepoPath,RepoPathComponentBuf}};

    fn backend()->(tempfile::TempDir,SliceBackend){
        let dir=tempfile::tempdir().unwrap();
        let backend=SliceBackend::init(dir.path(),false).unwrap();
        (dir,backend)
    }
    // No content is read, so a made-up file ID is enough.
    fn file(id:u8,executable:bool)->TreeValue{
        TreeValue::File{id:FileId::from_bytes(&[id]),executable,copy_id:CopyId::placeholder()}
    }
    // Entries are given in name order.
    fn tree(backend:&SliceBackend,entries:Vec<(&str,TreeValue)>)->TreeId{
        let tree=Tree::from_sorted_entries(entries.into_iter()
            .map(|(name,value)|(RepoPathComponentBuf::new(name.to_owned()).unwrap(),value))
            .collect());
        block_on(backend.write_tree(RepoPath::root(),&tree)).unwrap()
    }
    fn run(backend:&SliceBackend,a:&TreeId,b:&TreeId,max_changes:u64)->(bool,Vec<Value>){
        let mut out=Vec::new();
        let passed=block_on(diff(backend,a,b,max_changes,&mut out)).is_ok();
        let lines=String::from_utf8(out).unwrap().lines()
            .map(|line|serde_json::from_str(line).unwrap()).collect();
        (passed,lines)
    }
    // Each change record as "change old_path>path".
    fn records(backend:&SliceBackend,a:&TreeId,b:&TreeId)->Vec<String>{
        let (passed,lines)=run(backend,a,b,100);
        assert!(passed);
        lines.iter().filter(|v|v["record"]=="change")
            .map(|v|format!("{} {}>{}",v["change"].as_str().unwrap(),
                v["old_path"].as_str().unwrap_or(""),v["path"].as_str().unwrap()))
            .collect()
    }

    #[test]
    fn rename_is_one_record(){
        let (_dir,backend)=backend();
        let a=tree(&backend,vec![("old",file(1,false))]);
        let b=tree(&backend,vec![("new",file(1,true))]);
        let (passed,lines)=run(&backend,&a,&b,10);
        assert!(passed);
        assert_eq!(lines.len(),3);
        assert_eq!(lines[0]["format"],"slicevcs-metadata-diff-v2");
        assert_eq!(lines[1],json!({"record":"change","path":"new","old_path":"old","change":"renamed",
            "before":{"kind":"file","executable":false},"after":{"kind":"file","executable":true},
            "content_changed":false,"executable_changed":true,"copy_metadata_changed":false}));
        assert_eq!(lines[2]["counts"]["changes"],1);
    }

    #[test]
    fn folder_side_has_its_own_record(){
        let (_dir,backend)=backend();
        let x=TreeValue::Tree(tree(&backend,vec![("x",file(2,false))]));
        let inner=TreeValue::Tree(tree(&backend,vec![("inner",file(1,false))]));
        let a=tree(&backend,vec![("d",x),("f",file(1,false))]);
        let b=tree(&backend,vec![("d",file(2,false)),("f",inner)]);
        assert_eq!(records(&backend,&a,&b),
            ["removed >d","renamed d/x>d","added >f","renamed f>f/inner"]);
        let (_,lines)=run(&backend,&a,&b,100);
        assert_eq!(lines[1]["before"],json!({"kind":"directory"}));
        assert_eq!(lines[1]["after"],Value::Null);
        assert_eq!(lines[3]["before"],Value::Null);
        assert_eq!(lines[3]["after"],json!({"kind":"directory"}));
    }

    #[test]
    fn records_are_in_path_order(){
        let (_dir,backend)=backend();
        let sub=TreeValue::Tree(tree(&backend,vec![("b",file(1,false))]));
        let a=tree(&backend,vec![("z",file(3,false))]);
        let b=tree(&backend,vec![("a",sub),("a.txt",file(2,false)),("b",file(3,false))]);
        assert_eq!(records(&backend,&a,&b),["added >a","added >a.txt","added >a/b","renamed z>b"]);
    }

    #[test]
    fn passed_limit_prints_nothing(){
        let (_dir,backend)=backend();
        let empty=tree(&backend,vec![]);
        let old=tree(&backend,vec![("o1",file(1,false)),("o2",file(2,false)),("o3",file(3,false))]);
        let new=tree(&backend,vec![("p1",file(1,false)),("p2",file(2,false)),("p3",file(3,false))]);
        // All renames: the walk stops.
        assert_eq!(run(&backend,&old,&new,2),(false,vec![]));
        // Only additions: the walk ends, and the records are counted.
        assert_eq!(run(&backend,&empty,&new,2),(false,vec![]));
        let (passed,lines)=run(&backend,&old,&new,3);
        assert!(passed);
        assert_eq!(lines.len(),5);
        assert_eq!(lines[4]["record"],"complete");
    }

    #[test]
    fn changed_gitlink_is_reported_as_gitlink(){
        let (_dir,backend)=backend();
        let gitlink=|id:u8|TreeValue::GitSubmodule(jj_lib::backend::CommitId::from_bytes(&[id;20]));
        let a=tree(&backend,vec![("sub",gitlink(1))]);
        let b=tree(&backend,vec![("sub",gitlink(2))]);
        let (passed,lines)=run(&backend,&a,&b,10);
        assert!(passed);
        assert_eq!(lines[1],json!({"record":"change","path":"sub","change":"modified",
            "before":{"kind":"gitlink"},"after":{"kind":"gitlink"},
            "content_changed":true,"executable_changed":null,"copy_metadata_changed":null}));
    }

    #[test]
    fn missing_tree_prints_nothing(){
        let (_dir,backend)=backend();
        let a=tree(&backend,vec![("a",file(1,false))]);
        let missing=TreeValue::Tree(TreeId::from_bytes(&[9;64]));
        let b=tree(&backend,vec![("d",missing)]);
        assert_eq!(run(&backend,&a,&b,10),(false,vec![]));
    }
}
