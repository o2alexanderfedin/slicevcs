//! Durable private staging for a fixed immutable pooled revision.
//! Whole-file puts and tombstones only. Local staging does not mutate the
//! shared store; preparation hands private records to the explicit CAS path.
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
struct State {version:u32,directory:PathBuf,binding:OverlayBinding,commit:String,
    #[serde(default)]
    publication:Option<PublicationBase>,
}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PublicationBase {pub(crate) bookmark:String,pub(crate) operation:String}
pub(crate) enum StagedChange {Delete,File{executable:bool,file:fs::File}}
pub(crate) struct Prepared {
    pub(crate) root:PathBuf,
    pub(crate) binding:OverlayBinding,
    pub(crate) commit:String,
    pub(crate) publication:PublicationBase,
    pub(crate) changes:Vec<(String,StagedChange)>,
    // Lock held across the entire writer admission/transaction. The
    // Projection and its shared admission are NOT retained here.
    _lock:fs::File,
}
fn new_path(p:&Path)->io::Result<PathBuf> {
    let name=p.file_name().ok_or_else(||invalid("missing overlay directory name"))?;
    let parent=p.parent().ok_or_else(||invalid("missing overlay parent"))?.canonicalize()?;
    Ok(parent.join(name))
}
pub(crate) async fn init(repo:&Path, root:&Path, commit:&str, options:MergeOptions, bookmark:Option<String>)->io::Result<()> {
    let root=new_path(root)?;
    let (view,operation)=pooled_revision::open_bound(repo,commit,100_000,options,bookmark.as_deref()).await?;
    let binding=pool::overlay_binding(repo,&root)?;
    private_dir(&root)?; // never reuse existing/half-initialized storage
    private_dir(&root.join("records"))?;
    fs::OpenOptions::new().write(true).create_new(true).open(root.join(LOCK))?.sync_all()?;
    let publication=bookmark.map(|bookmark|PublicationBase{bookmark,operation});
    let state=State{version:1,directory:root.clone(),binding,commit:commit.into(),publication};
    let mut temp=tempfile::NamedTempFile::new_in(&root)?;
    serde_json::to_writer(temp.as_file_mut(),&state).map_err(io::Error::other)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(root.join(MARKER)).map_err(|e|e.error)?;
    sync_dir(&root.join("records"))?;sync_dir(&root)?;
    sync_dir(root.parent().ok_or_else(||invalid("missing overlay parent"))?)?;
    drop(view);
    Ok(())
}

pub(crate) struct Overlay {root:PathBuf,view:Projection,state:State,_lock:fs::File}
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
        Ok(Self{root,view,state,_lock:lock})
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

    // Enumerate only local overlay records, not the base filesystem. Corrupt
    // records/unknown files fail closed; crash-left temporary data is retained.
    // Bounds deliberately make this an initial limited publication surface.
    fn staged_paths(&self)->io::Result<Vec<String>>{
        let mut stack=vec![(self.root.join("records"),String::new(),0usize)];
        let mut paths=Vec::new();let mut seen=0usize;
        while let Some((dir,prefix,depth))=stack.pop(){
            for entry in fs::read_dir(&dir)?{
                let entry=entry?;
                seen=seen.checked_add(1).ok_or_else(||invalid("staging entry count overflow"))?;
                if seen>100_000||depth>128{return Err(invalid("staging publication entry/depth budget exceeded"));}
                let ty=entry.file_type()?;
                let name=entry.file_name();
                let name=name.to_str().ok_or_else(||invalid("non-UTF-8 staging record name"))?;
                if name==RECORD {
                    if !ty.is_file()||prefix.is_empty(){return Err(invalid("invalid staged record"));}
                    Self::path_components(&prefix)?;
                    paths.push(prefix.clone());
                }else{
                    let raw=name.strip_prefix("p-").ok_or_else(||invalid("unrecognized staging data; recover manually"))?;
                    if !ty.is_dir()||raw.is_empty()||raw.len()%2!=0||raw.len()>240||
                        !raw.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){
                        return Err(invalid("invalid staged record directory"));
                    }
                    let mut bytes=Vec::with_capacity(raw.len()/2);
                    for i in (0..raw.len()).step_by(2){bytes.push(u8::from_str_radix(&raw[i..i+2],16).map_err(io::Error::other)?);}
                    let part=String::from_utf8(bytes).map_err(io::Error::other)?;
                    if part.contains('/') {return Err(invalid("escaped staging path component"));}
                    let path=if prefix.is_empty(){part}else{format!("{prefix}/{part}")};
                    Self::path_components(&path)?;
                    if path.len()>4096{return Err(invalid("staging publication path budget exceeded"));}
                    stack.push((entry.path(),path,depth+1));
                }
            }
        }
        paths.sort();
        Ok(paths)
    }

    pub(crate) async fn prepare(self)->io::Result<Prepared>{
        let publication=self.state.publication.clone()
            .ok_or_else(||invalid("overlay is not publish-bound; use overlay-init --bookmark"))?;
        let mut changes=Vec::new();
        for path in self.staged_paths()?{
            // Validate both paths and existing parent/type restrictions
            // against the exact immutable original base under shared admission.
            let base=self.base_value(&path).await?;
            let change=match self.entry(&path)?{
                Entry::File{executable,file}=>StagedChange::File{executable,file},
                Entry::Deleted if base.is_some()=>StagedChange::Delete,
                Entry::Deleted=>continue, // staged new file then removed
                Entry::Missing=>return Err(invalid("staging record disappeared")),
            };
            // One open file per put, subject to the process fd limit. If it
            // exhausts descriptors this fails before releasing read admission.
            changes.push((path,change));
        }
        if changes.is_empty(){return Err(invalid("no effective staged changes"));}
        let Self{root,view,state,_lock}=self;
        let State{binding,commit,..}=state;
        // No asynchronous read or detached payload reader escapes prepare().
        // Explicitly destroy the immutable front BEFORE opening a writer.
        drop(view);
        Ok(Prepared{root,binding,commit,publication,changes,_lock})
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
