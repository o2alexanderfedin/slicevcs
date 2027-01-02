//! Local-only default-enabled mirror and qualification primitives. This never chooses
//! a destination, contacts a remote, snapshots a workspace, or rewrites refs.
pub(crate) mod projection_policy;
mod gitignore;
use projection_policy::{Projection,hash_hex};
use crate::{backend::SliceBackend, git_import::OriginalHistory, git_source::{Oid, isolated_git}};
use futures::{AsyncRead, AsyncReadExt, io::Cursor};
use jj_core::{
    backend::{CommitId, CopyId, Signature, TreeId, TreeValue},
    content_hash::{ContentHash, DigestUpdate, blake2b_hash},
    object_id::ObjectId,
    ref_name::RefName,
    repo_path::RepoPath,
    store::Store,
};
use jj_lib::repo::{ReadonlyRepo, Repo as _, RepoLoader};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet}, fs::{self, File, OpenOptions},
    io::{self, Read, Write}, path::{Path, PathBuf},
    process::{Command, Stdio}, sync::Arc,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const POLICY: &str = "git-mirror-policy-v1.json";
const MAP: &str = "SLICEVCS_MIRROR_MAP_V1.json";
const MAX_MAP: u64 = 256 * 1024 * 1024;
const MAX_OBJECTS: usize = 1_000_000;
const MAX_TREE_BYTES: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 256;

