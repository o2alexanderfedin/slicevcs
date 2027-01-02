//! Exact renames: one walk over two trees and one rule that pairs a removed
//! path with an added path of the same content, in the order that Git uses.
//! No file content is read, and nothing is saved.
use std::{cmp::Ordering,collections::{HashMap,VecDeque}};
use jj_core::object_id::ObjectId;
use jj_lib::{
    backend::{Backend,BackendError,FileId,TreeId,TreeValue},
    repo_path::RepoPathBuf,
};
use serde::Serialize;

/// A file, symlink, Gitlink or folder that was added, removed or changed type.
/// A folder with changes inside only gives no item of its own.
#[derive(Clone,Debug)]
pub(crate) struct Change{
    pub(crate) path:RepoPathBuf,
    pub(crate) before:Option<TreeValue>,
    pub(crate) after:Option<TreeValue>,
}
impl Change{
    /// Whether two changes of one path, from different parents, are the same
    /// step: the same result, from the same file or from no file.
    pub(crate) fn agrees(&self,other:&Change)->bool{
        self.after==other.after&&(self.before==other.before
            ||is_gone(self.before.as_ref())&&is_gone(other.before.as_ref()))
    }
}
#[derive(Default,Serialize)]
pub(crate) struct Counts{
    pub(crate) tree_reads:u64,
    pub(crate) entries_compared:u64,
    pub(crate) equal_subtrees_skipped:u64,
    pub(crate) changes:u64,
}
pub(crate) struct Limits{
    pub(crate) depth:usize,
    pub(crate) tree_reads:u64,
    // Collected changes, not compared entries.
    pub(crate) changes:u64,
}
impl Default for Limits{
    fn default()->Self{Self{depth:256,tree_reads:1_000_000,changes:2_000_000}}
}
#[derive(Debug)]
pub(crate) enum CollectError{
    Limit,
    Read(BackendError),
}

/// The changes from `before` to `after`, in no fixed order. Equal trees are
/// not read. An explicit stack keeps the future `Send`.
pub(crate) async fn collect(
    backend:&dyn Backend,before:&TreeId,after:&TreeId,limits:&Limits,counts:&mut Counts,
)->Result<Vec<Change>,CollectError>{
    let mut changes=Vec::new();
    let mut stack=vec![(RepoPathBuf::root(),Some(before.clone()),Some(after.clone()),0)];
    while let Some((path,a,b,depth))=stack.pop(){
        if a==b{
            if a.is_some(){counts.equal_subtrees_skipped+=1;}
            continue
        }
        if depth>limits.depth{return Err(CollectError::Limit)}
        let requested=a.is_some() as u64+b.is_some() as u64;
        if counts.tree_reads+requested>limits.tree_reads{return Err(CollectError::Limit)}
        let left=if let Some(id)=&a{
            counts.tree_reads+=1;
            Some(backend.read_tree(&path,id).await.map_err(CollectError::Read)?)
        }else{None};
        let right=if let Some(id)=&b{
            counts.tree_reads+=1;
            Some(backend.read_tree(&path,id).await.map_err(CollectError::Read)?)
        }else{None};
        let mut x=left.iter().flat_map(|t|t.entries()).peekable();
        let mut y=right.iter().flat_map(|t|t.entries()).peekable();
        loop{
            let order=match (x.peek(),y.peek()){
                (None,None)=>break,
                (Some(_),None)=>Ordering::Less,
                (None,Some(_))=>Ordering::Greater,
                (Some(l),Some(r))=>l.name().cmp(r.name()),
            };
            let l=if order!=Ordering::Greater{x.next()}else{None};
            let r=if order!=Ordering::Less{y.next()}else{None};
            let Some(name)=l.as_ref().map(|e|e.name()).or_else(||r.as_ref().map(|e|e.name())) else{break};
            let lv=l.map(|e|e.value());
            let rv=r.map(|e|e.value());
            counts.entries_compared+=1;
            let (ld,rd)=(dir(lv),dir(rv));
            if lv==rv{
                if ld.is_some(){counts.equal_subtrees_skipped+=1;}
                continue
            }
            let child=path.join(name);
            if ld.is_none()||rd.is_none(){
                if counts.changes>=limits.changes{return Err(CollectError::Limit)}
                changes.push(Change{path:child.clone(),before:lv.cloned(),after:rv.cloned()});
                counts.changes+=1;
            }
            if ld.is_some()||rd.is_some(){
                stack.push((child,ld.cloned(),rd.cloned(),depth+1));
            }
        }
    }
    Ok(changes)
}
fn dir(v:Option<&TreeValue>)->Option<&TreeId>{
    match v{Some(TreeValue::Tree(id))=>Some(id),_=>None}
}

