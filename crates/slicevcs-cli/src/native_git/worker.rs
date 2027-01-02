//! Local asynchronous worker: isolated private projection and policy-fenced destination publication.
use super::*;
use std::{os::unix::{ffi::OsStrExt,fs::DirBuilderExt},os::fd::AsRawFd,time::{SystemTime,UNIX_EPOCH}};
const WORKER_DIR:&str="git-mirror-worker-v1";
const ACTIVE:&str="active";
const OWNER:&str="owner.json";
const MAX_STAGE_BYTES:u64=4*1024*1024*1024*1024;
#[derive(Debug)]
enum FailureClass{Transient,Permanent,Superseded}
struct Problem{class:FailureClass,reason:String}
impl Problem{
    fn transient(e:impl std::fmt::Display)->Self{Self{class:FailureClass::Transient,reason:e.to_string()}}
    fn permanent(e:impl std::fmt::Display)->Self{Self{class:FailureClass::Permanent,reason:e.to_string()}}
    fn superseded(e:impl std::fmt::Display)->Self{Self{class:FailureClass::Superseded,reason:e.to_string()}}
    fn classified(e:Box<dyn std::error::Error+Send+Sync>)->Self{
        // Invalid local structure/unsupported semantic projection is not an
        // endless retry. Transient IO and admission failures can retry.
        let mut current:Option<&(dyn std::error::Error+'static)>=Some(e.as_ref());
        let mut permanent=false;
        while let Some(cause)=current{
            if let Some(io)=cause.downcast_ref::<io::Error>(){
                if matches!(io.kind(),io::ErrorKind::InvalidData|io::ErrorKind::InvalidInput|io::ErrorKind::Unsupported){permanent=true;break;}
            }
            current=cause.source();
        }
        if permanent{Self::permanent(e)}else{Self::transient(e)}
    }
}
type Attempt<T>=std::result::Result<T,Problem>;
#[derive(Debug,Serialize)]
pub(crate) struct WorkerResult{
    state:String,generation:u64,native_head:Option<String>,git_head:Option<String>,failure:Option<WorkerFailure>,counts:Counts,
}
fn result(obs:&Observation,state:&str)->WorkerResult{
    WorkerResult{state:state.to_owned(),generation:obs.generation,
        native_head:obs.intent.as_ref().and_then(|i|i.native_head.clone()),
        git_head:obs.intent.as_ref().and_then(|i|i.git_head.clone()),
        failure:obs.intent.as_ref().and_then(|i|i.failure.clone()),counts:Counts::default()}
}
fn now_ms()->Result<u64>{
    Ok(u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?)
}
fn stage_owner(owner:&Path)->serde_json::Value{serde_json::json!({"schema":1,"owner":owner})}
fn owned(path:&Path,owner:&Path)->Result<()>{
    if !fs::symlink_metadata(path)?.is_dir()||read_json::<serde_json::Value>(&path.join(OWNER))?!=Some(stage_owner(owner)){
        return Err(invalid("unknown worker scratch; never adopt or remove").into());
    }
    Ok(())
}
fn private_dir(path:&Path)->io::Result<()> {let mut b=fs::DirBuilder::new();b.mode(0o700);b.create(path)}
struct Scratch{active:PathBuf,_guard:File}
impl Drop for Scratch{
    fn drop(&mut self){let _=fs::remove_dir_all(&self.active);let _=self._guard.unlock();}
}
impl Scratch{
    fn acquire(repo_path:&Path,owner:&Path)->Result<Self>{
        crate::pack_pin::require_local_fs(repo_path)?;
        let root=repo_path.join(WORKER_DIR);
        match private_dir(&root){
            Ok(())=>durable_json(&root.join(OWNER),&stage_owner(owner))?,
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{},
            Err(e)=>return Err(e.into()),
        }
        owned(&root,owner)?;
        let path=root.join("lease");
        match fs::symlink_metadata(&path){
            Ok(m) if !m.is_file()=>return Err(invalid("invalid worker scratch lock").into()),
            Ok(_)=>{},
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.into()),
        }
        let guard=OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)?;
        guard.try_lock().map_err(|_|io::Error::new(io::ErrorKind::WouldBlock,"local mirror worker already active"))?;
        owned(&root,owner)?;
        let active=root.join(ACTIVE);
        match fs::symlink_metadata(&active){
            Ok(m) if m.is_dir()=>{
                if fs::read_dir(&active)?.next().is_none(){fs::remove_dir(&active)?;}
                else{owned(&active,owner)?;fs::remove_dir_all(&active)?;}
            }
            Ok(_)=>return Err(invalid("unknown worker active scratch").into()),
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.into()),
        }
        private_dir(&active)?;
        let s=Self{active,_guard:guard};
        durable_json(&s.active.join(OWNER),&stage_owner(owner))?;
        Ok(s)
    }
}
fn available_bytes(path:&Path)->Result<u64>{
    let file=File::open(path)?;
    let mut stat=std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: valid directory fd, initialized statvfs out parameter on success.
    if unsafe{libc::fstatvfs(file.as_raw_fd(),stat.as_mut_ptr())}!=0{return Err(io::Error::last_os_error().into());}
    let stat=unsafe{stat.assume_init()};
    (stat.f_bavail as u64).checked_mul(stat.f_frsize as u64).ok_or_else(||invalid("filesystem free byte count overflow").into())
}
fn parent_check(destination:&Path)->Result<()>{
    let parent=destination.parent().ok_or_else(||invalid("no mirror destination parent"))?;
    if parent.canonicalize()?.as_path()!=parent{return Err(invalid("mirror destination parent changed").into());}
    crate::pack_pin::require_local_fs(parent)?;
    Ok(())
}
fn real_dir(path:&Path)->Result<()>{
    if !fs::symlink_metadata(path)?.is_dir(){return Err(invalid("non-directory/symlink Git object path").into());}Ok(())
}
pub(super) fn local_object_dirs(destination:&Path)->Result<()>{
    real_dir(&destination.join("objects"))?;
    for name in ["info","pack"]{real_dir(&destination.join("objects").join(name))?;}
    // The alternate must not walk symlinked shards or object files. Current
    // mirror path is trusted/cooperating; hostile directory replacement is
    // not a security boundary. No nested alternates or promisor transport.
    let mut entries=0usize;
    for entry in fs::read_dir(destination.join("objects"))?{
        let item=entry?;
        entries=entries.checked_add(1).filter(|n|*n<=MAX_OBJECTS+1024).ok_or_else(||invalid("Git alternate inventory exceeds bound"))?;let name=item.file_name();let Some(text)=name.to_str() else{return Err(invalid("non-UTF8 Git object entry").into());};
        if text=="info"||text=="pack"||hex_len(text,2){
            real_dir(&item.path())?;
            for child in fs::read_dir(item.path())?{
                let child=child?;
                entries=entries.checked_add(1).filter(|n|*n<=MAX_OBJECTS+1024).ok_or_else(||invalid("Git alternate inventory exceeds bound"))?;
                if !child.file_type()?.is_file(){return Err(invalid("non-regular Git alternate object entry").into());}
                if child.file_name().to_string_lossy().ends_with(".promisor"){return Err(invalid("promisor Git alternate unsupported").into());}
            }
        }else{return Err(invalid("unknown Git object layout").into());}
    }
    Ok(())
}
#[derive(Clone,Debug,PartialEq,Eq)]
struct Snapshot{raw:Option<Map>,actual:Option<String>,effective:Map}
fn snapshot(destination:&Path,owner:&Path,bookmark:&str,projection:&Projection)->Result<Snapshot>{
    parent_check(destination)?;
    match fs::symlink_metadata(destination){
        Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(Snapshot{raw:None,actual:None,effective:Map::empty(owner.to_owned(),bookmark.to_owned(),projection.clone())}),
        Err(e)=>return Err(e.into()),
        Ok(m) if !m.is_dir()=>return Err(invalid("mirror destination is no longer an actual directory").into()),
        Ok(_)=>{}
    }
    validate_destination(destination)?;local_object_dirs(destination)?;
    let raw:Map=read_json(&destination.join(MAP))?.ok_or_else(||invalid("existing destination is not an owned mirror"))?;
    raw.validate(owner,bookmark,projection)?;
    let actual=ref_target(destination,&format!("refs/heads/{bookmark}"))?;
    let mut effective=raw.clone();
    match &raw.pending{
        Some(pending) if actual.as_ref()==Some(pending)=>{effective.published=actual.clone();effective.pending=None;}
        Some(_) if actual==raw.published=>{effective.pending=None;}
        None if actual==raw.published=>{},
        _=>return Err(invalid("local mirror diverged; no ref overwritten").into()),
    }
    Ok(Snapshot{raw:Some(raw),actual,effective})
}
fn init_stage(path:&Path,existing:bool,destination:&Path)->Result<()>{
    let mut c=isolated_git();
    c.args(["-c","core.hooksPath=/dev/null","init","--bare","--object-format=sha1","--template="]).arg(path);
    checked(c)?;
    if existing{
        let alternate=destination.join("objects");
        let text=alternate.to_str().ok_or_else(||invalid("non-UTF8 mirror alternate location"))?;
        if text.len()>4096||text.contains(['\n','\r','\0']){return Err(invalid("unsafe Git alternate location").into());}
        // Only the private staging repository has this read-only access to the
        // already-owned destination. No alternates are installed in the mirror.
        let mut f=OpenOptions::new().write(true).create_new(true).open(path.join("objects/info/alternates"))?;
        f.write_all(text.as_bytes())?;f.write_all(b"\n")?;
    }
    Ok(())
}
fn init_destination_atomic(destination:&Path,owner:&Path,bookmark:&str,projection:&Projection)->Result<()>{
    let parent=destination.parent().ok_or_else(||invalid("missing destination parent"))?;
    let temp=tempfile::Builder::new().prefix(".slicevcs-mirror-empty-init-").tempdir_in(parent)?;
    let new=temp.path().join("repo");
    open_destination(&new,owner,bookmark,projection)?;
    // Git setup files and mapping were created in a private sibling. Make its
    // basic structure durable before a no-replace rename into the configured
    // destination. No payload is present in this initialization scratch.
    for entry in ["HEAD","config",MAP]{File::open(new.join(entry))?.sync_all()?;}
    for entry in ["objects/info","objects/pack","objects","refs/heads","refs/tags","refs"]{File::open(new.join(entry))?.sync_all()?;}
    File::open(&new)?.sync_all()?;
    let from=std::ffi::CString::new(new.as_os_str().as_bytes())?;
    let to=std::ffi::CString::new(destination.as_os_str().as_bytes())?;
    // SAFETY: valid NUL-terminated paths and Linux renameat2 NOREPLACE; never
    // overwrite even an empty unrelated directory. No force/portable fallback.
    if unsafe{libc::renameat2(libc::AT_FDCWD,from.as_ptr(),libc::AT_FDCWD,to.as_ptr(),libc::RENAME_NOREPLACE)}!=0{
        return Err(io::Error::last_os_error().into());
    }
    File::open(parent)?.sync_all()?;Ok(())
}
fn stage_objects(stage:&Path)->Result<Vec<(PathBuf,PathBuf,u64)>>{
    let mut objects=Vec::new();let mut bytes=0u64;
    for entry in fs::read_dir(stage.join("objects"))?{
        let entry=entry?;let name=entry.file_name();
        let Some(shard)=name.to_str() else{return Err(invalid("non-UTF8 private Git object directory").into());};
        if shard=="info"{continue;}
        if shard=="pack"{if fs::read_dir(entry.path())?.next().is_some(){return Err(invalid("unexpected staged pack").into());}continue;}
        if !hex_len(shard,2){return Err(invalid("unexpected private Git object layout").into());}
        real_dir(&entry.path())?;
        for file in fs::read_dir(entry.path())?{
            let file=file?;let name=file.file_name();let Some(rest)=name.to_str() else{return Err(invalid("invalid staged object name").into());};
            if !hex_len(rest,38)||!file.file_type()?.is_file(){return Err(invalid("invalid staged loose object").into());}
            if objects.len()>=MAX_OBJECTS{return Err(invalid("staged object count exceeded").into());}
            let n=file.metadata()?.len();
            bytes=bytes.checked_add(n).filter(|n|*n<=MAX_STAGE_BYTES).ok_or_else(||invalid("staged object bytes exceed limit"))?;
            objects.push((file.path(),PathBuf::from(shard).join(rest),n));
        }
    }
    objects.sort_by(|a,b|a.1.cmp(&b.1));Ok(objects)
}
fn identical(a:&Path,b:&Path,n:u64)->Result<bool>{
    if !fs::symlink_metadata(b)?.is_file() || fs::metadata(b)?.len()!=n{return Ok(false);}
    let mut a=File::open(a)?;let mut b=File::open(b)?;
    let mut x=[0u8;64*1024];let mut y=[0u8;64*1024];
    let mut left=n;
    while left>0{
        let count=left.min(x.len() as u64) as usize;
        a.read_exact(&mut x[..count])?;b.read_exact(&mut y[..count])?;
        if x[..count]!=y[..count]{return Ok(false);}left-=count as u64;
    }
    Ok(true)
}
fn install_objects(destination:&Path,objects:&[(PathBuf,PathBuf,u64)])->Result<()>{
    let object_dir=destination.join("objects");real_dir(&object_dir)?;
    for (src,relative,n) in objects{
        let dst=object_dir.join(relative);
        let dir=dst.parent().ok_or_else(||invalid("missing destination object shard"))?;
        match fs::create_dir(dir){
            Ok(())=>File::open(&object_dir)?.sync_all()?,
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>real_dir(dir)?,
            Err(e)=>return Err(e.into()),
        }
        match fs::hard_link(src,&dst){
            Ok(())=>{},
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{
                if !identical(src,&dst,*n)?{return Err(invalid("existing loose object bytes differ; never overwrite").into());}
            }
            Err(e) if e.raw_os_error()==Some(libc::EXDEV)=>{
                // Destination is an explicitly configured local filesystem;
                // installing Git objects across local devices needs a copy.
                // This is never a source-pack pin fallback. No overwrite.
                let mut temp=tempfile::NamedTempFile::new_in(dir)?;
                if io::copy(&mut File::open(src)?,&mut temp)?!=*n{return Err(invalid("short staged object copy").into());}
                temp.as_file().sync_all()?;
                if !identical(src,temp.path(),*n)?{return Err(invalid("cross-device object copy differs from private stage").into());}
                match temp.persist_noclobber(&dst){
                    Ok(_)=>{},
                    Err(e) if e.error.kind()==io::ErrorKind::AlreadyExists=>{
                        if !identical(src,&dst,*n)?{return Err(invalid("existing loose object bytes differ; never overwrite").into());}
                    }
                    Err(e)=>return Err(e.error.into()),
                }
            }
            Err(e)=>return Err(e.into()),
        }
        File::open(&dst)?.sync_all()?;File::open(dir)?.sync_all()?;
    }
    Ok(())
}
async fn attempt(repo_path:&Path,intent:&Intent,merge_options:jj_core::files::MergeOptions,max_bytes:u64)->Attempt<WorkerResult>{
    let owner=repo_path.canonicalize().map_err(Problem::transient)?;
    // No policy/native lease across staging. A stale intent cannot publish.
    let p=load_policy(repo_path).map_err(Problem::classified)?;
    if !intent.authorized(&owner,&p){return Err(Problem::superseded("policy changed before staging"));}
    let head=intent.native_head.as_ref().ok_or_else(||Problem::permanent("missing selected head"))?;
    let (operation,current)=published_target(repo_path,&intent.bookmark).await.map_err(Problem::transient)?;
    if current.as_ref()!=Some(head){return Err(Problem::superseded("selected tip changed before staging"));}
    let original=snapshot(&intent.destination,&owner,&intent.bookmark,&intent.projection).map_err(Problem::classified)?;
    let scratch=Scratch::acquire(repo_path,&owner).map_err(|e|{
        if e.downcast_ref::<io::Error>().is_some_and(|io|io.kind()==io::ErrorKind::WouldBlock){Problem::superseded(e)}else{Problem::classified(e)}
    })?;
    let stage=scratch.active.join("stage.git");
    init_stage(&stage,original.raw.is_some(),&intent.destination).map_err(Problem::classified)?;
    let free=available_bytes(repo_path).map_err(Problem::transient)?;
    // Raw bytes include every newly streamed object (metadata, imported blob
    // and native blob). Reserve half the free space plus impose explicit cap;
    // this is not an OS block reservation against unrelated writers.
    let limit=max_bytes.min(free/2);
    if limit==0{return Err(Problem::transient("insufficient staging space"));}
    let backend=SliceBackend::load_mirror_pinned(&repo_path.join("store")).map_err(|e|{
        if e.0.downcast_ref::<io::Error>().is_some_and(|io|io.kind()==io::ErrorKind::Unsupported){Problem::permanent(e)}
        else{Problem::transient(e)}
    })?;
    let store=Store::new(Box::new(backend),jj_core::signing::Signer::new(None,Vec::new()),merge_options);
    if published_target(repo_path,&intent.bookmark).await.map_err(Problem::transient)?!=(operation.clone(),Some(head.clone())){
        return Err(Problem::superseded("selected published operation changed during pin"));
    }
    let id=CommitId::try_from_hex(head).ok_or_else(||Problem::permanent("invalid selected commit"))?;
    let mut map=original.effective.clone();
    let imported=OriginalHistory::open(repo_path).map_err(Problem::classified)?;
    map.validate_forces(&p.forced).map_err(Problem::classified)?;
    let mut converter=Converter{store:&store,path:&stage,map:&mut map,
        original:imported,imported_trees:BTreeSet::new(),counts:Counts::default(),remaining:Some(limit),
        scan_remaining:Some(limit),forced:&p.forced};
    let oid=converter.convert(&id).await.map_err(Problem::classified)?;
    let counts=std::mem::take(&mut converter.counts);drop(converter);drop(store);
    // Stage-only checks; destination is an alternate read source, never the
    // staging output. An immutable map cache still prunes old native payloads.
    map.validate(&owner,&intent.bookmark,&intent.projection).map_err(Problem::classified)?;
    output(&stage,&["fsck","--connectivity-only","--no-dangling",oid.as_str()]).map_err(Problem::classified)?;
    if let Some(old)=&map.published{
        if old!=oid.as_str()&&!git(&stage).args(["merge-base","--is-ancestor",old,oid.as_str()]).status().map_err(Problem::transient)?.success(){
            return Err(Problem::permanent("Git ref would need a rewrite; no update allowed"));
        }
    }
    let objects=stage_objects(&stage).map_err(Problem::classified)?;
    // Publication starts here. Policy fence serializes actual local effects
    // against enable/disable/configure and manual sync. No native pool lease,
    // no source payload stream under this guard.
    let _guard=lock(repo_path).map_err(Problem::transient)?;
    let p=load_policy(repo_path).map_err(Problem::classified)?;
    if !intent.authorized(&owner,&p)||outbox_at(repo_path).map_err(Problem::classified)?.as_ref()!=Some(intent){
        return Err(Problem::superseded("policy or intent changed before destination effects"));
    }
    if published_target(repo_path,&intent.bookmark).await.map_err(Problem::transient)?!=(operation.clone(),Some(head.clone())){
        return Err(Problem::superseded("selected operation changed before destination effects"));
    }
    let live=snapshot(&intent.destination,&owner,&intent.bookmark,&intent.projection).map_err(Problem::classified)?;
    if live!=original{return Err(Problem::transient("destination receipt/ref changed during staging; retry"));}
    if live.raw.is_none(){init_destination_atomic(&intent.destination,&owner,&intent.bookmark,&intent.projection).map_err(Problem::transient)?;}
    install_objects(&intent.destination,&objects).map_err(Problem::classified)?;
    output(&intent.destination,&["fsck","--connectivity-only","--no-dangling",oid.as_str()]).map_err(Problem::transient)?;
    // A new native operation during object installation leaves harmless
    // content-addressed, unreferenced local objects, never a stale ref update.
    if published_target(repo_path,&intent.bookmark).await.map_err(Problem::transient)?!=(operation.clone(),Some(head.clone())){
        return Err(Problem::superseded("selected operation changed during local installation"));
    }
    let refname=format!("refs/heads/{}",intent.bookmark);
    if ref_target(&intent.destination,&refname).map_err(Problem::classified)?!=original.actual{
        return Err(Problem::permanent("local Git ref diverged; no update allowed"));
    }
    let changed=map.published.as_deref()!=Some(oid.as_str());
    if changed{
        map.pending=Some(oid.as_str().to_owned());
        map.validate(&owner,&intent.bookmark,&intent.projection).map_err(Problem::classified)?;
        durable_json(&intent.destination.join(MAP),&map).map_err(Problem::transient)?;
        let old=map.published.as_deref().unwrap_or("0000000000000000000000000000000000000000");
        // A command failure is uncertain: preserve pending receipt, reconcile
        // exact actual ref on next observation/attempt, never force a rewrite.
        output(&intent.destination,&["update-ref","--no-deref",&refname,oid.as_str(),old]).map_err(Problem::transient)?;
        map.published=Some(oid.as_str().to_owned());map.pending=None;
    }
    map.validate(&owner,&intent.bookmark,&intent.projection).map_err(Problem::classified)?;
    durable_json(&intent.destination.join(MAP),&map).map_err(Problem::transient)?;
    record_synced(repo_path,&p,operation,head.clone(),oid.as_str()).map_err(Problem::transient)?;
    Ok(WorkerResult{state:if changed{"synced"}else{"unchanged"}.to_owned(),generation:p.generation,
        native_head:Some(head.clone()),git_head:Some(oid.as_str().to_owned()),counts,failure:None})
}
fn record_failure(repo_path:&Path,obs:&Observation,intent:&Intent,problem:Problem)->Result<WorkerResult>{
    if matches!(problem.class,FailureClass::Superseded){return Ok(result(obs,"superseded"));}
    let _guard=lock(repo_path)?;
    let p=load_policy(repo_path)?;
    let owner=repo_path.canonicalize()?;
    if !intent.authorized(&owner,&p)||outbox_at(repo_path)?.as_ref()!=Some(intent){return Ok(result(obs,"superseded"));}
    let permanent=matches!(problem.class,FailureClass::Permanent);
    let attempts=intent.failure.as_ref().map_or(1,|f|f.attempts.saturating_add(1));
    let delay_ms=1000u64.saturating_mul(1u64<<attempts.saturating_sub(1).min(6)).min(60_000);
    let failure=WorkerFailure{kind:if permanent{"permanent"}else{"transient"}.to_owned(),
        message:problem.reason.chars().take(2048).collect(),attempts,
        retry_at_ms:if permanent{None}else{Some(now_ms()?.saturating_add(delay_ms))}};
    let mut failed=intent.clone();failed.state=if permanent{"permanent"}else{"retry"}.to_owned();failed.failure=Some(failure.clone());
    failed.validate()?;durable_json(&repo_path.join(OUTBOX),&failed)?;
    Ok(WorkerResult{state:failed.state,generation:p.generation,native_head:intent.native_head.clone(),git_head:None,counts:Counts::default(),failure:Some(failure)})
}
pub(crate) async fn run_once(repo_path:&Path,merge_options:jj_core::files::MergeOptions,max_bytes:u64,force_retry:bool)->Result<WorkerResult>{
    if !(1..=MAX_STAGE_BYTES).contains(&max_bytes){return Err(invalid("worker max-stage-bytes outside 1..4TiB").into());}
    let obs=observe(repo_path).await?;
    let Some(intent)=obs.intent.as_ref()else{return Ok(result(&obs,&obs.state));};
    let now=now_ms()?;
    match intent.state.as_str(){
        "blocked"|"synced"=>return Ok(result(&obs,&obs.state)),
        "permanent" if !force_retry=>return Ok(result(&obs,"permanent")),
        "retry" if !force_retry&&intent.failure.as_ref().and_then(|f|f.retry_at_ms).is_some_and(|at|at>now)=>return Ok(result(&obs,"retry_wait")),
        _=>{}
    }
    match attempt(repo_path,intent,merge_options,max_bytes).await{
        Ok(result)=>Ok(result),
        Err(problem)=>record_failure(repo_path,&obs,intent,problem),
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn refuses_unknown_worker_scratch(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join(OWNER);
        let owner=Path::new("/disposable");
        durable_json(&path,&stage_owner(owner)).unwrap();assert!(owned(temp.path(),owner).is_ok());
        let mut unknown=stage_owner(owner);unknown["schema"]=serde_json::json!(2);
        durable_json(&path,&unknown).unwrap();let before=fs::read(&path).unwrap();
        let error=owned(temp.path(),owner).unwrap_err().to_string();
        assert!(error.contains("unknown worker scratch"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),before);
    }
    #[test]
    fn only_wrong_data_is_a_permanent_failure(){
        #[derive(Debug)]
        struct Outer(io::Error);
        impl std::fmt::Display for Outer{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("outer")}}
        impl std::error::Error for Outer{fn source(&self)->Option<&(dyn std::error::Error+'static)>{Some(&self.0)}}
        let problem=Problem::classified(Box::new(Outer(invalid("wrong data"))));
        assert!(matches!(problem.class,FailureClass::Permanent));assert_eq!(problem.reason,"outer");
        for kind in [io::ErrorKind::TimedOut,io::ErrorKind::StorageFull]{
            assert!(matches!(Problem::classified(Box::new(io::Error::from(kind))).class,FailureClass::Transient));
            assert!(matches!(Problem::classified(Box::new(Outer(kind.into()))).class,FailureClass::Transient));
        }
    }
    #[test]
    fn existing_objects_and_destinations_are_never_overwritten(){
        let temp=tempfile::tempdir().unwrap();let root=temp.path().canonicalize().unwrap();
        let destination=root.join("mirror.git");fs::create_dir_all(destination.join("objects/aa")).unwrap();
        let source=root.join("staged");fs::write(&source,b"right").unwrap();
        let object=|name:&str|vec![(source.clone(),PathBuf::from(name),5)];
        let present=destination.join("objects/aa/present");fs::write(&present,b"wrong").unwrap();
        let error=install_objects(&destination,&object("aa/present")).unwrap_err().to_string();
        assert!(error.contains("existing loose object bytes differ; never overwrite"),"{error}");
        assert_eq!(fs::read(&present).unwrap(),b"wrong");
        fs::write(&present,b"right").unwrap();
        install_objects(&destination,&object("aa/present")).unwrap();
        install_objects(&destination,&object("bb/new")).unwrap();
        assert_eq!(fs::read(destination.join("objects/bb/new")).unwrap(),b"right");
        // A file where an object folder must be.
        fs::write(destination.join("objects/cc"),b"file").unwrap();
        assert!(install_objects(&destination,&object("cc/new")).is_err());
        assert_eq!(fs::read(destination.join("objects/cc")).unwrap(),b"file");

        // Another program made the destination folder first.
        let taken=root.join("taken.git");fs::create_dir(&taken).unwrap();
        let count=||fs::read_dir(&root).unwrap().count();let before=count();
        assert!(init_destination_atomic(&taken,&root,"main",&Projection::Full).is_err());
        assert_eq!(fs::read_dir(&taken).unwrap().count(),0);assert_eq!(count(),before);
        let free=root.join("free.git");
        init_destination_atomic(&free,&root,"main",&Projection::Full).unwrap();
        validate_destination(&free).unwrap();assert_eq!(count(),before+1);
    }
}