struct RawBytes<'a>(&'a [u8]);
impl ContentHash for RawBytes<'_>{fn hash(&self,state:&mut impl DigestUpdate){state.update(self.0);}}
fn check_hash(id:&impl ObjectId,value:&impl ContentHash)->Result<()>{
    if id.as_bytes()!=&blake2b_hash(value)[..]{return Err(invalid("native object content identity mismatch").into());}
    Ok(())
}
fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct RootBinding{
    path:PathBuf,device:Option<u64>,inode:Option<u64>,
}
fn root_binding(repo_path:&Path)->Result<RootBinding>{
    let path=repo_path.canonicalize()?;
    let m=fs::symlink_metadata(&path)?;
    if !m.is_dir(){return Err(invalid("invalid native mirror root directory").into());}
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(RootBinding{path,device:Some(m.dev()),inode:Some(m.ino())})
    }
    #[cfg(not(unix))]
    {Ok(RootBinding{path,device:None,inode:None})}
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Policy {
    schema: u32,
    #[serde(default)]
    generation: u64,
    enabled: bool,
    destination: Option<PathBuf>,
    bookmark: Option<String>,
    #[serde(default)]
    binding: Option<RootBinding>,
    #[serde(default)]
    projection:Projection,
    #[serde(default)]
    projection_id:Option<String>,
    #[serde(default)]
    forced:ForceAdds,
}
impl Default for Policy {
    fn default() -> Self {
        Self { schema: 1, generation: 0, enabled: true, destination: None, bookmark: None, binding:None,projection:Projection::Full,projection_id:None,forced:ForceAdds::new() }
    }
}
impl Policy {
    fn validate(&self) -> Result<()> {
        if self.schema != 1 || self.destination.is_some() != self.bookmark.is_some() {
            return Err(invalid("invalid mirror policy").into());
        }
        if let Some(path) = &self.destination {
            if !path.is_absolute() { return Err(invalid("mirror destination is not absolute").into()); }
        }
        if let Some(bookmark) = &self.bookmark { crate::ref_publication::check_name(bookmark)?; }
        self.projection.validate()?;
        validate_forced(&self.forced)?;
        if self.projection_id.as_ref().is_some_and(|id|!hex_len(id,128)){return Err(invalid("invalid recorded projection ID").into());}
        if let Some(binding)=&self.binding{
            if self.destination.is_none()||!binding.path.is_absolute()||binding.device.is_some()!=binding.inode.is_some(){
                return Err(invalid("invalid mirror root authorization binding").into());
            }
        }
        Ok(())
    }
    fn advance(&mut self)->Result<()> {
        self.generation=self.generation.checked_add(1).ok_or_else(||invalid("mirror policy generation exhausted"))?;
        Ok(())
    }
    fn active(&self)->bool{self.enabled&&self.destination.is_some()&&self.binding.is_some()&&self.projection.matches_recorded_id(self.projection_id.as_deref())}
    fn state(&self) -> &'static str {
        if !self.enabled { "disabled" } else if self.destination.is_none() { "unconfigured" } else if self.binding.is_none()||!self.projection.matches_recorded_id(self.projection_id.as_deref()){ "needs_reconfigure" }else { "configured" }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Status {
    enabled: bool,
    configured: bool,
    generation: u64,
    state: &'static str,
    destination: Option<PathBuf>,
    bookmark: Option<String>,
    automatic: bool,
    remote_push_supported: bool,
    local_worker_supported: bool,
    scoped_remote_worker_supported:bool,
    projection:Projection,
    projection_id:String,
    recorded_projection_id:Option<String>,
    force_additions:ForceAdds,
}
impl From<Policy> for Status {
    fn from(p: Policy) -> Self {
        Self { enabled: p.enabled, configured: p.destination.is_some(), generation:p.generation, state: p.state(),
            destination:p.destination, bookmark:p.bookmark, automatic:false, remote_push_supported:false,local_worker_supported:cfg!(target_os="linux"),scoped_remote_worker_supported:cfg!(target_os="linux"),
            projection_id:p.projection.fingerprint(),recorded_projection_id:p.projection_id,force_additions:p.forced,projection:p.projection }
    }
}
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(m) if !m.is_file() || m.file_type().is_symlink() || m.len() > MAX_MAP =>
            return Err(invalid("invalid mirror metadata file").into()),
        Ok(_) => {}
    }
    Ok(Some(serde_json::from_reader(File::open(path)?)?))
}
fn durable_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let dir=path.parent().ok_or_else(||invalid("missing metadata parent"))?;
    let mut temp=tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut temp,value)?;
    temp.write_all(b"\n")?;
    if temp.as_file().metadata()?.len()>MAX_MAP{return Err(invalid("mirror metadata limit exceeded").into());}
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e|e.error)?;
    File::open(dir)?.sync_all()?;
    Ok(())
}
fn lock(repo_path:&Path)->Result<File>{lock_with_timeout(repo_path,std::time::Duration::ZERO)}
fn control_lock(repo_path:&Path)->Result<File>{lock_with_timeout(repo_path,std::time::Duration::from_secs(2))}
fn lock_with_timeout(repo_path:&Path,timeout:std::time::Duration)->Result<File>{
    let path=repo_path.join("git-mirror-policy-v1.lock");
    if let Ok(m)=fs::symlink_metadata(&path) {
        if !m.is_file() || m.file_type().is_symlink(){return Err(invalid("invalid mirror policy lock").into());}
    }
    let f=OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)?;
    let start=std::time::Instant::now();
    loop{
        if f.try_lock().is_ok(){return Ok(f);}
        if start.elapsed()>=timeout{return Err(io::Error::other("mirror policy or sync already in use").into());}
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
fn load_policy(repo_path:&Path)->Result<Policy>{
    let mut p=read_json::<Policy>(&repo_path.join(POLICY))?.unwrap_or_default();
    p.validate()?;
    // Never adopt authorization copied from a different repository, restored
    // into a replacement inode, or from an older unbound schema. Keep path
    // visible for review but clear eligibility in memory only. Explicit
    // configure is the sole way to bind to the current native root.
    if let Some(binding)=&p.binding{
        if binding!=&root_binding(repo_path)?{p.binding=None;}
    }
    Ok(p)
}
pub(crate) fn validate_policy_root(repo_path:&Path)->Result<()>{
    let store=repo_path.join("store");
    crate::store_format::validate_mode(&store)?;
    type_marker(&store,SliceBackend::NAME)
}
pub(crate) fn status(repo_path:&Path)->Result<Status>{Ok(load_policy(repo_path)?.into())}
pub(crate) fn set_enabled(repo_path:&Path,enabled:bool)->Result<Status>{
    let _guard=control_lock(repo_path)?;
    let mut p=load_policy(repo_path)?;
    if p.enabled!=enabled {p.advance()?;p.enabled=enabled;durable_json(&repo_path.join(POLICY),&p)?;}
    Ok(p.into())
}
pub(crate) fn configure(repo_path:&Path,workspace_root:&Path,path:&Path,bookmark:String,projection:Projection)->Result<Status>{
    crate::ref_publication::check_name(&bookmark)?;projection.validate()?;
    if projection.retired(){return Err(invalid("retired source policy; configure a fresh gitignore or full destination").into());}
    let _guard=control_lock(repo_path)?;
    let binding=root_binding(repo_path)?;
    let owner=binding.path.clone();
    let root=workspace_root.canonicalize()?;
    let parent=path.parent().ok_or_else(||invalid("mirror must have existing parent directory"))?.canonicalize()?;
    let name=path.file_name().ok_or_else(||invalid("missing mirror directory name"))?;
    let destination=parent.join(name);
    if destination.starts_with(&root) || destination.starts_with(&owner) ||
        owner.parent().and_then(Path::parent).is_some_and(|source|destination.starts_with(source)){
        return Err(invalid("mirror must be outside native workspace and control directory").into());
    }
    let mut p=load_policy(repo_path)?;
    // Force-add authority belongs to this exact native root, not copied configuration.
    if p.binding.as_ref()!=Some(&binding){p.forced.clear();}
    match fs::symlink_metadata(&destination){
        Ok(m) if m.is_dir() && !m.file_type().is_symlink()=>{
            // Never adopt, modify or overwrite an unrelated existing repository.
            let map:Map=read_json(&destination.join(MAP))?.ok_or_else(||invalid("existing directory is not a SliceVCS mirror"))?;
            map.validate(&owner,&bookmark,&projection)?;
            map.validate_forces(&p.forced)?;
        }
        Ok(_)=>return Err(invalid("mirror destination must not be a file or symlink").into()),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(e.into()),
    }
    validate_ref_name(&bookmark)?;
    let projection_id=projection.fingerprint();
    if p.destination.as_ref()==Some(&destination)&&(p.projection!=projection||!projection.matches_recorded_id(p.projection_id.as_deref())){
        return Err(invalid("projection change requires a different new mirror destination; never reuse existing full/filter objects").into());
    }
    if p.destination.as_ref()!=Some(&destination) || p.bookmark.as_ref()!=Some(&bookmark) || p.binding.as_ref()!=Some(&binding)||p.projection!=projection||p.projection_id.as_deref()!=Some(projection_id.as_str()) {
        p.advance()?;
        p.destination=Some(destination);
        p.bookmark=Some(bookmark);
        p.binding=Some(binding);p.projection=projection;p.projection_id=Some(projection_id);
        durable_json(&repo_path.join(POLICY),&p)?;
    }
    Ok(p.into())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Map {
    schema: u32,
    owner: PathBuf,
    bookmark: String,
    commits: BTreeMap<String,String>,
    trees: BTreeMap<String,String>,
    files: BTreeMap<String,String>,
    symlinks: BTreeMap<String,String>,
    published: Option<String>,
    pending: Option<String>,
    #[serde(default)]
    projection:Projection,
    #[serde(default)]
    projection_id:Option<String>,
    #[serde(default)]
    empty_trees:BTreeSet<String>,
    #[serde(default)]
    skipped_files:BTreeMap<String,String>, // legacy decode-only
    #[serde(default)]
    forced_used:ForceAdds,
}
impl Map {
    fn empty(owner:PathBuf,bookmark:String,projection:Projection)->Self{
        Self{schema:1,owner,bookmark,commits:BTreeMap::new(),trees:BTreeMap::new(),files:BTreeMap::new(),
            symlinks:BTreeMap::new(),published:None,pending:None,projection_id:Some(projection.fingerprint()),projection,empty_trees:BTreeSet::new(),skipped_files:BTreeMap::new(),forced_used:ForceAdds::new()}
    }
    fn validate(&self,owner:&Path,bookmark:&str,projection:&Projection)->Result<()> {
        if self.schema!=1 || self.owner.as_path()!=owner || self.bookmark!=bookmark||&self.projection!=projection||!projection.matches_recorded_id(self.projection_id.as_deref()) {
            return Err(invalid("mirror belongs to another native root/bookmark, projection or format").into());
        }
        self.projection.validate()?;
        if self.total()>MAX_OBJECTS{return Err(invalid("mirror object map limit exceeded").into());}
        for (map,len) in [(&self.commits,128),(&self.files,66),(&self.symlinks,128)] {
            for (native,oid) in map{
                if native.len()!=len || !native.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){
                    return Err(invalid("invalid native object mapping").into());
                }
                Oid::parse(oid)?;
            }
        }
        for (key,oid) in &self.trees{
            let valid=if self.projection.is_gitignore(){
                key.split_once(':').is_some_and(|(native,path)|hex_len(native,128)&&hex_len(path,128))
            }else{hex_len(key,128)};
            if !valid{return Err(invalid("invalid projected tree context mapping").into());}
            Oid::parse(oid)?;
        }
        if !self.skipped_files.is_empty()||(!self.projection.is_gitignore()&&(!self.empty_trees.is_empty()||!self.forced_used.is_empty())){
            return Err(invalid("retired source-only cache or incompatible mirror metadata").into());
        }
        validate_forced(&self.forced_used)?;
        if self.forced_used.keys().any(|id|!self.commits.contains_key(id)){return Err(invalid("force-add receipt has no mapped commit").into());}
        for key in &self.empty_trees{
            if self.trees.get(key).map(String::as_str)!=Some("4b825dc642cb6eb9a060e54bf8d69288fbee4904"){return Err(invalid("missing/invalid empty projected tree mapping").into());}
        }
        for oid in self.published.iter().chain(self.pending.iter()){
            Oid::parse(oid)?;
            if !self.commits.values().any(|value|value==oid){return Err(invalid("unmapped mirror ref").into());}
        }
        Ok(())
    }
    fn validate_forces(&self,forced:&ForceAdds)->Result<()>{
        if self.projection.is_gitignore(){
            for id in self.commits.keys(){
                if self.forced_used.get(id)!=forced.get(id){
                    return Err(invalid("force-add intent differs from mapped history; configure a fresh destination").into());
                }
            }
        }
        Ok(())
    }
    fn total(&self)->usize{self.commits.len()+self.trees.len()+self.files.len()+self.symlinks.len()+self.skipped_files.len()+self.forced_used.values().map(BTreeSet::len).sum::<usize>()}
}
fn git(path:&Path)->Command{
    let mut c=isolated_git();
    // This tranche never executes a hook, transport or replacement object.
    c.args(["-c","core.hooksPath=/dev/null","-c","protocol.allow=never","-c","core.fsmonitor=false",
        "-c","core.fsync=all","-c","core.fsyncMethod=fsync","--no-replace-objects","--git-dir"]).arg(path);
    c
}
fn checked(mut c:Command)->Result<String>{
    let result=c.output()?;
    if !result.status.success(){return Err(invalid(format!("local Git command failed: {}",String::from_utf8_lossy(&result.stderr))).into());}
    Ok(String::from_utf8(result.stdout)?)
}
fn output(path:&Path,args:&[&str])->Result<String>{let mut c=git(path);c.args(args);checked(c)}
fn validate_ref_name(name:&str)->Result<()> {
    let mut c=isolated_git();
    c.args(["check-ref-format",&format!("refs/heads/{name}")]);
    checked(c)?;
    Ok(())
}
fn validate_destination(path:&Path)->Result<()>{
    if path.canonicalize()?.as_path()!=path || fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(invalid("mirror destination moved or became a symlink").into());
    }
    for (member,is_dir) in [("objects",true),("refs",true),("config",false),("HEAD",false)] {
        let meta=fs::symlink_metadata(path.join(member))?;
        if meta.file_type().is_symlink() || (if is_dir{!meta.is_dir()}else{!meta.is_file()}){
            return Err(invalid("invalid owned bare Git repository structure").into());
        }
    }
    for member in ["objects/info/alternates","objects/info/http-alternates","info/grafts","shallow"]{
        match fs::symlink_metadata(path.join(member)){
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.into()),
            Ok(_)=>return Err(invalid("mirror cannot use alternate, graft, or shallow object storage").into()),
        }
    }
    if output(path,&["rev-parse","--is-bare-repository"])?.trim()!="true" ||
        output(path,&["rev-parse","--show-object-format"])?.trim()!="sha1" {
        return Err(invalid("mirror must be a bare SHA-1 Git repository").into());
    }
    Ok(())
}
fn open_destination(path:&Path,owner:&Path,bookmark:&str,projection:&Projection)->Result<Map>{
    if fs::symlink_metadata(path).is_ok(){
        validate_destination(path)?;
        let m:Map=read_json(&path.join(MAP))?.ok_or_else(||invalid("existing mirror has no owned mapping; never adopt"))?;
        m.validate(owner,bookmark,projection)?;
        return Ok(m);
    }
    fs::create_dir(path)?;
    // Directory reservation is deliberate. A crash during first initialization
    // leaves an unowned incomplete directory; never adopt or overwrite it.
    let mut c=isolated_git();
    c.args(["-c","core.hooksPath=/dev/null","init","--bare","--object-format=sha1","--template="]).arg(path);
    checked(c)?;
    output(path,&["config","core.fsync","all"])?;
    output(path,&["config","core.fsyncMethod","fsync"])?;
    output(path,&["symbolic-ref","HEAD",&format!("refs/heads/{bookmark}")])?;
    validate_destination(path)?;
    let map=Map::empty(owner.to_owned(),bookmark.to_owned(),projection.clone());
    durable_json(&path.join(MAP),&map)?;
    Ok(map)
}
fn ref_target(path:&Path,name:&str)->Result<Option<String>>{
    let text=output(path,&["for-each-ref","--format=%(refname)%09%(objectname)%09%(symref)",name])?;
    for line in text.lines(){
        let mut parts=line.split('\t');
        let actual=parts.next().ok_or_else(||invalid("bad Git ref record"))?;
        let oid=parts.next().ok_or_else(||invalid("bad Git ref target"))?;
        let symbolic=parts.next().ok_or_else(||invalid("bad Git symbolic ref"))?;
        if parts.next().is_some(){return Err(invalid("bad Git ref fields").into());}
        if actual==name{
            if !symbolic.is_empty(){return Err(invalid("mirror target is symbolic; refusing update").into());}
            return Ok(Some(Oid::parse(oid)?.as_str().to_owned()));
        }
    }
    Ok(None)
}
fn recover_pending(path:&Path,map:&mut Map)->Result<()> {
    let actual=ref_target(path,&format!("refs/heads/{}",map.bookmark))?;
    match &map.pending {
        Some(pending) if actual.as_ref()==Some(pending)=>{
            map.published=actual;
            map.pending=None;
            durable_json(&path.join(MAP),map)?;
        }
        Some(_) if actual==map.published=>{
            // A lost process before CAS never published; retain the objects
            // and discard the unexecuted intent. The current source is read anew.
            map.pending=None;
            durable_json(&path.join(MAP),map)?;
        }
        None if actual==map.published=>{}
        _=>return Err(invalid("local mirror diverged; no ref overwritten").into()),
    }
    Ok(())
}