// The kind and the content ID. The executable bit is not part of it.
type Key<'a>=(bool,&'a [u8]);
fn key<'a>(value:Option<&'a TreeValue>,empty:&FileId)->Option<Key<'a>>{
    match value{
        Some(TreeValue::File{id,..}) if id!=empty=>Some((false,id.as_bytes())),
        Some(TreeValue::Symlink(id))=>Some((true,id.as_bytes())),
        _=>None,
    }
}
// A removed or added leaf: a file or symlink on one side, and nothing or a
// folder on the other side.
fn is_gone(value:Option<&TreeValue>)->bool{matches!(value,None|Some(TreeValue::Tree(_)))}
fn name(change:&Change)->&str{
    change.path.split().map_or("",|(_,name)|name.as_internal_str())
}
// Byte order of the full path, as in Git. The order of `RepoPath` is not this.
fn path_order(a:&(&Change,Key),b:&(&Change,Key))->Ordering{
    a.0.path.as_internal_file_string().cmp(b.0.path.as_internal_file_string())
}
fn next_unused(queue:Option<&mut VecDeque<usize>>,used:&[bool])->Option<usize>{
    let queue=queue?;
    while let Some(i)=queue.pop_front(){
        if !used[i]{return Some(i)}
    }
    None
}

/// The exact renames as (removed, added). Each added path, in path order, takes
/// an unused removed path with the same content: the first with the same file
/// name, else the first. Empty files are never paired. Unlike Git, there is no
/// limit of 100 candidates.
pub(crate) fn pair<'a>(changes:&'a [Change],empty:&FileId)->Vec<(&'a Change,&'a Change)>{
    let mut removed=Vec::new();
    let mut added=Vec::new();
    for change in changes{
        let (before,after)=(change.before.as_ref(),change.after.as_ref());
        if is_gone(after)&&let Some(key)=key(before,empty){removed.push((change,key));}
        if is_gone(before)&&let Some(key)=key(after,empty){added.push((change,key));}
    }
    removed.sort_by(path_order);
    added.sort_by(path_order);
    let mut by_key:HashMap<Key<'a>,VecDeque<usize>>=HashMap::new();
    let mut by_name:HashMap<(Key<'a>,&'a str),VecDeque<usize>>=HashMap::new();
    for (i,&(change,key)) in removed.iter().enumerate(){
        by_key.entry(key).or_default().push_back(i);
        by_name.entry((key,name(change))).or_default().push_back(i);
    }
    let mut used=vec![false;removed.len()];
    let mut pairs=Vec::new();
    for (change,key) in added{
        let found=next_unused(by_name.get_mut(&(key,name(change))),&used)
            .or_else(||next_unused(by_key.get_mut(&key),&used));
        if let Some(i)=found{
            used[i]=true;
            pairs.push((removed[i].0,change));
        }
    }
    pairs
}

#[cfg(test)]
mod tests{
    use super::*;
    use futures::executor::block_on;
    use jj_lib::{backend::{CommitId,CopyId,SymlinkId,Tree},repo_path::{RepoPath,RepoPathComponentBuf}};
    use jj_simple_stores::simple_backend::SimpleBackend;

    fn file(id:u8)->TreeValue{
        TreeValue::File{id:FileId::from_bytes(&[id]),executable:false,copy_id:CopyId::placeholder()}
    }
    fn link(id:u8)->TreeValue{TreeValue::Symlink(SymlinkId::from_bytes(&[id]))}
    fn change(path:&str,before:Option<TreeValue>,after:Option<TreeValue>)->Change{
        Change{path:RepoPathBuf::from_internal_string(path).unwrap(),before,after}
    }
    fn removed(path:&str,value:TreeValue)->Change{change(path,Some(value),None)}
    fn added(path:&str,value:TreeValue)->Change{change(path,None,Some(value))}
    // The pairs as "old>new". File ID 0 is the empty file here.
    fn pairs(changes:&[Change])->Vec<String>{
        pair(changes,&FileId::from_bytes(&[0])).into_iter()
            .map(|(a,b)|format!("{}>{}",a.path.as_internal_file_string(),b.path.as_internal_file_string()))
            .collect()
    }

    #[test]
    fn follows_git_order(){
        assert_eq!(pairs(&[removed("p/name",file(1)),added("a/other",file(1)),added("z/name",file(1))]),
            ["p/name>a/other"]);
        assert_eq!(pairs(&[removed("s/a",file(1)),removed("s/b",file(1)),added("t/b",file(1)),added("t/c",file(1))]),
            ["s/b>t/b","s/a>t/c"]);
        // `a.txt` is before `a/b` in byte order, and after it in `RepoPath` order.
        assert_eq!(pairs(&[removed("a/b",file(1)),removed("a.txt",file(1)),added("x",file(1))]),["a.txt>x"]);
        assert_eq!(pairs(&[removed("x",file(1)),added("a/b",file(1)),added("a.txt",file(1))]),["x>a.txt"]);
    }

