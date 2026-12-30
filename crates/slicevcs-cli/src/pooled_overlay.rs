//! Durable private staging for a fixed immutable pooled revision.
//! Whole-file puts and tombstones only. No publication, mount callbacks,
//! shared-store writes, or implicit working-copy snapshot are performed here.
use std::{fs,io::{self,Read,Write,Seek,SeekFrom},path::{Path,PathBuf},os::unix::fs::{DirBuilderExt,PermissionsExt}};
use jj_core::files::MergeOptions;
use jj_lib::{backend::TreeValue,repo_path::RepoPath};
use serde::{Deserialize,Serialize};
use crate::{pool::{self,OverlayBinding},pooled_revision,projection::Projection};

const MARKER:&str="overlay.json";
const LOCK:&str="lock";
const RECORD:&str="entry";
fn invalid(s:impl Into<String>)->io::Error {io::Error::new(io::ErrorKind::InvalidData,s.into())}
fn not_found()->io::Error {io::Error::new(io::ErrorKind::NotFound,"staged path not found")}
fn dir(p:&Path)->io::Result<()> {if !fs::symlink_metadata(p)?.is_dir(){return Err(invalid("expected real overlay directory"));}Ok(())}
fn regular(p:&Path)->io::Result<()> {if !fs::symlink_metadata(p)?.is_file(){return Err(invalid("expected regular overlay file"));}Ok(())}
fn sync_dir(p:&Path)->io::Result<()> {fs::File::open(p)?.sync_all()}
fn private_dir(p:&Path)->io::Result<()> {
    let mut d=fs::DirBuilder::new();d.mode(0o700);d.create(p)
}
fn read_marker(root:&Path)->io::Result<State> {
    let p=root.join(MARKER);regular(&p)?;
    let mut bytes=Vec::new();fs::File::open(p)?.take(65537).read_to_end(&mut bytes)?;
    if bytes.len()>65536{return Err(invalid("oversized overlay marker"));}
    let state:State=serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if state.version!=1||state.directory!=root{return Err(invalid("invalid or relocated overlay"));}
    Ok(state)
}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct State {version:u32,directory:PathBuf,binding:OverlayBinding,commit:String}
fn new_path(p:&Path)->io::Result<PathBuf> {
    let name=p.file_name().ok_or_else(||invalid("missing overlay directory name"))?;
    let parent=p.parent().ok_or_else(||invalid("missing overlay parent"))?.canonicalize()?;
    Ok(parent.join(name))
}
pub(crate) async fn init(repo:&Path, root:&Path, commit:&str, options:MergeOptions)->io::Result<()> {
    let root=new_path(root)?;
    let view=pooled_revision::open(repo,commit,100_000,options).await?;
    let binding=pool::overlay_binding(repo,&root)?;
    private_dir(&root)?; // never reuse existing/half-initialized storage
    private_dir(&root.join("records"))?;
    fs::OpenOptions::new().write(true).create_new(true).open(root.join(LOCK))?.sync_all()?;
    let state=State{version:1,directory:root.clone(),binding,commit:commit.into()};
    let mut temp=tempfile::NamedTempFile::new_in(&root)?;
    serde_json::to_writer(temp.as_file_mut(),&state).map_err(io::Error::other)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(root.join(MARKER)).map_err(|e|e.error)?;
    sync_dir(&root.join("records"))?;sync_dir(&root)?;
    sync_dir(root.parent().ok_or_else(||invalid("missing overlay parent"))?)?;
    drop(view);
    Ok(())
}