struct Child(std::process::Child);
impl Drop for Child{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
pub(crate) fn consume_stage_bytes(remaining:&mut Option<u64>,n:u64)->io::Result<()> {
    if let Some(left)=remaining{*left=left.checked_sub(n).ok_or_else(||io::Error::new(io::ErrorKind::InvalidInput,"private Git staging raw-byte budget exhausted"))?;}
    Ok(())
}
async fn hash(path:&Path,kind:&str,reader:&mut(dyn AsyncRead+Unpin),remaining:&mut Option<u64>)->Result<Oid>{
    let mut child=Child(git(path).args(["hash-object","-w","--stdin","-t",kind])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?);
    let mut input=child.0.stdin.take().ok_or_else(||invalid("missing Git stdin"))?;
    let mut buffer=[0u8;64*1024];
    loop{
        let n=reader.read(&mut buffer).await?;
        if n==0{break;}
        consume_stage_bytes(remaining,n as u64)?;
        input.write_all(&buffer[..n])?;
    }
    drop(input);
    let mut stdout=child.0.stdout.take().ok_or_else(||invalid("missing Git stdout"))?;
    let mut id=String::new();
    stdout.by_ref().take(42).read_to_string(&mut id)?;
    let mut extra=[0u8];
    if stdout.read(&mut extra)?!=0 || !child.0.wait()?.success(){
        return Err(invalid("Git hash-object failed").into());
    }
    Ok(Oid::parse(id.strip_suffix('\n').ok_or_else(||invalid("invalid Git output"))?)?)
}
async fn hash_bytes(path:&Path,kind:&str,raw:Vec<u8>,remaining:&mut Option<u64>)->Result<Oid>{
    hash(path,kind,&mut Cursor::new(raw),remaining).await
}
fn name_ok(name:&str)->Result<()> {
    if name.is_empty() || matches!(name,"."|"..") || name.eq_ignore_ascii_case(".git") ||
        name.eq_ignore_ascii_case(".jj") || name.contains(['\0','/','\\']) {
        return Err(invalid("unrepresentable or unsafe Git tree entry name").into());
    }
    Ok(())
}
type ForceAdds=BTreeMap<String,BTreeSet<String>>;
fn checked_repo_path(path:&str)->Result<()>{
    if path.is_empty() {return Err(invalid("force-add requires an exact repository-relative file path").into());}
    for part in path.split('/') {name_ok(part)?;}
    Ok(())
}
fn validate_forced(forced:&ForceAdds)->Result<()>{
    let mut count=0usize;
    for (id,paths) in forced{
        if !hex_len(id,128)||paths.is_empty(){return Err(invalid("invalid force-add commit receipt").into());}
        for path in paths{
            checked_repo_path(path)?;
            count=count.checked_add(1).filter(|n|*n<=MAX_OBJECTS).ok_or_else(||invalid("force-add receipt limit exceeded"))?;
        }
    }
    Ok(())
}
/// Explicit Git-style force-add for a committed native revision, not a path
/// glob or a content exception. The root policy generation fences staging;
/// an already materialized revision must never change its Git object ID.
pub(crate) async fn force_add(loader:&RepoLoader,repo_path:&Path,commit:&str,paths:Vec<String>)->Result<Status>{
    if paths.is_empty(){return Err(invalid("mirror add -f requires at least one exact path").into());}
    if !hex_len(commit,128){return Err(invalid("force-add requires the full native commit ID").into());}
    let id=CommitId::try_from_hex(commit).ok_or_else(||invalid("invalid native commit ID"))?;
    let _guard=control_lock(repo_path)?;
    let mut p=load_policy(repo_path)?;
    if !p.projection.is_gitignore()||p.destination.is_none()||p.binding.is_none()||!p.projection.matches_recorded_id(p.projection_id.as_deref()){
        return Err(invalid("mirror add -f requires a configured gitignore destination").into());
    }
    let repo=load_single(loader).await?;
    if &id==repo.store().root_commit_id() || repo.view().wc_commit_ids().values().any(|wc|wc==&id) || !repo.index().has_id(&id).await?{
        return Err(invalid("force-add requires an indexed published non-working-copy commit").into());
    }
    if OriginalHistory::open(repo_path)?.is_some_and(|history|history.contains(&id)){
        return Err(invalid("original Git commit paths are already tracked").into());
    }
    let c=repo.store().backend().read_commit(&id).await?;check_hash(&id,&c)?;
    let tree=c.root_tree.as_resolved().ok_or_else(||invalid("conflicted native commit cannot be force-added"))?;
    let mut proposed=p.forced.get(commit).cloned().unwrap_or_default();
    for path in paths{
        checked_repo_path(&path)?;
        let mut tree_id=tree.clone();
        let mut components=path.split('/').peekable();
        while let Some(part)=components.next(){
            let t=repo.store().backend().read_tree(RepoPath::root(),&tree_id).await?;check_hash(&tree_id,&t)?;
            let v=t.entries().find(|e|e.name().as_internal_str()==part).ok_or_else(||invalid("force-add path absent from committed tree"))?;
            if components.peek().is_none(){
                if matches!(v.value(),TreeValue::Tree(_)){return Err(invalid("force-add paths must name exact files, links or gitlinks").into());}
            }else{
                let TreeValue::Tree(child)=v.value() else{return Err(invalid("force-add path is not a file in the committed tree").into());};
                tree_id=child.clone();
            }
        }
        proposed.insert(path);
    }
    if p.forced.get(commit)==Some(&proposed){return Ok(p.into());}
    let destination=p.destination.as_deref().unwrap();
    if destination.exists(){
        validate_destination(destination)?;
        let map:Map=read_json(&destination.join(MAP))?.ok_or_else(||invalid("missing existing mirror map"))?;
        map.validate(&root_binding(repo_path)?.path,p.bookmark.as_deref().unwrap(),&p.projection)?;
        map.validate_forces(&p.forced)?;
        if map.commits.contains_key(commit){return Err(invalid("commit already projected; publish a new native commit before force-add").into());}
    }
    p.forced.insert(commit.to_owned(),proposed);validate_forced(&p.forced)?;
    p.advance()?;durable_json(&repo_path.join(POLICY),&p)?;
    Ok(p.into())
}
fn signature(s:&Signature)->Result<String>{
    if s.name.trim()!=s.name || s.name.is_empty() || s.email.is_empty() ||
        s.name.contains(['\0','\n','\r','<','>']) ||
        s.email.contains(['\0','\n','\r','<','>']) || s.email.chars().any(char::is_whitespace) {
        return Err(invalid("unrepresentable Git author or committer identity").into());
    }
    let zone=s.timestamp.tz_offset;
    if !(-1439..=1439).contains(&zone) || s.timestamp.timestamp.0<0{
        return Err(invalid("unrepresentable Git timestamp").into());
    }
    let n=zone.abs();
    Ok(format!("{} <{}> {} {}{:02}{:02}",s.name,s.email,s.timestamp.timestamp.0/1000,
        if zone<0{'-'}else{'+'},n/60,n%60))
}
fn native_commit_bytes(id:&CommitId,c:&jj_core::backend::Commit,tree:&Oid,parents:&[Oid])->Result<Vec<u8>>{
    // No native signature is silently passed off as a valid Git signature.
    if c.secure_sig.is_some(){return Err(invalid("signed native commit lacks an explicit Git signature projection policy").into());}
    if c.description.contains('\0'){return Err(invalid("unrepresentable Git commit message").into());}
    let mut text=format!("tree {}\n",tree.as_str());
    for p in parents{text.push_str(&format!("parent {}\n",p.as_str()));}
    text.push_str(&format!("author {}\ncommitter {}\n",signature(&c.author)?,signature(&c.committer)?));
    // Preserve distinct native commits even if Git's second-resolution
    // timestamps and other representable fields happen to coincide.
    text.push_str(&format!("slicevcs-native-id {}\nslicevcs-author-ms {}\nslicevcs-committer-ms {}\n\n",
        id.hex(),c.author.timestamp.timestamp.0,c.committer.timestamp.timestamp.0));
    text.push_str(&c.description);
    Ok(text.into_bytes())
}

#[derive(Default, Debug, Serialize)]
struct Counts{commits_written:u64,trees_written:u64,files_written:u64,symlinks_written:u64,cache_hits:u64,
    excluded_paths:u64,skipped_content:u64,source_bytes_inspected:u64}
struct Converter<'a>{
    store:&'a Arc<Store>,path:&'a Path,map:&'a mut Map,original:Option<OriginalHistory>,
    imported_trees:BTreeSet<Oid>,counts:Counts,remaining:Option<u64>,scan_remaining:Option<u64>,forced:&'a ForceAdds,
}
impl Converter<'_>{
    fn budget(&self)->Result<()>{
        if self.map.total()>=MAX_OBJECTS{Err(invalid("mirror object map limit exceeded").into())}else{Ok(())}
    }
    async fn tree(&mut self,id:&TreeId,depth:usize)->Result<Oid>{
        if depth>MAX_DEPTH{return Err(invalid("native tree too deep to export").into());}
        let key=id.hex();
        if let Some(oid)=self.map.trees.get(&key){self.counts.cache_hits+=1;return Ok(Oid::parse(oid)?);}
        self.budget()?;
        let mut entries=Vec::new();
        let native=self.store.backend().read_tree(RepoPath::root(),id).await?;
        check_hash(id,&native)?;
        let mut bytes=0usize;
        for entry in native.entries(){
            let name=entry.name().as_internal_str();
            name_ok(name)?;
            let (mode,oid)=match entry.value(){
                TreeValue::Tree(child)=>(0o40000,Box::pin(self.tree(child,depth+1)).await?),
                TreeValue::File{id,executable,copy_id}=>{
                    if copy_id!=&CopyId::placeholder(){return Err(invalid("Git copy metadata projection not supported").into());}
                    let native=id.hex();
                    let oid=if let Some(oid)=self.map.files.get(&native){
                        self.counts.cache_hits+=1;Oid::parse(oid)?
                    }else{
                        self.budget()?;
                        let mut stream=self.store.read_file(RepoPath::root(),id).await?;
                        let oid=hash(self.path,"blob",&mut stream,&mut self.remaining).await?;
                        self.map.files.insert(native,oid.as_str().to_owned());
                        self.counts.files_written+=1;oid
                    };
                    (if *executable{0o100755}else{0o100644},oid)
                }
                TreeValue::Symlink(id)=>{
                    let native=id.hex();
                    let oid=if let Some(oid)=self.map.symlinks.get(&native){
                        self.counts.cache_hits+=1;Oid::parse(oid)?
                    }else{
                        self.budget()?;
                        let target=self.store.read_symlink(RepoPath::root(),id).await?;
                        check_hash(id,&RawBytes(target.as_bytes()))?;
                        if target.contains('\0'){return Err(invalid("unrepresentable symlink target").into());}
                        let oid=hash_bytes(self.path,"blob",target.into_bytes(),&mut self.remaining).await?;
                        self.map.symlinks.insert(native,oid.as_str().to_owned());
                        self.counts.symlinks_written+=1;oid
                    };
                    (0o120000,oid)
                }
                TreeValue::GitSubmodule(id)=>(0o160000,Oid::from_raw(id.as_bytes())?),
            };
            let mut sort_key=name.as_bytes().to_vec();
            if mode==0o40000{sort_key.push(b'/');}
            let mut raw=format!("{mode:o} {name}\0").into_bytes();
            raw.extend(oid.bytes());
            bytes=bytes.checked_add(raw.len()).filter(|&n|n<=MAX_TREE_BYTES).ok_or_else(||invalid("Git tree entry bytes exceed limit"))?;
            entries.push((sort_key,raw));
        }
        entries.sort_by(|a,b|a.0.cmp(&b.0));
        let mut raw=Vec::with_capacity(bytes);
        for (_,entry) in entries{raw.extend(entry);}
        let oid=hash_bytes(self.path,"tree",raw,&mut self.remaining).await?;
        self.budget()?;
        self.map.trees.insert(key,oid.as_str().to_owned());
        self.counts.trees_written+=1;
        Ok(oid)
    }

    async fn convert(&mut self,target:&CommitId)->Result<Oid>{
        // Iterative parent-first traversal: no recursive commit stack and no
        // materialized working tree. All mapped parents prune whole DAGs.
        let mut todo=vec![(target.clone(),false)];
        let mut active=BTreeSet::new();
        while let Some((id,ready))=todo.pop(){
            if &id==self.store.root_commit_id(){continue;} // virtual JJ root, no Git object
            let key=id.hex();
            if self.map.commits.contains_key(&key){self.counts.cache_hits+=1;continue;}
            self.budget()?;
            let c=self.store.backend().read_commit(&id).await?;
            check_hash(&id,&c)?;
            if !ready{
                if !active.insert(id.clone()){return Err(invalid("cycle in native commit graph").into());}
                if active.len()+todo.len()>MAX_OBJECTS{return Err(invalid("native history traversal limit exceeded").into());}
                todo.push((id.clone(),true));
                for parent in c.parents.iter().rev(){todo.push((parent.clone(),false));}
                continue;
            }
            if c.parents.is_empty(){return Err(invalid("native non-root commit has no parents").into());}
            let mut parents=Vec::new();
            for parent in &c.parents{
                if parent==self.store.root_commit_id(){
                    if c.parents.len()!=1{return Err(invalid("virtual root mixed with real parents").into());}
                    continue;
                }
                let git=self.map.commits.get(&parent.hex()).ok_or_else(||invalid("native parent mapping missing"))?;
                parents.push(Oid::parse(git)?);
            }
            let is_imported=self.original.as_ref().is_some_and(|original|original.contains(&id));
            let oid=if is_imported {
                self.original.as_mut().ok_or_else(||invalid("missing original mapping"))?
                    .materialize_commit(self.store,self.path,&id,&c,&parents,&mut self.imported_trees,
                        &mut self.map.files,&mut self.map.symlinks,&mut self.remaining).await?
            } else {
                let root=c.root_tree.as_resolved().ok_or_else(||invalid("conflicted native tree cannot be mirrored"))?;
                let tree=if self.map.projection.is_gitignore(){
                    let forced=self.forced.get(&key).cloned().unwrap_or_default();
                    let selected=self.selected_paths(root,&parents,&forced).await?;
                    let (oid,_)=self.ignored_tree(root,"",0,&selected).await?;
                    if !forced.is_empty(){self.map.forced_used.insert(key.clone(),forced);}
                    oid
                }else{self.tree(root,0).await?};
                hash_bytes(self.path,"commit",native_commit_bytes(&id,&c,&tree,&parents)?,&mut self.remaining).await?
            };
            self.budget()?;
            self.map.commits.insert(key,oid.as_str().to_owned());
            active.remove(&id);
            self.counts.commits_written+=1;
        }
        Ok(Oid::parse(self.map.commits.get(&target.hex()).ok_or_else(||invalid("virtual root cannot be published"))?)?)
    }
}
#[derive(Debug, Serialize)]
pub(crate) struct SyncStatus{
    state:&'static str, enabled:bool, configured:bool, native_head:Option<String>, git_head:Option<String>, counts:Counts,
}
fn inert(policy:&Policy)->SyncStatus{
    SyncStatus{state:policy.state(),enabled:policy.enabled,configured:policy.destination.is_some(),
        native_head:None,git_head:None,counts:Counts::default()}
}
async fn load_single(loader:&RepoLoader)->Result<Arc<ReadonlyRepo>>{
    let heads=loader.op_heads_store().get_op_heads().await?;
    let [head]=heads.as_slice() else{return Err(invalid("multiple or missing operation heads; explicit resolution required").into());};
    let operation=loader.load_operation(head).await?;
    let repo=loader.load_at(&operation).await?;
    if repo.store().backend_impl::<SliceBackend>().is_none(){return Err(invalid("not a native SliceVCS repository").into());}
    Ok(repo)
}
pub(crate) async fn sync(loader:&RepoLoader,repo_path:&Path)->Result<SyncStatus>{
    // The absent policy is enabled but inert: do not even create a lock file.
    let initial=load_policy(repo_path)?;
    if !initial.active(){return Ok(inert(&initial));}
    let _guard=lock(repo_path)?;
    let p=load_policy(repo_path)?;
    if !p.active(){return Ok(inert(&p));}
    // Refuse an unknown outbox before the mirror changes, not after.
    outbox_at(repo_path)?;
    let destination=p.destination.as_deref().ok_or_else(||invalid("missing local destination"))?;
    let bookmark=p.bookmark.as_deref().ok_or_else(||invalid("missing selected bookmark"))?;
    validate_ref_name(bookmark)?;
    let repo=load_single(loader).await?;
    let head=repo.view().get_local_bookmark(RefName::new(bookmark)).as_resolved()
        .and_then(|target|target.as_ref()).cloned().ok_or_else(||invalid("selected bookmark absent or conflicted"))?;
    let store=repo.store();
    if &head==store.root_commit_id() || repo.view().wc_commit_ids().values().any(|wc|wc==&head) {
        return Err(invalid("mirror requires a selected published non-working-copy commit").into());
    }
    if !repo.index().has_id(&head).await?{return Err(invalid("selected commit not indexed").into());}
    let owner=repo_path.canonicalize()?;
    let parent=destination.parent().ok_or_else(||invalid("missing mirror parent"))?;
    if parent.canonicalize()?.as_path()!=parent{
        return Err(invalid("mirror parent moved or became a symlink").into());
    }
    let mut map=open_destination(destination,&owner,bookmark,&p.projection)?;
    // The root-local policy lock serializes commands for this destination.
    // A ref CAS additionally rejects independent Git updates.
    map.validate_forces(&p.forced)?;
    recover_pending(destination,&mut map)?;
    let original=OriginalHistory::open(repo_path)?;
    let mut converter=Converter{store,path:destination,map:&mut map,original,
        imported_trees:BTreeSet::new(),counts:Counts::default(),remaining:None,scan_remaining:None,forced:&p.forced};
    let oid=converter.convert(&head).await?;
    let counts=std::mem::take(&mut converter.counts);
    drop(converter);
    // Connectivity validates the object closure without rereading native
    // payloads. It may traverse Git metadata; no constant-time claim.
    output(destination,&["fsck","--connectivity-only","--no-dangling",oid.as_str()])?;
    let refname=format!("refs/heads/{bookmark}");
    if let Some(old)=&map.published{
        if old!=oid.as_str(){
            let status=git(destination).args(["merge-base","--is-ancestor",old,oid.as_str()]).status()?;
            if !status.success(){return Err(invalid("Git ref would need a rewrite; disable or reconfigure explicitly").into());}
        }
    }
    // Do not write the selected ref after observing a new native operation.
    let heads=loader.op_heads_store().get_op_heads().await?;
    if heads.len()!=1 || &heads[0]!=repo.operation().id(){
        return Err(invalid("native operation changed during mirror; retry").into());
    }
    if ref_target(destination,&refname)?!=map.published {return Err(invalid("local mirror diverged during conversion; no ref overwritten").into());}
    let changed=map.published.as_deref()!=Some(oid.as_str());
    if changed{
        map.pending=Some(oid.as_str().to_owned());
        map.validate(&owner,bookmark,&p.projection)?;
        durable_json(&destination.join(MAP),&map)?;
        let old=map.published.as_deref().unwrap_or("0000000000000000000000000000000000000000");
        output(destination,&["update-ref","--no-deref",&refname,oid.as_str(),old])?;
        map.published=Some(oid.as_str().to_owned());
        map.pending=None;
        durable_json(&destination.join(MAP),&map)?;
    }else{
        map.validate(&owner,bookmark,&p.projection)?;
        durable_json(&destination.join(MAP),&map)?;
    }
    // Reconcile a completed manual effect with the durable observer. A crash
    // before this write is retried via the existing checked local ref receipt.
    record_synced(repo_path,&p,repo.operation().id().hex(),head.hex(),oid.as_str())?;
    Ok(SyncStatus{state:if changed{"synced"}else{"unchanged"},enabled:true,configured:true,
        native_head:Some(head.hex()),git_head:Some(oid.as_str().to_owned()),counts})
}