    #[test]
    fn kinds_and_modes(){
        assert_eq!(pairs(&[removed("old",link(1)),added("new",link(1))]),["old>new"]);
        assert!(pairs(&[removed("old",link(1)),added("new",file(1))]).is_empty());
        assert!(pairs(&[removed("old",file(1)),added("new",link(1))]).is_empty());
        let executable=TreeValue::File{id:FileId::from_bytes(&[1]),executable:true,copy_id:CopyId::placeholder()};
        assert_eq!(pairs(&[removed("old",file(1)),added("new",executable)]),["old>new"]);
        let gitlink=TreeValue::GitSubmodule(CommitId::from_bytes(&[1]));
        assert!(pairs(&[removed("old",gitlink.clone()),added("new",gitlink)]).is_empty());
        let folder=TreeValue::Tree(TreeId::from_bytes(&[1]));
        assert!(pairs(&[removed("old",folder.clone()),added("new",folder)]).is_empty());
        // A kept source is no change. A modified or retyped source is not removed.
        assert!(pairs(&[added("copy",file(1))]).is_empty());
        assert!(pairs(&[change("old",Some(file(1)),Some(file(2))),added("new",file(1))]).is_empty());
        assert!(pairs(&[change("old",Some(file(1)),Some(link(2))),added("new",file(1))]).is_empty());
    }

    #[test]
    fn empty_files_never_pair(){
        assert!(pairs(&[removed("old",file(0)),added("new",file(0))]).is_empty());
        assert!(pairs(&[removed("a/same",file(0)),added("b/same",file(0))]).is_empty());
    }

    #[test]
    fn more_than_100_candidates(){
        let mut changes:Vec<Change>=(0..120).map(|i|removed(&format!("s/f{i:03}"),file(1))).collect();
        changes.push(removed("s/target",file(1)));
        changes.push(added("t/target",file(1)));
        assert_eq!(pairs(&changes),["s/target>t/target"]);
    }

    fn store()->(tempfile::TempDir,SimpleBackend){
        let dir=tempfile::tempdir().unwrap();
        let backend=SimpleBackend::init(dir.path());
        (dir,backend)
    }
    fn tree(backend:&SimpleBackend,entries:Vec<(&str,TreeValue)>)->TreeId{
        let tree=Tree::from_sorted_entries(entries.into_iter()
            .map(|(name,value)|(RepoPathComponentBuf::new(name.to_owned()).unwrap(),value))
            .collect());
        block_on(backend.write_tree(RepoPath::root(),&tree)).unwrap()
    }
    fn walked(backend:&SimpleBackend,a:&TreeId,b:&TreeId,limits:&Limits,counts:&mut Counts)->Result<Vec<Change>,CollectError>{
        block_on(collect(backend,a,b,limits,counts))
    }

    #[test]
    fn file_and_folder_swap(){
        let (_dir,backend)=store();
        let inner=TreeValue::Tree(tree(&backend,vec![("inner",file(1))]));
        let x=TreeValue::Tree(tree(&backend,vec![("x",file(2))]));
        let before=tree(&backend,vec![("d",x),("f",file(1))]);
        let after=tree(&backend,vec![("d",file(2)),("f",inner)]);
        let changes=walked(&backend,&before,&after,&Limits::default(),&mut Counts::default()).unwrap();
        assert_eq!(pairs(&changes),["d/x>d","f>f/inner"]);
    }

    #[test]
    fn same_input_same_pairs(){
        let mut changes=vec![removed("s/a",file(1)),removed("s/b",file(1)),removed("s/c",file(1)),
            added("t/b",file(1)),added("t/d",file(1))];
        let expected=pairs(&changes);
        changes.reverse();
        assert_eq!(pairs(&changes),expected);
        changes.rotate_left(2);
        assert_eq!(pairs(&changes),expected);
    }

    #[test]
    fn collect_counts_and_limits(){
        let (_dir,backend)=store();
        let sub=TreeValue::Tree(tree(&backend,vec![("inner",file(1))]));
        let before=tree(&backend,vec![("sub",sub)]);
        let after=tree(&backend,vec![]);
        let mut counts=Counts::default();
        let same=walked(&backend,&before,&before,&Limits::default(),&mut counts).unwrap();
        assert!(same.is_empty());
        assert_eq!((counts.tree_reads,counts.equal_subtrees_skipped),(0,1));
        let all=walked(&backend,&before,&after,&Limits::default(),&mut Counts::default()).unwrap();
        assert_eq!(all.len(),2);
        for limits in [Limits{depth:0,..Limits::default()},Limits{tree_reads:2,..Limits::default()},
            Limits{changes:1,..Limits::default()}]{
            let result=walked(&backend,&before,&after,&limits,&mut Counts::default());
            assert!(matches!(result,Err(CollectError::Limit)));
        }
    }
}
