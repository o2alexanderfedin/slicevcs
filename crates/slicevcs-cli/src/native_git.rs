//! Local-only default-enabled mirror and qualification primitives. This never chooses
//! a destination, contacts a remote, snapshots a workspace, or rewrites refs.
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

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Policy {
    schema: u32,
    #[serde(default)]
    generation: u64,
    enabled: bool,
    destination: Option<PathBuf>,
    bookmark: Option<String>,
}
impl Default for Policy {
    fn default() -> Self {
        Self { schema: 1, generation: 0, enabled: true, destination: None, bookmark: None }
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
        Ok(())
    }
    fn advance(&mut self)->Result<()> {
        self.generation=self.generation.checked_add(1).ok_or_else(||invalid("mirror policy generation exhausted"))?;
        Ok(())
    }
    fn state(&self) -> &'static str {
        if !self.enabled { "disabled" } else if self.destination.is_none() { "unconfigured" } else { "configured" }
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
}
impl From<Policy> for Status {
    fn from(p: Policy) -> Self {
        Self { enabled: p.enabled, configured: p.destination.is_some(), generation:p.generation, state: p.state(),
            destination:p.destination, bookmark:p.bookmark, automatic:false, remote_push_supported:false,local_worker_supported:cfg!(target_os="linux") }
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
fn lock(repo_path: &Path) -> Result<File> {
    let path=repo_path.join("git-mirror-policy-v1.lock");
    if let Ok(m)=fs::symlink_metadata(&path) {
        if !m.is_file() || m.file_type().is_symlink(){return Err(invalid("invalid mirror policy lock").into());}
    }
    let f=OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)?;
    f.try_lock().map_err(|_|io::Error::other("mirror policy or sync already in use"))?;
    Ok(f)
}
fn load_policy(repo_path:&Path)->Result<Policy>{
    let p=read_json::<Policy>(&repo_path.join(POLICY))?.unwrap_or_default();
    p.validate()?;
    Ok(p)
}
pub(crate) fn status(repo_path:&Path)->Result<Status>{Ok(load_policy(repo_path)?.into())}
pub(crate) fn set_enabled(repo_path:&Path,enabled:bool)->Result<Status>{
    let _guard=lock(repo_path)?;
    let mut p=load_policy(repo_path)?;
    if p.enabled!=enabled {p.advance()?;p.enabled=enabled;durable_json(&repo_path.join(POLICY),&p)?;}
    Ok(p.into())
}
pub(crate) fn configure(repo_path:&Path,workspace_root:&Path,path:&Path,bookmark:String)->Result<Status>{
    crate::ref_publication::check_name(&bookmark)?;
    let _guard=lock(repo_path)?;
    let owner=repo_path.canonicalize()?;
    let root=workspace_root.canonicalize()?;
    let parent=path.parent().ok_or_else(||invalid("mirror must have existing parent directory"))?.canonicalize()?;
    let name=path.file_name().ok_or_else(||invalid("missing mirror directory name"))?;
    let destination=parent.join(name);
    if destination.starts_with(&root) || destination.starts_with(&owner) ||
        owner.parent().and_then(Path::parent).is_some_and(|source|destination.starts_with(source)){
        return Err(invalid("mirror must be outside native workspace and control directory").into());
    }
    match fs::symlink_metadata(&destination){
        Ok(m) if m.is_dir() && !m.file_type().is_symlink()=>{
            // Never adopt, modify or overwrite an unrelated existing repository.
            let map:Map=read_json(&destination.join(MAP))?.ok_or_else(||invalid("existing directory is not a SliceVCS mirror"))?;
            map.validate(&owner,&bookmark)?;
        }
        Ok(_)=>return Err(invalid("mirror destination must not be a file or symlink").into()),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(e.into()),
    }
    validate_ref_name(&bookmark)?;
    let mut p=load_policy(repo_path)?;
    if p.destination.as_ref()!=Some(&destination) || p.bookmark.as_ref()!=Some(&bookmark) {
        p.advance()?;
        p.destination=Some(destination);
        p.bookmark=Some(bookmark);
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
}
impl Map {
    fn empty(owner:PathBuf,bookmark:String)->Self{
        Self{schema:1,owner,bookmark,commits:BTreeMap::new(),trees:BTreeMap::new(),files:BTreeMap::new(),
            symlinks:BTreeMap::new(),published:None,pending:None}
    }
    fn validate(&self,owner:&Path,bookmark:&str)->Result<()> {
        if self.schema!=1 || self.owner.as_path()!=owner || self.bookmark!=bookmark {
            return Err(invalid("mirror belongs to another native root/bookmark or format").into());
        }
        if self.total()>MAX_OBJECTS{return Err(invalid("mirror object map limit exceeded").into());}
        for (map,len) in [(&self.commits,128),(&self.trees,128),(&self.files,66),(&self.symlinks,128)] {
            for (native,oid) in map{
                if native.len()!=len || !native.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){
                    return Err(invalid("invalid native object mapping").into());
                }
                Oid::parse(oid)?;
            }
        }
        for oid in self.published.iter().chain(self.pending.iter()){
            Oid::parse(oid)?;
            if !self.commits.values().any(|value|value==oid){return Err(invalid("unmapped mirror ref").into());}
        }
        Ok(())
    }
    fn total(&self)->usize{self.commits.len()+self.trees.len()+self.files.len()+self.symlinks.len()}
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
fn open_destination(path:&Path,owner:&Path,bookmark:&str)->Result<Map>{
    if fs::symlink_metadata(path).is_ok(){
        validate_destination(path)?;
        let m:Map=read_json(&path.join(MAP))?.ok_or_else(||invalid("existing mirror has no owned mapping; never adopt"))?;
        m.validate(owner,bookmark)?;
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
    let map=Map::empty(owner.to_owned(),bookmark.to_owned());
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
struct Counts{commits_written:u64,trees_written:u64,files_written:u64,symlinks_written:u64,cache_hits:u64}
struct Converter<'a>{
    store:&'a Arc<Store>,path:&'a Path,map:&'a mut Map,original:Option<OriginalHistory>,
    imported_trees:BTreeSet<Oid>,counts:Counts,remaining:Option<u64>,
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
                let tree=self.tree(root,0).await?;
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
    if !initial.enabled || initial.destination.is_none(){return Ok(inert(&initial));}
    let _guard=lock(repo_path)?;
    let p=load_policy(repo_path)?;
    if !p.enabled || p.destination.is_none(){return Ok(inert(&p));}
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
    let mut map=open_destination(destination,&owner,bookmark)?;
    // The root-local policy lock serializes commands for this destination.
    // A ref CAS additionally rejects independent Git updates.
    recover_pending(destination,&mut map)?;
    let mut converter=Converter{store,path:destination,map:&mut map,original:OriginalHistory::open(repo_path)?,
        imported_trees:BTreeSet::new(),counts:Counts::default(),remaining:None};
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
        map.validate(&owner,bookmark)?;
        durable_json(&destination.join(MAP),&map)?;
        let old=map.published.as_deref().unwrap_or("0000000000000000000000000000000000000000");
        output(destination,&["update-ref","--no-deref",&refname,oid.as_str(),old])?;
        map.published=Some(oid.as_str().to_owned());
        map.pending=None;
        durable_json(&destination.join(MAP),&map)?;
    }else{
        map.validate(&owner,bookmark)?;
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
    failure:Option<WorkerFailure>,
}
fn hex_len(s:&str,n:usize)->bool{s.len()==n && s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
impl Intent {
    fn new(owner:PathBuf,p:&Policy,operation:String,native_head:Option<String>,state:&str,git_head:Option<String>)->Result<Self>{
        let i=Self{schema:1,generation:p.generation,owner,destination:p.destination.clone().ok_or_else(||invalid("missing mirror destination"))?,
            bookmark:p.bookmark.clone().ok_or_else(||invalid("missing mirror bookmark"))?,operation,native_head,state:state.to_owned(),git_head,failure:None};
        i.validate()?;Ok(i)
    }
    fn validate(&self)->Result<()>{
        if self.schema!=1||!self.owner.is_absolute()||!self.destination.is_absolute()||
            !hex_len(&self.operation,128)||self.native_head.as_ref().is_some_and(|id|!hex_len(id,128)) {
            return Err(invalid("invalid mirror outbox record").into());
        }
        crate::ref_publication::check_name(&self.bookmark)?;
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
        p.enabled && self.owner==owner && self.generation==p.generation &&
        Some(&self.destination)==p.destination.as_ref() && Some(&self.bookmark)==p.bookmark.as_ref()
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
    let state=if !p.enabled || p.destination.is_none(){p.state().to_owned()}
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
    if !initial.enabled||initial.destination.is_none(){return Ok(observation(&initial,&owner,None));}
    let _guard=lock(repo_path)?;
    let p=load_policy(repo_path)?;
    if !p.enabled||p.destination.is_none(){return Ok(observation(&p,&owner,None));}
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

// Local asynchronous worker: immutable private staging is deliberately
// separate from the short policy-fenced destination publication phase.
#[cfg(target_os="linux")]
pub(crate) mod worker {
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
fn local_object_dirs(destination:&Path)->Result<()>{
    real_dir(&destination.join("objects"))?;
    for name in ["info","pack"]{real_dir(&destination.join("objects").join(name))?;}
    // The alternate must not walk symlinked shards or object files. Current
    // mirror path is trusted/cooperating; hostile directory replacement is
    // not a security boundary. No nested alternates or promisor transport.
    for entry in fs::read_dir(destination.join("objects"))?{
        let item=entry?;let name=item.file_name();let Some(text)=name.to_str() else{return Err(invalid("non-UTF8 Git object entry").into());};
        if text=="info"||text=="pack"||hex_len(text,2){
            real_dir(&item.path())?;
            for child in fs::read_dir(item.path())?{
                let child=child?;
                if !child.file_type()?.is_file(){return Err(invalid("non-regular Git alternate object entry").into());}
                if child.file_name().to_string_lossy().ends_with(".promisor"){return Err(invalid("promisor Git alternate unsupported").into());}
            }
        }else{return Err(invalid("unknown Git object layout").into());}
    }
    Ok(())
}
#[derive(Clone,Debug,PartialEq,Eq)]
struct Snapshot{raw:Option<Map>,actual:Option<String>,effective:Map}
fn snapshot(destination:&Path,owner:&Path,bookmark:&str)->Result<Snapshot>{
    parent_check(destination)?;
    match fs::symlink_metadata(destination){
        Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(Snapshot{raw:None,actual:None,effective:Map::empty(owner.to_owned(),bookmark.to_owned())}),
        Err(e)=>return Err(e.into()),
        Ok(m) if !m.is_dir()=>return Err(invalid("mirror destination is no longer an actual directory").into()),
        Ok(_)=>{}
    }
    validate_destination(destination)?;local_object_dirs(destination)?;
    let raw:Map=read_json(&destination.join(MAP))?.ok_or_else(||invalid("existing destination is not an owned mirror"))?;
    raw.validate(owner,bookmark)?;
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
        if text.contains(['\n','\r','\0']){return Err(invalid("unsafe Git alternate location").into());}
        // Only the private staging repository has this read-only access to the
        // already-owned destination. No alternates are installed in the mirror.
        let mut f=OpenOptions::new().write(true).create_new(true).open(path.join("objects/info/alternates"))?;
        f.write_all(text.as_bytes())?;f.write_all(b"\n")?;
    }
    Ok(())
}
fn init_destination_atomic(destination:&Path,owner:&Path,bookmark:&str)->Result<()>{
    let parent=destination.parent().ok_or_else(||invalid("missing destination parent"))?;
    let temp=tempfile::Builder::new().prefix(".slicevcs-mirror-empty-init-").tempdir_in(parent)?;
    let new=temp.path().join("repo");
    open_destination(&new,owner,bookmark)?;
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
    let original=snapshot(&intent.destination,&owner,&intent.bookmark).map_err(Problem::classified)?;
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
    let mut converter=Converter{store:&store,path:&stage,map:&mut map,
        original:OriginalHistory::open(repo_path).map_err(Problem::classified)?,imported_trees:BTreeSet::new(),counts:Counts::default(),remaining:Some(limit)};
    let oid=converter.convert(&id).await.map_err(Problem::classified)?;
    let counts=std::mem::take(&mut converter.counts);drop(converter);drop(store);
    // Stage-only checks; destination is an alternate read source, never the
    // staging output. An immutable map cache still prunes old native payloads.
    map.validate(&owner,&intent.bookmark).map_err(Problem::classified)?;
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
    let live=snapshot(&intent.destination,&owner,&intent.bookmark).map_err(Problem::classified)?;
    if live!=original{return Err(Problem::transient("destination receipt/ref changed during staging; retry"));}
    if live.raw.is_none(){init_destination_atomic(&intent.destination,&owner,&intent.bookmark).map_err(Problem::transient)?;}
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
        map.validate(&owner,&intent.bookmark).map_err(Problem::classified)?;
        durable_json(&intent.destination.join(MAP),&map).map_err(Problem::transient)?;
        let old=map.published.as_deref().unwrap_or("0000000000000000000000000000000000000000");
        // A command failure is uncertain: preserve pending receipt, reconcile
        // exact actual ref on next observation/attempt, never force a rewrite.
        output(&intent.destination,&["update-ref","--no-deref",&refname,oid.as_str(),old]).map_err(Problem::transient)?;
        map.published=Some(oid.as_str().to_owned());map.pending=None;
    }
    map.validate(&owner,&intent.bookmark).map_err(Problem::classified)?;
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
}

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
        p.enabled=true;assert_eq!(p.state(),"configured");
    }
    #[test]
    fn unsafe_tree_names_fail_closed(){
        for name in ["",".","..",".Git",".jj","a/b","a\\b","a\0b"]{assert!(name_ok(name).is_err());}
        for name in ["a","a.txt","space name","unicode-λ","x\ny"]{assert!(name_ok(name).is_ok());}
    }
}