// The selected head, not every transient working-copy operation, is the durable
// intent. No remote effect or payload read is performed by this observer.
const OUTBOX: &str = "git-mirror-outbox-v1.json";
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct WorkerFailure{kind:String,message:String,attempts:u32,retry_at_ms:Option<u64>}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Intent {
    schema:u32, generation:u64, owner:PathBuf, destination:PathBuf, bookmark:String,
    operation:String, native_head:Option<String>, state:String, git_head:Option<String>,
    #[serde(default)]
    projection:Projection,
    #[serde(default)]
    projection_id:Option<String>,
    #[serde(default)]
    failure:Option<WorkerFailure>,
}
fn hex_len(s:&str,n:usize)->bool{s.len()==n && s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
impl Intent {
    fn new(owner:PathBuf,p:&Policy,operation:String,native_head:Option<String>,state:&str,git_head:Option<String>)->Result<Self>{
        let i=Self{schema:1,generation:p.generation,owner,destination:p.destination.clone().ok_or_else(||invalid("missing mirror destination"))?,
            bookmark:p.bookmark.clone().ok_or_else(||invalid("missing mirror bookmark"))?,operation,native_head,state:state.to_owned(),git_head,projection:p.projection.clone(),projection_id:p.projection_id.clone(),failure:None};
        i.validate()?;Ok(i)
    }
    fn validate(&self)->Result<()>{
        if self.schema!=1||!self.owner.is_absolute()||!self.destination.is_absolute()||
            !hex_len(&self.operation,128)||self.native_head.as_ref().is_some_and(|id|!hex_len(id,128)) {
            return Err(invalid("invalid mirror outbox record").into());
        }
        crate::ref_publication::check_name(&self.bookmark)?;self.projection.validate()?;
        if self.projection_id.as_ref().is_some_and(|id|!hex_len(id,128)){return Err(invalid("invalid intent projection ID").into());}
        if self.failure.as_ref().is_some_and(|f|f.message.len()>8192){return Err(invalid("oversized worker failure").into());}
        match (self.state.as_str(),self.native_head.as_ref(),self.git_head.as_ref(),self.failure.as_ref()){
            ("pending",Some(_),None,None)|("blocked",None,None,None)=>(),
            ("synced",Some(_),Some(oid),None)=>{Oid::parse(oid)?;},
            ("retry",Some(_),None,Some(f)) if f.kind=="transient"&&f.attempts>0&&f.retry_at_ms.is_some()=>(),
            ("permanent",Some(_),None,Some(f)) if f.kind=="permanent"&&f.attempts>0&&f.retry_at_ms.is_none()=>(),
            _=>return Err(invalid("inconsistent mirror outbox record").into()),
        }
        Ok(())
    }
    fn authorized(&self,owner:&Path,p:&Policy)->bool{
        p.active() && self.owner==owner && self.generation==p.generation &&
        Some(&self.destination)==p.destination.as_ref() && Some(&self.bookmark)==p.bookmark.as_ref() && self.projection==p.projection && self.projection.matches_recorded_id(self.projection_id.as_deref())
    }
}
#[derive(Debug, Serialize)]
pub(crate) struct Observation{
    state:String, generation:u64, intent:Option<Intent>,
    // This is not a projection or a transport worker.
    sender_supported:bool,
}
fn outbox_at(repo_path:&Path)->Result<Option<Intent>>{
    let value=read_json::<Intent>(&repo_path.join(OUTBOX))?;
    if let Some(i)=&value{i.validate()?;}
    Ok(value)
}
fn observation(p:&Policy,owner:&Path,i:Option<Intent>)->Observation{
    let state=if !p.active(){p.state().to_owned()}
        else if let Some(i)=&i {if i.authorized(owner,p){i.state.clone()}else{"superseded".to_owned()}}
        else{"unobserved".to_owned()};
    Observation{state,generation:p.generation,intent:i.filter(|i|i.authorized(owner,p)),sender_supported:false}
}
pub(crate) fn outbox_status(repo_path:&Path)->Result<Observation>{
    crate::store_format::validate_mode(&repo_path.join("store"))?;
    let p=load_policy(repo_path)?;
    let owner=repo_path.canonicalize()?;
    Ok(observation(&p,&owner,outbox_at(repo_path)?))
}
fn type_marker(path:&Path,expected:&str)->Result<()>{
    if !fs::symlink_metadata(path)?.is_dir() || !fs::symlink_metadata(path.join("type"))?.is_file(){
        return Err(invalid("unsupported operation metadata store layout").into());
    }
    let mut actual=String::new();
    File::open(path.join("type"))?.take((expected.len()+1) as u64).read_to_string(&mut actual)?;
    if actual!=expected{return Err(invalid("unsupported operation metadata store type").into());}
    Ok(())
}
async fn published_target(repo_path:&Path,bookmark:&str)->Result<(String,Option<String>)>{
    use jj_core::{backend::Backend, op_heads_store::OpHeadsStore,op_store::{OpStore,RootOperationData}};
    use jj_simple_stores::{simple_backend::SimpleBackend,simple_op_heads_store::SimpleOpHeadsStore,simple_op_store::SimpleOpStore};
    let store_path=repo_path.join("store");
    crate::store_format::validate_mode(&store_path)?;
    type_marker(&store_path,SliceBackend::NAME)?;
    // SimpleBackend::load at the pinned JJ revision only constructs paths and
    // constant IDs. Never instantiate SliceBackend or any chunk/index front.
    let simple=SimpleBackend::load(&store_path);
    let heads_path=repo_path.join("op_heads");
    let operations_path=repo_path.join("op_store");
    type_marker(&heads_path,SimpleOpHeadsStore::NAME)?;
    type_marker(&operations_path,SimpleOpStore::NAME)?;
    for path in [heads_path.join("heads"),operations_path.join("operations"),operations_path.join("views")]{
        if !fs::symlink_metadata(path)?.is_dir(){return Err(invalid("incomplete operation metadata layout").into());}
    }
    let heads=SimpleOpHeadsStore::load(&heads_path);
    let operations=SimpleOpStore::load(&operations_path,RootOperationData{root_commit_id:simple.root_commit_id().clone()});
    // Capture the atomically published pointer under its concrete lock. The
    // immutable operation/view can be read without holding this lock because
    // native GC and operation pruning remain disabled. Recheck pointer under
    // a second short lock; do no bulk or durable I/O in either lock scope.
    let before={let _guard=heads.lock().await?;heads.get_op_heads().await?};
    let [head]=before.as_slice() else{return Err(invalid("multiple or missing operation heads; retry after explicit resolution").into());};
    if head.as_bytes().len()!=operations.root_operation_id().as_bytes().len(){return Err(invalid("invalid operation generation").into());}
    let operation=operations.read_operation(head).await?;
    let view=operations.read_view(&operation.view_id).await?;
    if head!=operations.root_operation_id(){
        check_hash(head,&operation)?;
        check_hash(&operation.view_id,&view)?;
    }
    let target=view.local_bookmarks.iter().find(|(name,_)|name.as_str()==bookmark)
        .and_then(|(_,target)|target.as_resolved()).and_then(|id|id.as_ref())
        .filter(|id|*id!=simple.root_commit_id() && !view.wc_commit_ids.values().any(|wc|wc==*id))
        .map(|id|id.hex());
    {
        let _guard=heads.lock().await?;
        if heads.get_op_heads().await?!=before{return Err(invalid("operation changed during observation; retry").into());}
    }
    Ok((head.hex(),target))
}
pub(crate) async fn observe(repo_path:&Path)->Result<Observation>{
    crate::store_format::validate_mode(&repo_path.join("store"))?;
    let initial=load_policy(repo_path)?;
    let owner=repo_path.canonicalize()?;
    // No lock, outbox, operation read or destination access for inert policy.
    if !initial.active(){return Ok(observation(&initial,&owner,None));}
    let _guard=lock(repo_path)?;
    let p=load_policy(repo_path)?;
    if !p.active(){return Ok(observation(&p,&owner,None));}
    let old=outbox_at(repo_path)?;
    let (operation,head)=published_target(repo_path,p.bookmark.as_deref().ok_or_else(||invalid("missing bookmark"))?).await?;
    // Unchanged head across unrelated operations preserves successful receipt
    // and stable intent IDs. A removed/conflicted/WC target is blocked and
    // supersedes any prior pending target. Observations are coalesced, not a
    // promise to mirror every transient operation or abandoned revision.
    if let Some(previous)=old.as_ref(){
        if previous.authorized(&owner,&p) && previous.native_head==head {
            return Ok(observation(&p,&owner,old));
        }
    }
    let state=if head.is_some(){"pending"}else{"blocked"};
    let i=Intent::new(owner.clone(),&p,operation,head,state,None)?;
    durable_json(&repo_path.join(OUTBOX),&i)?;
    Ok(observation(&p,&owner,Some(i)))
}
fn record_synced(repo_path:&Path,p:&Policy,operation:String,native_head:String,oid:&str)->Result<()>{
    let owner=repo_path.canonicalize()?;
    let i=Intent::new(owner,p,operation,Some(native_head),"synced",Some(oid.to_owned()))?;
    if outbox_at(repo_path)?.as_ref()!=Some(&i){durable_json(&repo_path.join(OUTBOX),&i)?;}
    Ok(())
}

// Experimental read-only qualification entry point for #76. It is not a
// sender and never accesses a configured mirror destination. Pin a specific
// selected published operation/ref, revalidate after inventory capture, then
// stream only the selected regular file while retaining the private pack pin.
#[cfg(unix)]
pub(crate) async fn read_pinned(repo_path:&Path,bookmark:&str,expected_operation:&str,expected_head:&str,path:&str,
    merge_options:jj_core::files::MergeOptions,writer:&mut impl Write)->Result<()>{
    use jj_core::signing::Signer;
    crate::ref_publication::check_name(bookmark)?;
    if !hex_len(expected_operation,128)||!hex_len(expected_head,128){return Err(invalid("expected exact operation and native commit IDs").into());}
    let expected=(expected_operation.to_owned(),Some(expected_head.to_owned()));
    if published_target(repo_path,bookmark).await?!=expected{return Err(invalid("selected published operation or bookmark changed").into());}
    let backend=SliceBackend::load_mirror_pinned(&repo_path.join("store"))?;
    let store=Store::new(Box::new(backend),Signer::new(None,Vec::new()),merge_options);
    if published_target(repo_path,bookmark).await?!=expected{return Err(invalid("selected operation changed during pack pin; retry").into());}
    let id=CommitId::try_from_hex(expected_head).ok_or_else(||invalid("invalid native commit id"))?;
    let commit=store.backend().read_commit(&id).await?;
    check_hash(&id,&commit)?;
    let tree=commit.root_tree.as_resolved().cloned().ok_or_else(||invalid("conflicted tree cannot be pinned"))?;
    let view=crate::projection::Projection::fixed(store.clone(),tree.clone())?;
    let name=RepoPath::from_internal_string(path)?;
    let TreeValue::File{id,..}=view.value(&tree,name).await? else{return Err(invalid("pinned read requires a regular file").into());};
    let mut stream=store.backend().read_file(name,&id).await?;
    let mut data=vec![0;64*1024];
    loop {
        let read=stream.read(&mut data).await?;
        if read==0{break;}
        writer.write_all(&data[..read])?;
    }
    writer.flush()?;
    Ok(())
}

#[cfg(target_os="linux")]
pub(crate) mod worker;
#[cfg(target_os="linux")]
pub(crate) mod remote;

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn policy_defaults_enabled_but_unconfigured(){
        let mut p=Policy::default();
        assert!(p.enabled);assert_eq!(p.state(),"unconfigured");assert_eq!(inert(&p).git_head,None);
        p.enabled=false;assert_eq!(p.state(),"disabled");
        p.destination=Some(PathBuf::from("/disposable"));p.bookmark=Some("main".into());
        assert_eq!(p.state(),"disabled");assert!(p.validate().is_ok());
        p.enabled=true;assert_eq!(p.state(),"needs_reconfigure");assert!(!p.active());
        p.binding=Some(RootBinding{path:PathBuf::from("/native"),device:Some(1),inode:Some(2)});
        assert_eq!(p.state(),"configured");assert!(p.active());
    }
    #[cfg(unix)]
    #[test]
    fn root_binding_detects_replacement_at_same_path(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("repo");
        fs::create_dir(&path).unwrap();let old=root_binding(&path).unwrap();
        fs::rename(&path,temp.path().join("old")).unwrap();fs::create_dir(&path).unwrap();
        let new=root_binding(&path).unwrap();assert_eq!(old.path,new.path);assert_ne!(old,new);
    }
    #[test]
    fn gitignore_selection_never_reads_ignored_payload(){
        use jj_core::{backend::{Backend,Tree},repo_path::RepoPathComponentBuf,signing::Signer,files::{MergeOptions,FileMergeHunkLevel},merge::SameChange};
        futures::executor::block_on(async{
            let temp=tempfile::tempdir().unwrap();let source=temp.path().join("store");fs::create_dir(&source).unwrap();
            let backend=SliceBackend::init(&source,false).unwrap();
            let ignored=backend.write_file(RepoPath::root(),&mut Cursor::new(b"unique excluded bytes".to_vec())).await.unwrap();
            let allowed=backend.write_file(RepoPath::root(),&mut Cursor::new(b"arbitrary binary\0\xff".to_vec())).await.unwrap();
            let rules=backend.write_file(RepoPath::root(),&mut Cursor::new(b"ignored.bin\n".to_vec())).await.unwrap();
            let tree=Tree::from_sorted_entries(vec![
                (RepoPathComponentBuf::new(".gitignore".to_owned()).unwrap(),TreeValue::File{id:rules.clone(),executable:false,copy_id:CopyId::placeholder()}),
                (RepoPathComponentBuf::new("allowed.bin".to_owned()).unwrap(),TreeValue::File{id:allowed.clone(),executable:false,copy_id:CopyId::placeholder()}),
                (RepoPathComponentBuf::new("ignored.bin".to_owned()).unwrap(),TreeValue::File{id:ignored.clone(),executable:false,copy_id:CopyId::placeholder()}),
            ]);
            let id=backend.write_tree(RepoPath::root(),&tree).await.unwrap();
            let store=Store::new(Box::new(backend),Signer::new(None,Vec::new()),MergeOptions{hunk_level:FileMergeHunkLevel::Line,same_change:SameChange::Accept});
            let stage=temp.path().join("stage.git");
            let mut cmd=isolated_git();cmd.args(["init","--bare","--object-format=sha1","--template="]).arg(&stage);checked(cmd).unwrap();
            let projection=Projection::Gitignore;let forced=ForceAdds::new();let mut map=Map::empty(source,"main".into(),projection);
            let _=crate::backend::take_file_read_trace();
            let mut converter=Converter{store:&store,path:&stage,map:&mut map,original:None,imported_trees:BTreeSet::new(),
                counts:Counts::default(),remaining:None,scan_remaining:None,forced:&forced};
            let selected=converter.selected_paths(&id,&[],&BTreeSet::new()).await.unwrap();
            assert_eq!(selected,BTreeSet::from([".gitignore".to_owned(),"allowed.bin".to_owned()]));
            assert!(converter.ignored_tree(&id,"",0,&selected).await.unwrap().1);
            let reads=crate::backend::take_file_read_trace();
            assert!(reads.contains(&allowed.hex()));assert!(reads.contains(&rules.hex()));assert!(!reads.contains(&ignored.hex()));
            assert_eq!(converter.counts.files_written,2);
        });
    }
    #[test]
    fn unsafe_tree_names_fail_closed(){
        for name in ["",".","..",".Git",".jj","a/b","a\\b","a\0b"]{assert!(name_ok(name).is_err());}
        for name in ["a","a.txt","space name","unicode-λ","x\ny"]{assert!(name_ok(name).is_ok());}
    }
    #[test]
    fn refuses_unknown_mirror_policy_schema(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join(POLICY);
        let mut p=Policy::default();
        durable_json(&path,&p).unwrap();assert!(load_policy(temp.path()).is_ok());
        p.schema=2;durable_json(&path,&p).unwrap();let before=fs::read(&path).unwrap();
        let error=load_policy(temp.path()).unwrap_err().to_string();
        assert!(error.contains("invalid mirror policy"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),before);
    }
    #[test]
    fn refuses_unknown_mirror_map_schema(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join(MAP);
        let mut map=Map::empty(temp.path().to_owned(),"main".into(),Projection::Full);
        let check=||read_json::<Map>(&path).unwrap().unwrap().validate(temp.path(),"main",&Projection::Full);
        durable_json(&path,&map).unwrap();assert!(check().is_ok());
        map.schema=2;durable_json(&path,&map).unwrap();let before=fs::read(&path).unwrap();
        let error=check().unwrap_err().to_string();
        assert!(error.contains("mirror belongs to another native root"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),before);
    }
    #[test]
    fn refuses_unknown_outbox_schema(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join(OUTBOX);
        let mut intent=Intent{schema:1,generation:0,owner:temp.path().to_owned(),destination:PathBuf::from("/disposable"),
            bookmark:"main".into(),operation:"0".repeat(128),native_head:None,state:"blocked".into(),git_head:None,
            projection:Projection::Full,projection_id:None,failure:None};
        durable_json(&path,&intent).unwrap();assert!(outbox_at(temp.path()).is_ok());
        intent.schema=2;durable_json(&path,&intent).unwrap();let before=fs::read(&path).unwrap();
        let error=outbox_at(temp.path()).unwrap_err().to_string();
        assert!(error.contains("invalid mirror outbox record"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),before);
    }
    #[test]
    fn saved_mirror_state_must_be_complete(){
        let binding=|device|Some(RootBinding{path:PathBuf::from("/native"),device,inode:Some(2)});
        let bound=Policy{destination:Some(PathBuf::from("/disposable")),bookmark:Some("main".into()),binding:binding(Some(1)),..Policy::default()};
        assert!(bound.validate().is_ok());
        for wrong in [Policy{binding:binding(Some(1)),..Policy::default()},Policy{binding:binding(None),..bound}]{
            let error=wrong.validate().unwrap_err().to_string();
            assert!(error.contains("invalid mirror root authorization binding"),"{error}");
        }
        let intent=|state:&str,git_head:Option<&str>|Intent{schema:1,generation:0,owner:PathBuf::from("/native"),
            destination:PathBuf::from("/disposable"),bookmark:"main".into(),operation:"0".repeat(128),
            native_head:Some("0".repeat(128)),state:state.into(),git_head:git_head.map(str::to_owned),
            projection:Projection::Full,projection_id:None,failure:None};
        assert!(intent("synced",Some(&"1".repeat(40))).validate().is_ok());
        for wrong in [intent("synced",None),intent("blocked",None),intent("retry",None),intent("other",None)]{
            let error=wrong.validate().unwrap_err().to_string();
            assert!(error.contains("inconsistent mirror outbox record"),"{error}");
        }
    }
    #[test]
    fn metadata_store_type_must_be_a_known_regular_file(){
        let temp=tempfile::tempdir().unwrap();let marker=temp.path().join("type");
        fs::create_dir(&marker).unwrap();
        let error=type_marker(temp.path(),"known").unwrap_err().to_string();
        assert!(error.contains("unsupported operation metadata store layout"),"{error}");
        fs::remove_dir(&marker).unwrap();
        for text in ["other","known-and-more"]{
            fs::write(&marker,text).unwrap();
            let error=type_marker(temp.path(),"known").unwrap_err().to_string();
            assert!(error.contains("unsupported operation metadata store type"),"{error}");
        }
        fs::write(&marker,"known").unwrap();type_marker(temp.path(),"known").unwrap();
    }
}