pub(crate) struct Overlay {root:PathBuf,view:Projection,_lock:fs::File}
enum Entry {Missing,Deleted,File{executable:bool,file:fs::File}}
impl Overlay {
    pub(crate) async fn open(repo:&Path,path:&Path,options:MergeOptions)->io::Result<Self> {
        dir(path)?;
        let root=path.canonicalize()?;
        if fs::metadata(&root)?.permissions().mode()&0o077!=0{return Err(invalid("overlay must be private (0700)"));}
        regular(&root.join(LOCK))?;
        let lock=fs::OpenOptions::new().read(true).write(true).open(root.join(LOCK))?;
        lock.try_lock().map_err(|e|io::Error::other(format!("overlay busy: {e:?}")))?;
        let state=read_marker(&root)?;
        // Shared, nonblocking pool acquisition while holding the private
        // overlay lock. Never upgrade to an exclusive pool lease in place.
        let view=pooled_revision::open(repo,&state.commit,100_000,options).await?;
        if pool::overlay_binding(repo,&root)?!=state.binding{return Err(invalid("overlay belongs to another repository/pool"));}
        dir(&root.join("records"))?;
        Ok(Self{root,view,_lock:lock})
    }
    fn path_components(path:&str)->io::Result<Vec<&str>> {
        if path.is_empty()||path.starts_with('/')||path.contains('\0')||
            path.split('/').any(|c|c.is_empty()||c=="."||c==".."||c==".jj"||c==".git"||c.len()>120) {
            return Err(invalid("expected repository-relative UTF-8 path (components 1..120 bytes; no control metadata)"));
        }
        RepoPath::from_internal_string(path).map_err(io::Error::other)?;
        Ok(path.split('/').collect())
    }
    // Hex encoding avoids case folding and collisions with the record file.
    // A long path may fail ordinary local filesystem limits, never escape.
    fn record_dir(&self,path:&str,create:bool)->io::Result<PathBuf>{
        let parts=Self::path_components(path)?;
        let mut p=self.root.join("records");
        for part in parts{
            let name:String=part.bytes().map(|b|format!("{b:02x}")).collect();
            let next=p.join(format!("p-{name}"));
            match fs::symlink_metadata(&next){
                Ok(m) if m.is_dir()=>{},
                Ok(_)=>return Err(invalid("invalid staging path directory")),
                Err(e) if e.kind()==io::ErrorKind::NotFound && create=>{
                    private_dir(&next)?;sync_dir(&next)?;sync_dir(&p)?;
                },
                Err(e)=>return Err(e),
            }
            p=next;
        }
        Ok(p)
    }
    fn entry(&self,path:&str)->io::Result<Entry>{
        let p=match self.record_dir(path,false){
            Ok(p)=>p.join(RECORD),
            Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(Entry::Missing),
            Err(e)=>return Err(e),
        };
        match regular(&p){
            Ok(())=>{},
            Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(Entry::Missing),
            Err(e)=>return Err(e),
        }
        let mut file=fs::File::open(p)?;let mut header=[0;2];file.read_exact(&mut header)?;
        match header {
            [0,0] if file.metadata()?.len()==2=>Ok(Entry::Deleted),
            [1,0]=>Ok(Entry::File{executable:false,file}),
            [1,1]=>Ok(Entry::File{executable:true,file}),
            _=>Err(invalid("invalid overlay record header")),
        }
    }
    async fn base_value(&self,path:&str)->io::Result<Option<TreeValue>>{
        Self::path_components(path)?;
        let root=self.view.active_root()?;
        if let Some((parent,_))=path.rsplit_once('/') {
            let p=RepoPath::from_internal_string(parent).map_err(io::Error::other)?;
            if !matches!(self.view.value(&root,p).await?,TreeValue::Tree(_)){
                return Err(invalid("staging parent must already be a directory in the base"));
            }
        }
        let p=RepoPath::from_internal_string(path).map_err(io::Error::other)?;
        match self.view.value(&root,p).await{
            Ok(v@TreeValue::File{..})=>Ok(Some(v)),
            Ok(_)=>Err(invalid("overlay supports regular files only")),
            Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),
            Err(e)=>Err(e),
        }
    }
    fn save(&self,path:&str,header:[u8;2],input:&mut dyn Read)->io::Result<()>{
        let p=self.record_dir(path,true)?;
        let record=p.join(RECORD);
        match regular(&record){Ok(())=>{},Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e)}
        let mut file=tempfile::NamedTempFile::new_in(&p)?;
        file.write_all(&header)?;
        io::copy(input,&mut file)?;
        file.as_file().sync_all()?;
        // Atomic record replacement: readers see either the previous complete
        // bytes or the new complete bytes, under the per-overlay process lock.
        file.persist(record).map_err(|e|e.error)?;
        sync_dir(&p)
    }
    pub(crate) async fn put(&self,path:&str,input:&mut dyn Read,executable:Option<bool>)->io::Result<()> {
        let base=self.base_value(path).await?;
        let mode=match self.entry(path)? {
            Entry::File{executable,..}=>executable,
            _=>matches!(base,Some(TreeValue::File{executable:true,..})),
        };
        self.save(path,[1,u8::from(executable.unwrap_or(mode))],input)
    }
    pub(crate) async fn delete(&self,path:&str)->io::Result<()> {
        let base=self.base_value(path).await?;
        match self.entry(path)? {
            Entry::Deleted=>return Ok(()),
            Entry::Missing if base.is_none()=>return Err(not_found()),
            _=>{},
        }
        self.save(path,[0,0],&mut io::empty())
    }
    pub(crate) async fn read(&self,path:&str,offset:u64,length:Option<u64>,out:&mut dyn Write)->io::Result<()> {
        let base=self.base_value(path).await?;
        let mut remaining=length.unwrap_or(u64::MAX);
        match self.entry(path)?{
            Entry::Deleted=>Err(not_found()),
            Entry::File{mut file,..}=>{
                let available=file.metadata()?.len().saturating_sub(2).saturating_sub(offset);
                let n=remaining.min(available);
                if n==0{return Ok(());}
                file.seek(SeekFrom::Start(offset.checked_add(2).ok_or_else(||invalid("offset overflow"))?))?;
                if io::copy(&mut file.take(n),out)?!=n{return Err(io::Error::new(io::ErrorKind::UnexpectedEof,"short overlay read"));}
                Ok(())
            },
            Entry::Missing=>{
                let Some(TreeValue::File{id,..})=base else{return Err(not_found());};
                let mut at=offset;
                while remaining>0 {
                    let bytes=self.view.range(&id,at,remaining.min(1024*1024) as usize)?;
                    if bytes.is_empty(){break;}
                    out.write_all(&bytes)?;
                    at=at.checked_add(bytes.len() as u64).ok_or_else(||invalid("offset overflow"))?;
                    remaining-=bytes.len() as u64;
                }
                Ok(())
            },
        }
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn paths_cannot_escape_or_address_control_metadata(){
        for p in ["","/etc/passwd","a/../b","x//y","a/./b",".jj/repo","a/.git/index","x/","x\0y"]{
            assert!(Overlay::path_components(p).is_err(),"{p:?}");
        }
        assert!(Overlay::path_components("src/main.rs").is_ok());
        assert!(Overlay::path_components("a/é").is_ok());
        assert!(Overlay::path_components(&"a".repeat(121)).is_err());
    }
}
