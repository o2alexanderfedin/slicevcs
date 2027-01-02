//! Scoped optional Git transport. No external endpoint is inferred and
//! raw transport/helper output is never logged or persisted.
use super::*;
use std::{os::unix::{fs::{MetadataExt,PermissionsExt,DirBuilderExt},process::CommandExt},
    os::fd::{AsRawFd,RawFd},time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
const REMOTE_POLICY:&str="git-mirror-remote-policy-v1.json";
const REMOTE_JOURNAL:&str="git-mirror-remote-journal-v1.json";
const REMOTE_SCRATCH:&str="git-mirror-remote-worker-v1";
const ACTIVE:&str="active";
const OWNER:&str="owner.json";
const MAX_CAPTURE:usize=64*1024;
const MAX_RETIRED:usize=32;
const ZERO:&str="0000000000000000000000000000000000000000";

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Helper{path:PathBuf,device:u64,inode:u64}
fn helper_identity(path:&Path)->Result<Helper>{
    let canonical=path.canonicalize()?;
    let text=canonical.to_str().ok_or_else(||invalid("invalid external credential helper location"))?;
    // Git helper command resolution can invoke a shell. Only a single
    // canonical executable pathname without any shell metacharacters/args.
    if !canonical.is_absolute()||text.len()>4096||
        !text.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'/'|b'.'|b'_'|b'-')){
        return Err(invalid("credential helper must be a canonical safe executable pathname (no arguments)").into());
    }
    let m=fs::symlink_metadata(&canonical)?;
    // SAFETY: geteuid has no input and returns the effective local UID.
    let uid=unsafe{libc::geteuid()};
    if !m.is_file()||m.mode()&0o111==0||m.mode()&0o022!=0||(m.uid()!=0&&m.uid()!=uid){
        return Err(invalid("credential helper must be a trusted executable, not group/world writable").into());
    }
    Ok(Helper{path:canonical,device:m.dev(),inode:m.ino()})
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
enum Endpoint{Https{url:String,helper:Option<Helper>},Ssh{url:String},Local{binding:RootBinding}}
fn valid_dns(host:&str)->bool{
    if host.is_empty()||host.len()>253||host.ends_with('.')||!host.split('.').all(|label|{
        !label.is_empty()&&label.len()<=63&&!label.starts_with('-')&&!label.ends_with('-')&&
        label.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')
    }){return false;}
    // Several clients interpret short/octal/hex numeric aliases as IPv4.
    // Only canonical dotted-decimal literals are permitted in that family.
    let numeric=host.split('.').all(|part|part.bytes().all(|b|b.is_ascii_digit())||
        part.strip_prefix("0x").or_else(||part.strip_prefix("0X"))
            .is_some_and(|hex|!hex.is_empty()&&hex.bytes().all(|b|b.is_ascii_hexdigit())));
    !numeric||host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip|ip.to_string()==host)
}
fn canonical_url(input:&str)->Result<(String,&'static str)>{
    // Conservative unambiguous subset; reject credentials, query, fragment,
    // percent encoding, SCP/ext helpers, unsafe path, Unicode/IPv6 aliases.
    if input.len()>4096||!input.is_ascii()||input.bytes().any(|b|b.is_ascii_whitespace()||b.is_ascii_control()||matches!(b,b'%'|b'?'|b'#'|b'\\')){
        return Err(invalid("remote URL contains unsupported or unsafe components").into());
    }
    let (scheme,rest,default_port)=if let Some(rest)=input.strip_prefix("https://"){("https",rest,443)}
        else if let Some(rest)=input.strip_prefix("ssh://"){("ssh",rest,22)}
        else{return Err(invalid("only explicit HTTPS or SSH URLs are supported").into());};
    let (authority,path)=rest.split_once('/').ok_or_else(||invalid("remote URL needs an explicit repository path"))?;
    if path.is_empty()||!path.split('/').all(|p|!p.is_empty()&&!matches!(p,"."|"..")&&p.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'_'|b'-'|b'~'))){
        return Err(invalid("remote URL repository path is not canonical").into());
    }
    let (user,host_port)=if scheme=="ssh"{
        let (u,h)=authority.split_once('@').ok_or_else(||invalid("SSH URL needs an explicit username"))?;
        if u.is_empty()||u.len()>64||!u.as_bytes()[0].is_ascii_alphanumeric()||
            !u.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))||h.contains('@'){
            return Err(invalid("SSH username is not canonical; embedded credentials forbidden").into());
        }
        (Some(u),h)
    }else{
        if authority.contains('@'){return Err(invalid("HTTPS credentials in URLs are forbidden").into());}
        (None,authority)
    };
    let (host,port)=match host_port.split_once(':'){
        Some((h,p))=>{
            if p.is_empty()||!p.bytes().all(|b|b.is_ascii_digit()){return Err(invalid("invalid remote port").into());}
            let n=p.parse::<u16>().map_err(|_|invalid("invalid remote port"))?;
            if n==0{return Err(invalid("invalid remote port").into());}(h,n)
        }
        None=>(host_port,default_port),
    };
    if !valid_dns(host){return Err(invalid("unsupported remote host syntax").into());}
    let mut canonical=format!("{scheme}://");
    if let Some(u)=user{canonical.push_str(u);canonical.push('@');}
    canonical.push_str(&host.to_ascii_lowercase());
    if port!=default_port{canonical.push_str(&format!(":{port}"));}
    canonical.push('/');canonical.push_str(path);Ok((canonical,scheme))
}
fn exact_ref(reference:&str)->Result<()>{
    let name=reference.strip_prefix("refs/heads/").ok_or_else(||invalid("remote ref must be a full refs/heads/ name"))?;
    crate::ref_publication::check_name(name)?;
    if name.contains("..")||name.ends_with('.')||name.split('/').any(|p|p.ends_with(".lock")){
        return Err(invalid("invalid remote branch ref").into());
    }
    Ok(())
}
impl Endpoint{
    fn from_url(url:&str,helper:Option<&Path>)->Result<Self>{
        let (url,scheme)=canonical_url(url)?;
        if scheme=="ssh"{
            if helper.is_some(){return Err(invalid("HTTPS credential helper cannot be used for SSH").into());}
            Ok(Self::Ssh{url})
        }else{
            Ok(Self::Https{url,helper:helper.map(helper_identity).transpose()?})
        }
    }
    fn local(path:&Path)->Result<Self>{
        let binding=root_binding(path)?;
        if path!=binding.path.as_path(){return Err(invalid("local receiver path must already be canonical (no symlink or traversal)").into());}
        crate::pack_pin::require_local_fs(&binding.path)?;
        let text=binding.path.to_str().ok_or_else(||invalid("invalid local fixture receiver path"))?;
        if !text.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'/'|b'.'|b'_'|b'-')){
            return Err(invalid("local receiver path must be canonical and unambiguous").into());
        }
        Ok(Self::Local{binding})
    }
    fn validate(&self)->Result<()>{
        match self{
            Self::Https{url,helper}=>{
                if canonical_url(url)?!=(url.clone(),"https"){return Err(invalid("noncanonical HTTPS remote policy").into());}
                if let Some(h)=helper{
                    let Some(text)=h.path.to_str()else{return Err(invalid("invalid helper path").into());};
                    if !h.path.is_absolute()||!text.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'/'|b'.'|b'_'|b'-')){
                        return Err(invalid("invalid recorded credential helper").into());
                    }
                }
            }
            Self::Ssh{url}=>if canonical_url(url)?!=(url.clone(),"ssh"){return Err(invalid("noncanonical SSH remote policy").into());},
            Self::Local{binding}=>{
                let Some(text)=binding.path.to_str()else{return Err(invalid("invalid receiver path").into());};
                if !binding.path.is_absolute()||binding.device.is_none()||binding.inode.is_none()||
                    !text.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'/'|b'.'|b'_'|b'-')){
                    return Err(invalid("invalid recorded local receiver").into());
                }
            }
        }
        Ok(())
    }
    fn url(&self)->String{match self{Self::Https{url,..}|Self::Ssh{url}=>url.clone(),Self::Local{binding}=>format!("file://{}",binding.path.display())}}
    fn protocol(&self)->&'static str{match self{Self::Https{..}=>"https",Self::Ssh{..}=>"ssh",Self::Local{..}=>"file"}}
    fn identity_matches(&self)->bool{
        match self{
            Self::Https{helper:Some(h),..}=>helper_identity(&h.path).is_ok_and(|now|&now==h),
            Self::Local{binding}=>root_binding(&binding.path).is_ok_and(|now|&now==binding),
            _=>true,
        }
    }
    fn live_check(&self,owner:&Path,local:&Path)->Result<()>{
        match self{
            Self::Https{helper:Some(h),..}=>{
                if &helper_identity(&h.path)?!=h{return Err(invalid("credential helper changed; explicit remote reconfigure required").into());}
            }
            Self::Local{binding}=>{
                if &root_binding(&binding.path)?!=binding{return Err(invalid("local receiver identity changed").into());}
                crate::pack_pin::require_local_fs(&binding.path)?;
                let receiver=&binding.path;
                if receiver.starts_with(local)||local.starts_with(receiver)||receiver.starts_with(owner)||
                    owner.parent().and_then(Path::parent).is_some_and(|root|receiver.starts_with(root)||root.starts_with(receiver)){
                    return Err(invalid("local receiver must be independent of native root and mirror").into());
                }
                // This explicit local transport is a fixture-style independent
                // bare receiver; refuse executable custom hooks/config includes
                // or arbitrary receiver commands. Git transport additionally
                // propagates the private hooksPath from its trusted stage.
                let cfg=receiver.join("config");
                let mut c=isolated_git();c.args(["config","--no-includes","--file"]).arg(cfg).args(["--name-only","--list"]);
                let names=checked(c).map_err(|_|invalid("cannot validate local receiver configuration"))?;
                for key in names.lines(){if !matches!(key.to_ascii_lowercase().as_str(),
                    "core.repositoryformatversion"|"extensions.objectformat"|"core.filemode"|"core.bare"|"core.logallrefupdates"|"core.fsync"|"core.fsyncmethod"|
                    "receive.denynonfastforwards"|"receive.denydeletes"){return Err(invalid("local receiver has unsupported config").into());}}
                validate_destination(receiver).map_err(|_|invalid("local receiver is not a qualified bare SHA-1 object database"))?;
                super::worker::local_object_dirs(receiver)?;
                match fs::symlink_metadata(receiver.join("hooks")){
                    Ok(m) if m.is_dir()=>for child in fs::read_dir(receiver.join("hooks"))?{
                        let child=child?;if !child.file_type()?.is_file()||!child.file_name().to_string_lossy().ends_with(".sample"){
                            return Err(invalid("custom local receiver hooks are not supported").into());
                        }
                    },
                    Ok(_)=>return Err(invalid("invalid local receiver hooks path").into()),
                    Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
                    Err(e)=>return Err(e.into()),
                }
            }
            _=>{}
        }
        Ok(())
    }
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct RemoteConfig{endpoint:Endpoint,reference:String,local_destination:PathBuf,local_bookmark:String,projection_id:String}
impl RemoteConfig{
    fn validate(&self)->Result<()>{
        self.endpoint.validate()?;exact_ref(&self.reference)?;
        crate::ref_publication::check_name(&self.local_bookmark)?;
        if !self.local_destination.is_absolute()||!hex_len(&self.projection_id,128){return Err(invalid("invalid remote local binding").into());}
        Ok(())
    }
    fn matches_local(&self,p:&Policy)->bool{
        p.active()&&p.destination.as_ref()==Some(&self.local_destination)&&p.bookmark.as_ref()==Some(&self.local_bookmark)&&p.projection.fingerprint()==self.projection_id
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct RemotePolicy{schema:u32,generation:u64,enabled:bool,binding:Option<RootBinding>,config:Option<RemoteConfig>}
impl Default for RemotePolicy{
    fn default()->Self{Self{schema:1,generation:0,enabled:true,binding:None,config:None}}
}
fn load_remote(repo:&Path)->Result<RemotePolicy>{
    let mut p=read_json::<RemotePolicy>(&repo.join(REMOTE_POLICY))?.unwrap_or_default();
    if p.schema!=1||p.binding.is_some()&&p.config.is_none(){return Err(invalid("invalid remote mirror policy").into());}
    if let Some(c)=&p.config{c.validate()?;}
    if let Some(b)=&p.binding{if b!=&root_binding(repo)?{p.binding=None;}}
    Ok(p)
}
fn advance(p:&mut RemotePolicy)->Result<()>{
    p.generation=p.generation.checked_add(1).ok_or_else(||invalid("remote generation exhausted"))?;Ok(())
}
fn policy_state(remote:&RemotePolicy,local:&Policy)->&'static str{
    if !remote.enabled{"disabled"}else if remote.config.is_none(){"unconfigured"}
    else if remote.binding.is_none(){"needs_reconfigure"}
    else if !local.enabled{"local_disabled"}
    else if !remote.config.as_ref().is_some_and(|c|c.matches_local(local)&&c.endpoint.identity_matches()){"needs_reconfigure"}
    else{"configured"}
}
#[derive(Debug,Serialize)]
pub(crate) struct Status{state:&'static str,enabled:bool,generation:u64,local_generation:u64,config:Option<RemoteConfig>}
fn status_of(r:RemotePolicy,p:&Policy)->Status{
    Status{state:policy_state(&r,p),enabled:r.enabled,generation:r.generation,local_generation:p.generation,config:r.config}
}
pub(crate) fn status(repo:&Path)->Result<Status>{let p=load_policy(repo)?;Ok(status_of(load_remote(repo)?,&p))}
pub(crate) fn set_enabled(repo:&Path,enabled:bool)->Result<Status>{
    let _guard=control_lock(repo)?;let local=load_policy(repo)?;let mut p=load_remote(repo)?;
    if p.enabled!=enabled{advance(&mut p)?;p.enabled=enabled;durable_json(&repo.join(REMOTE_POLICY),&p)?;}
    Ok(status_of(p,&local))
}
pub(crate) fn configure(repo:&Path,url:Option<&str>,local_path:Option<&Path>,reference:String,helper:Option<&Path>)->Result<Status>{
    let endpoint=match (url,local_path){
        (Some(url),None)=>Endpoint::from_url(url,helper)?,
        (None,Some(path)) if helper.is_none()=>Endpoint::local(path)?,
        _=>return Err(invalid("configure requires exactly one HTTPS/SSH URL or explicit local bare receiver; helper only for HTTPS").into()),
    };
    exact_ref(&reference)?;validate_ref_name(reference.strip_prefix("refs/heads/").ok_or_else(||invalid("invalid branch ref"))?)?;
    let _guard=control_lock(repo)?;let local=load_policy(repo)?;
    if !local.active(){return Err(invalid("configure an authorized local mirror first").into());}
    let binding=root_binding(repo)?;
    let config=RemoteConfig{endpoint,reference,local_destination:local.destination.clone().ok_or_else(||invalid("missing local destination"))?,
        local_bookmark:local.bookmark.clone().ok_or_else(||invalid("missing local bookmark"))?,projection_id:local.projection.fingerprint()};
    config.validate()?;config.endpoint.live_check(&binding.path,&config.local_destination)?;
    let mut r=load_remote(repo)?;
    if r.config.as_ref()!=Some(&config)||r.binding.as_ref()!=Some(&binding){
        advance(&mut r)?;r.config=Some(config);r.binding=Some(binding);durable_json(&repo.join(REMOTE_POLICY),&r)?;
    }
    Ok(status_of(r,&local))
}

#[derive(Clone,Debug,PartialEq,Eq)]
struct Live{binding:RootBinding,config:RemoteConfig,local_generation:u64,remote_generation:u64,head:String,oid:String}
enum Readiness{Inert(&'static str),Ready(Live)}
fn scope_current(repo:&Path,live:&Live)->Result<bool>{
    let local=load_policy(repo)?;let remote=load_remote(repo)?;
    Ok(policy_state(&remote,&local)=="configured"&&remote.generation==live.remote_generation&&local.generation==live.local_generation&&
        remote.binding.as_ref()==Some(&live.binding)&&remote.config.as_ref()==Some(&live.config))
}
async fn current(repo:&Path)->Result<Readiness>{
    let local=load_policy(repo)?;let remote=load_remote(repo)?;
    let state=policy_state(&remote,&local);
    if state!="configured"{return Ok(Readiness::Inert(state));}
    let owner=root_binding(repo)?;
    let config=remote.config.clone().ok_or_else(||invalid("missing active remote config"))?;
    let Some(intent)=outbox_at(repo)?else{return Ok(Readiness::Inert("local_pending"));};
    if !intent.authorized(&owner.path,&local)||intent.state!="synced"{return Ok(Readiness::Inert("local_pending"));}
    let Some(head)=intent.native_head.clone()else{return Ok(Readiness::Inert("local_pending"));};
    let Some(oid)=intent.git_head.clone()else{return Ok(Readiness::Inert("local_pending"));};
    let (_,latest)=published_target(repo,&config.local_bookmark).await?;
    if latest.as_ref()!=Some(&head){return Ok(Readiness::Inert("local_pending"));}
    validate_destination(&config.local_destination)?;
    super::worker::local_object_dirs(&config.local_destination)?;
    let map:Map=read_json(&config.local_destination.join(MAP))?.ok_or_else(||invalid("missing local mirror map"))?;
    map.validate(&owner.path,&config.local_bookmark,&local.projection)?;
    map.validate_forces(&local.forced)?;
    if map.pending.is_some()||map.published.as_ref()!=Some(&oid)||map.commits.get(&head)!=Some(&oid)||
        ref_target(&config.local_destination,&format!("refs/heads/{}",config.local_bookmark))?.as_ref()!=Some(&oid){
        return Ok(Readiness::Inert("local_pending"));
    }
    Ok(Readiness::Ready(Live{binding:owner,config,local_generation:local.generation,remote_generation:remote.generation,head,oid}))
}
fn now_ms()->Result<u64>{Ok(u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?)}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Receipt{
    id:String,binding:RootBinding,config:RemoteConfig,local_generation:u64,remote_generation:u64,head:String,target:String,
    expected:Option<String>,previous_known:bool,state:String,attempts:u32,retry_at_ms:Option<u64>,reason:Option<String>,
    #[serde(default)] hook_verified:bool,
    #[serde(default)] reconciled_from:Option<String>,
}
impl Receipt{
    fn identity(&self)->Result<String>{
        let v=serde_json::to_vec(&(&self.binding,&self.config,self.local_generation,self.remote_generation,&self.head,&self.target,&self.expected,self.previous_known))?;
        Ok(hash_hex(&v))
    }
    fn new(live:&Live,known:bool,expected:Option<String>,state:&str,attempts:u32)->Result<Self>{
        let mut r=Self{id:String::new(),binding:live.binding.clone(),config:live.config.clone(),local_generation:live.local_generation,
            remote_generation:live.remote_generation,head:live.head.clone(),target:live.oid.clone(),expected,previous_known:known,
            state:state.to_owned(),attempts,retry_at_ms:None,reason:None,hook_verified:false,reconciled_from:None};
        r.id=r.identity()?;r.validate()?;Ok(r)
    }
    fn validate(&self)->Result<()>{
        self.config.validate()?;
        Oid::parse(&self.target)?;if let Some(old)=&self.expected{Oid::parse(old)?;}
        if !hex_len(&self.head,128)||self.id!=self.identity()?||self.attempts==0||
            !matches!(self.state.as_str(),"pending"|"uncertain"|"retry"|"permanent"|"delivered"|"superseded_uncertain")||
            (!self.previous_known&&self.expected.is_some())||
            (matches!(self.state.as_str(),"pending"|"uncertain"|"delivered"|"superseded_uncertain")&&!self.previous_known)||
            self.reason.as_ref().is_some_and(|r|r.len()>120)||
            (self.hook_verified&&!self.previous_known)||self.reconciled_from.as_ref().is_some_and(|id|!hex_len(id,128)){
            return Err(invalid("invalid remote receipt").into());
        }
        if self.retry_at_ms.is_some()&&!matches!(self.state.as_str(),"retry"|"uncertain"){return Err(invalid("invalid remote retry receipt").into());}
        Ok(())
    }
    fn same_scope(&self,live:&Live)->bool{self.binding==live.binding&&self.config==live.config}
    fn same_target(&self,live:&Live)->bool{self.same_scope(live)&&self.local_generation==live.local_generation&&self.remote_generation==live.remote_generation&&self.head==live.head&&self.target==live.oid}
    fn possible_effect(&self)->bool{matches!(self.state.as_str(),"pending"|"uncertain"|"superseded_uncertain")}
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal{schema:u32,active:Option<Receipt>,retired_uncertain:Vec<Receipt>}
impl Default for Journal{fn default()->Self{Self{schema:1,active:None,retired_uncertain:Vec::new()}}}
fn journal_at(repo:&Path)->Result<Journal>{
    let j=read_json::<Journal>(&repo.join(REMOTE_JOURNAL))?.unwrap_or_default();
    if j.schema!=1||j.retired_uncertain.len()>MAX_RETIRED{return Err(invalid("invalid remote receipt journal").into());}
    if let Some(r)=&j.active{r.validate()?;}
    for r in &j.retired_uncertain{r.validate()?;if r.state!="superseded_uncertain"{return Err(invalid("invalid retired remote receipt").into());}}
    Ok(j)
}
fn save_journal(repo:&Path,j:&Journal)->Result<()>{
    if j.retired_uncertain.len()>MAX_RETIRED{return Err(invalid("retired uncertain transport bound reached").into());}
    if let Some(r)=&j.active{r.validate()?;}
    durable_json(&repo.join(REMOTE_JOURNAL),j)
}
pub(crate) fn outbox(repo:&Path)->Result<serde_json::Value>{
    let status=status(repo)?;let journal=journal_at(repo)?;
    // Status only; raw helper output, passwords and credentials are never in
    // these types. Old uncertain receipts are not executable authorizations.
    Ok(serde_json::json!({"policy":status,"journal":journal}))
}
#[derive(Debug,Serialize)]
pub(crate) struct Outcome{
    state:String,generation:Option<u64>,target:Option<String>,expected:Option<String>,reason:Option<String>,retry_at_ms:Option<u64>,hook_verified:bool,
}
fn outcome(state:&str,r:Option<&Receipt>)->Outcome{
    Outcome{state:state.to_owned(),generation:r.map(|r|r.remote_generation),target:r.map(|r|r.target.clone()),
        expected:r.and_then(|r|r.expected.clone()),reason:r.and_then(|r|r.reason.clone()),retry_at_ms:r.and_then(|r|r.retry_at_ms),hook_verified:r.is_some_and(|r|r.hook_verified)}
}
fn failure(repo:&Path,j:&mut Journal,mut r:Receipt,state:&str,reason:&str)->Result<Outcome>{
    r.state=state.to_owned();r.reason=Some(reason.to_owned());
    r.retry_at_ms=if matches!(state,"retry"|"uncertain"){
        Some(now_ms()?.saturating_add(1000u64.saturating_mul(1u64<<r.attempts.saturating_sub(1).min(6)).min(60_000)))
    }else{None};
    let out=outcome(state,Some(&r));j.active=Some(r);save_journal(repo,j)?;Ok(out)
}
fn delivered(repo:&Path,j:&mut Journal,mut r:Receipt)->Result<Outcome>{
    r.state="delivered".into();r.reason=None;r.retry_at_ms=None;
    let out=outcome("delivered",Some(&r));j.active=Some(r);save_journal(repo,j)?;Ok(out)
}
fn own_marker(path:&Path,binding:&RootBinding)->Result<()>{
    if !fs::symlink_metadata(path)?.is_dir()||read_json::<RootBinding>(&path.join(OWNER))?.as_ref()!=Some(binding){
        return Err(invalid("unknown transport scratch; never adopt or remove").into());
    }
    Ok(())
}
fn private_dir(path:&Path)->io::Result<()>{let mut b=fs::DirBuilder::new();b.mode(0o700);b.create(path)}
struct Scratch{active:PathBuf,_guard:File}
impl Drop for Scratch{fn drop(&mut self){let _=fs::remove_dir_all(&self.active);let _=self._guard.unlock();}}
impl Scratch{
    fn acquire(repo:&Path,binding:&RootBinding)->Result<Self>{
        crate::pack_pin::require_local_fs(repo)?;
        let root=repo.join(REMOTE_SCRATCH);
        match private_dir(&root){Ok(())=>durable_json(&root.join(OWNER),binding)?,Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{},Err(e)=>return Err(e.into())}
        own_marker(&root,binding)?;
        let lock_path=root.join("lease");
        match fs::symlink_metadata(&lock_path){Ok(m) if !m.is_file()=>return Err(invalid("invalid transport lock").into()),Ok(_)=>{},Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.into())}
        let guard=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lock_path)?;
        guard.try_lock().map_err(|_|io::Error::new(io::ErrorKind::WouldBlock,"remote worker already active"))?;
        own_marker(&root,binding)?;
        let active=root.join(ACTIVE);
        match fs::symlink_metadata(&active){
            Ok(m) if m.is_dir()=>{
                if fs::read_dir(&active)?.next().is_none(){fs::remove_dir(&active)?;}else{own_marker(&active,binding)?;fs::remove_dir_all(&active)?;}
            }
            Ok(_)=>return Err(invalid("invalid transport active scratch").into()),
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.into())
        }
        private_dir(&active)?;let scratch=Self{active,_guard:guard};durable_json(&scratch.active.join(OWNER),binding)?;Ok(scratch)
    }
    fn prepare_stage(&self,live:&Live)->Result<PathBuf>{
        let stage=self.active.join("stage.git");
        let mut c=isolated_git();c.args(["-c","core.hooksPath=/dev/null","init","--bare","--object-format=sha1","--template="]).arg(&stage);
        checked(c)?;
        let alternate=live.config.local_destination.join("objects");
        let text=alternate.to_str().ok_or_else(||invalid("invalid local mirror alternate"))?;
        if text.len()>4096||text.contains(['\n','\r','\0']){return Err(invalid("unsafe local mirror alternate path").into());}
        let mut f=OpenOptions::new().create_new(true).write(true).open(stage.join("objects/info/alternates"))?;
        f.write_all(text.as_bytes())?;f.write_all(b"\n")?;f.sync_all()?;
        Ok(stage)
    }
    fn hook(&self,target:&str,reference:&str,expected:Option<&str>)->Result<PathBuf>{
        Oid::parse(target)?;exact_ref(reference)?;if let Some(e)=expected{Oid::parse(e)?;}
        let dir=self.active.join("trusted-hooks");private_dir(&dir)?;
        let hook=dir.join("pre-push");
        // Arguments embedded here are validated lowercase SHA-1 and restricted
        // ref characters. No endpoint, helper or remote output in shell code.
        let expected=expected.unwrap_or(ZERO);
        let contents=format!(r#"#!/bin/sh
set -eu
reject() {{ printf 'rejected\n' > "${{0%/*}}/rejected"; exit 94; }}
IFS=' ' read -r local_ref local_oid remote_ref remote_oid extra || reject
[ -z "${{extra:-}}" ] || reject
[ "$local_oid" = '{target}' ] && [ "$remote_ref" = '{reference}' ] && [ "$remote_oid" = '{expected}' ] || reject
if IFS= read -r extra; then reject; fi
printf '%s %s %s\n' "$local_oid" "$remote_ref" "$remote_oid" > "${{0%/*}}/approved" || reject
exit 0
"#);
        let mut f=OpenOptions::new().create_new(true).write(true).open(&hook)?;
        f.write_all(contents.as_bytes())?;f.set_permissions(fs::Permissions::from_mode(0o700))?;f.sync_all()?;
        Ok(dir)
    }
}

// Transport is scoped to a private bare stage, never the actual mirror's
// arbitrary Git config or remotes. The stage has no url.* rewrites, no
// remote helpers, no promisor and only the one controlled local alternate.
fn command(stage:&Path,endpoint:&Endpoint,hooks:Option<&Path>)->Command{
    let mut c=isolated_git();
    c.env("GIT_TERMINAL_PROMPT","0").env("GIT_ASKPASS","/bin/false").env("SSH_ASKPASS","/bin/false")
        .env("GIT_SSH_VARIANT","ssh");
    c.args(["-c","protocol.allow=never","-c",&format!("protocol.{}.allow=always",endpoint.protocol()),
        "-c","credential.helper=","-c","credential.useHttpPath=true","-c","http.followRedirects=false",
        "-c","http.sslVerify=true","-c","http.lowSpeedLimit=1","-c","http.lowSpeedTime=30",
        "-c","push.followTags=false","-c","push.default=nothing","-c","push.gpgSign=false","-c","core.askPass=/bin/false"]);
    if let Some(hooks)=hooks{c.arg("-c").arg(format!("core.hooksPath={}",hooks.display()));}
    else{c.args(["-c","core.hooksPath=/dev/null"]);}
    match endpoint{
        Endpoint::Https{url,helper:Some(h)}=>{
            c.arg("-c").arg(format!("credential.{url}.helper={}",h.path.display()));
        }
        Endpoint::Ssh{..}=>{
            c.env("GIT_SSH_COMMAND","ssh -F /dev/null -oBatchMode=yes -oStrictHostKeyChecking=yes -oPasswordAuthentication=no -oKbdInteractiveAuthentication=no -oIdentityFile=none -oIdentitiesOnly=no -oProxyCommand=none -oProxyJump=none -oConnectTimeout=15");
        }
        _=>{}
    }
    c.args(["--no-replace-objects","--git-dir"]).arg(stage);
    c
}
fn nonblocking(fd:RawFd)->io::Result<()>{
    // SAFETY: fd belongs to a live child output pipe; fcntl with these
    // commands takes the documented flag and integer arguments.
    let flags=unsafe{libc::fcntl(fd,libc::F_GETFL)};
    if flags<0{return Err(io::Error::last_os_error());}
    if unsafe{libc::fcntl(fd,libc::F_SETFL,flags|libc::O_NONBLOCK)}<0{return Err(io::Error::last_os_error());}
    Ok(())
}
fn pump(reader:&mut impl Read,data:&mut Vec<u8>,overflow:&mut bool)->io::Result<bool>{
    let mut buffer=[0u8;4096];
    // Bound work per poll as well as retained capture, so hostile output
    // cannot prevent timeout or authorization cancellation checks.
    for _ in 0..16{
        match reader.read(&mut buffer){
            Ok(0)=>return Ok(true),
            Ok(n)=>{
                let keep=n.min(MAX_CAPTURE.saturating_sub(data.len()));
                data.extend_from_slice(&buffer[..keep]);
                if keep!=n{*overflow=true;}
            }
            Err(e) if e.kind()==io::ErrorKind::WouldBlock=>return Ok(false),
            Err(e) if e.kind()==io::ErrorKind::Interrupted=>{},
            Err(e)=>return Err(e),
        }
    }
    Ok(false)
}
struct TransportOutput{success:bool,stdout:Vec<u8>,stderr:Vec<u8>,overflow:bool,cancelled:bool,timed_out:bool}
struct TransportChild(std::process::Child);
impl TransportChild{
    fn terminate(&mut self){
        // SAFETY: spawned own process group, PID is positive child group ID.
        let pid=self.0.id() as i32;if pid>0{unsafe{libc::kill(-pid,libc::SIGKILL);}}
        let _=self.0.kill();let _=self.0.wait();
    }
}
impl Drop for TransportChild{
    fn drop(&mut self){if matches!(self.0.try_wait(),Ok(None)){self.terminate();}}
}
fn wait_transport(repo:&Path,live:&Live,mut child:TransportChild,timeout:Duration)->Result<TransportOutput>{
    let mut stdout=child.0.stdout.take().ok_or_else(||invalid("missing transport stdout"))?;
    let mut stderr=child.0.stderr.take().ok_or_else(||invalid("missing transport stderr"))?;
    nonblocking(stdout.as_raw_fd())?;nonblocking(stderr.as_raw_fd())?;
    let mut out=Vec::new();let mut err=Vec::new();let mut overflow=false;
    let start=Instant::now();let mut cancelled=false;let mut timed_out=false;
    let status=loop{
        let _=pump(&mut stdout,&mut out,&mut overflow)?;
        let _=pump(&mut stderr,&mut err,&mut overflow)?;
        if let Some(status)=child.0.try_wait()?{break Some(status);}
        if !scope_current(repo,live).unwrap_or(false){cancelled=true;child.terminate();break None;}
        if start.elapsed()>=timeout{timed_out=true;child.terminate();break None;}
        std::thread::sleep(Duration::from_millis(50));
    };
    // Last bounded drain, no blocking on helper descendants retaining a pipe.
    for _ in 0..8{
        let a=pump(&mut stdout,&mut out,&mut overflow)?;
        let b=pump(&mut stderr,&mut err,&mut overflow)?;
        if a&&b{break;}
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(TransportOutput{success:status.is_some_and(|s|s.success()),stdout:out,stderr:err,overflow,cancelled,timed_out})
}
enum Ran{Output(TransportOutput),Stale}
async fn run_fenced(repo:&Path,live:&Live,mut c:Command,exact_tip:bool,pending:Option<&Journal>,timeout:Duration)->Result<Ran>{
    let guard=lock(repo)?;
    if !scope_current(repo,live)?{return Ok(Ran::Stale);}
    if exact_tip{
        match current(repo).await?{Readiness::Ready(now) if &now==live=>{},_=>return Ok(Ran::Stale)}
    }
    live.config.endpoint.live_check(&live.binding.path,&live.config.local_destination)?;
    // Durable pending receipt first. The child start is linearized under
    // policy lock, no lock is held during network IO. Never force/send from a
    // stale generation. An in-flight effect may already have been accepted.
    if let Some(j)=pending{save_journal(repo,j)?;}
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let child=TransportChild(c.spawn()?);drop(guard);
    Ok(Ran::Output(wait_transport(repo,live,child,timeout)?))
}
fn preflight_command(stage:&Path,config:&RemoteConfig)->Command{
    let mut c=command(stage,&config.endpoint,None);
    c.args(["ls-remote","--refs","--",&config.endpoint.url(),&config.reference]);c
}
fn push_command(stage:&Path,config:&RemoteConfig,hooks:&Path,target:&str)->Command{
    let mut c=command(stage,&config.endpoint,Some(hooks));
    let spec=format!("{target}:{}",config.reference);
    // NORMAL push, exact single refspec; neither force-with-lease nor force,
    // mirror, tag following, deletes, submodule recursion or remote name.
    c.args(["push","--porcelain","--no-follow-tags","--no-signed","--recurse-submodules=no","--",&config.endpoint.url(),&spec]);c
}
fn parse_ref(stdout:&[u8],reference:&str)->Result<Option<String>>{
    let text=std::str::from_utf8(stdout).map_err(|_|invalid("invalid remote ref response"))?;
    let mut actual=None;
    for line in text.lines(){
        let mut fields=line.split('\t');
        let oid=fields.next().ok_or_else(||invalid("invalid remote ref record"))?;
        let name=fields.next().ok_or_else(||invalid("invalid remote ref record"))?;
        if fields.next().is_some()||name!=reference||actual.is_some(){return Err(invalid("unexpected/duplicate remote ref response").into());}
        actual=Some(Oid::parse(oid)?.as_str().to_owned());
    }
    Ok(actual)
}
fn permanent_reason(out:&TransportOutput)->Option<&'static str>{
    // Classification only; do not return/log captured server/helper output.
    let mut text=String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
    text.push_str(&String::from_utf8_lossy(&out.stdout).to_ascii_lowercase());
    if ["gh001","large files detected","file size limit","exceeds the file","maximum allowed size","pack exceeds","too large"].iter().any(|s|text.contains(s)){
        Some("remote_size_limit")
    }else if ["authentication failed","permission denied (publickey","could not read username","terminal prompts disabled","access denied","http 401","http 403","returned error: 401","returned error: 403","host key verification failed"].iter().any(|s|text.contains(s)){
        Some("remote_auth_or_host_policy")
    }else if ["non-fast-forward","fetch first","stale info","protected branch","pre-receive hook declined","remote rejected"].iter().any(|s|text.contains(s)){
        Some("remote_ref_or_server_policy")
    }else{None}
}
enum RemoteRead{Actual(Option<String>),Stale,Failed(&'static str,bool)}
async fn probe(repo:&Path,live:&Live,stage:&Path,exact_tip:bool,timeout:Duration)->Result<RemoteRead>{
    match run_fenced(repo,live,preflight_command(stage,&live.config),exact_tip,None,timeout).await?{
        Ran::Stale=>Ok(RemoteRead::Stale),
        Ran::Output(out) if out.cancelled=>Ok(RemoteRead::Stale),
        Ran::Output(out) if !out.success||out.overflow||out.timed_out=>{
            let permanent=if out.overflow||out.timed_out{None}else{permanent_reason(&out)};
            Ok(RemoteRead::Failed(permanent.unwrap_or("remote_probe_unavailable"),permanent.is_some()))
        }
        Ran::Output(out)=>match parse_ref(&out.stdout,&live.config.reference){
            Ok(oid)=>Ok(RemoteRead::Actual(oid)),Err(_)=>Ok(RemoteRead::Failed("invalid_remote_ref_response",true))
        }
    }
}
fn hook_verified(hooks:&Path,target:&str,reference:&str,expected:Option<&str>)->bool{
    let path=hooks.join("approved");
    let expected=format!("{target} {reference} {}\n",expected.unwrap_or(ZERO));
    match fs::symlink_metadata(&path){
        Ok(m) if m.is_file()&&m.len()==expected.len() as u64=>fs::read(&path).is_ok_and(|v|v==expected.as_bytes()),
        _=>false
    }
}
fn fast_forward(stage:&Path,old:Option<&str>,target:&str)->Result<bool>{
    let Some(old)=old else{return Ok(true);};
    // A missing remote object is divergence, not a request to fetch or
    // force-update it. Never read any unselected remote object.
    if old==target{return Ok(true);}
    Oid::parse(old)?;Oid::parse(target)?;
    let mut c=git(stage);c.args(["merge-base","--is-ancestor",old,target]).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(c.status()?.success())
}

pub(crate) async fn run_once(repo:&Path,timeout_secs:u64,force_retry:bool)->Result<Outcome>{
    if !(1..=300).contains(&timeout_secs){return Err(invalid("remote timeout outside 1..300 seconds").into());}
    let timeout=Duration::from_secs(timeout_secs);
    let live=match current(repo).await?{Readiness::Inert(state)=>return Ok(outcome(state,None)),Readiness::Ready(live)=>live};
    let scratch=match Scratch::acquire(repo,&live.binding){
        Ok(s)=>s,
        Err(e) if e.downcast_ref::<io::Error>().is_some_and(|io|io.kind()==io::ErrorKind::WouldBlock)=>return Ok(outcome("busy",None)),
        Err(e)=>return Err(e),
    };
    let mut journal=journal_at(repo)?;
    if journal.active.as_ref().is_some_and(|r|!r.same_scope(&live)){
        if let Some(mut old)=journal.active.take(){
            if old.possible_effect(){
                if journal.retired_uncertain.len()>=MAX_RETIRED{return Err(invalid("too many unresolved superseded remote receipts; explicit review required").into());}
                old.state="superseded_uncertain".into();old.retry_at_ms=None;old.reason=Some("superseded_without_remote_query".into());
                journal.retired_uncertain.push(old);
            }
        }
        save_journal(repo,&journal)?;
    }
    let previous=journal.active.clone();
    if let Some(r)=&previous{
        if r.same_target(&live)&&r.state=="delivered"{return Ok(outcome("delivered",Some(r)));}
        if !force_retry&&(r.same_target(&live)||r.possible_effect()){
            if r.state=="permanent"{return Ok(outcome("permanent",Some(r)));}
            if r.state=="uncertain"&&r.retry_at_ms.is_none(){return Ok(outcome("uncertain",Some(r)));}
            if r.retry_at_ms.is_some_and(|at|now_ms().is_ok_and(|now|now<at)){return Ok(outcome("retry_wait",Some(r)));}
        }
    }
    let attempts=previous.as_ref().filter(|r|r.same_target(&live)).map_or(1,|r|r.attempts.saturating_add(1));
    if live.config.endpoint.live_check(&live.binding.path,&live.config.local_destination).is_err(){
        if let Some(mut old)=previous.clone().filter(|r|r.possible_effect()){
            old.state="uncertain".into();old.reason=Some("remote_configuration_unavailable_pending_reconcile".into());old.retry_at_ms=None;
            let out=outcome("uncertain",Some(&old));journal.active=Some(old);save_journal(repo,&journal)?;return Ok(out);
        }
        let r=Receipt::new(&live,false,None,"permanent",attempts)?;
        return failure(repo,&mut journal,r,"permanent","remote_configuration_unavailable");
    }
    let stage=scratch.prepare_stage(&live)?;
    // A pending/retrying old receipt never authorizes another target. Probe
    // only the currently configured scope, reconcile old uncertainty, and
    // then coalesce to the current local published OID.
    let probed=probe(repo,&live,&stage,true,timeout).await.unwrap_or(RemoteRead::Failed("remote_probe_unavailable",false));
    let actual=match probed{
        RemoteRead::Stale=>return Ok(outcome("superseded",previous.as_ref())),
        RemoteRead::Actual(actual)=>actual,
        RemoteRead::Failed(reason,permanent)=>{
            if let Some(mut old)=previous.clone().filter(|r|r.possible_effect()){
                old.attempts=old.attempts.saturating_add(1);
                if permanent{
                    old.state="uncertain".into();old.reason=Some("remote_reconcile_blocked".into());old.retry_at_ms=None;
                    let out=outcome("uncertain",Some(&old));journal.active=Some(old);save_journal(repo,&journal)?;return Ok(out);
                }
                return failure(repo,&mut journal,old,"uncertain",reason);
            }
            let r=Receipt::new(&live,false,None,if permanent{"permanent"}else{"retry"},attempts)?;
            return failure(repo,&mut journal,r,if permanent{"permanent"}else{"retry"},reason);
        }
    };
    if let Some(old)=previous.as_ref().filter(|r|r.possible_effect()){
        if actual.as_deref()==Some(old.target.as_str()){
            // The earlier effect may have succeeded even if the process died
            // before receipt. Observed desired SHA, not a claim about who sent.
            if old.same_target(&live){return delivered(repo,&mut journal,old.clone());}
            if old.target==live.oid{
                let mut reconciled=Receipt::new(&live,true,old.expected.clone(),"delivered",attempts)?;
                reconciled.hook_verified=old.hook_verified;reconciled.reconciled_from=Some(old.id.clone());
                return delivered(repo,&mut journal,reconciled);
            }
            delivered(repo,&mut journal,old.clone())?;
        }else if actual!=old.expected{
            if journal.retired_uncertain.len()>=MAX_RETIRED{return Err(invalid("too many unresolved superseded remote receipts; explicit review required").into());}
            let mut retired=old.clone();retired.state="superseded_uncertain".into();retired.retry_at_ms=None;
            retired.reason=Some("remote_changed_before_reconciliation".into());journal.retired_uncertain.push(retired);
            let r=Receipt::new(&live,true,actual.clone(),"permanent",attempts)?;
            return failure(repo,&mut journal,r,"permanent","remote_changed_during_uncertain_send");
        }
    }
    if actual.as_deref()==Some(live.oid.as_str()){
        let r=Receipt::new(&live,true,actual,"delivered",attempts)?;
        return delivered(repo,&mut journal,r);
    }
    if !fast_forward(&stage,actual.as_deref(),&live.oid)?{
        let r=Receipt::new(&live,true,actual,"permanent",attempts)?;
        return failure(repo,&mut journal,r,"permanent","remote_not_ancestor_of_local_target");
    }
    let mut r=Receipt::new(&live,true,actual,"pending",attempts)?;
    let hooks=scratch.hook(&r.target,&r.config.reference,r.expected.as_deref())?;
    journal.active=Some(r.clone());
    let sent=run_fenced(repo,&live,push_command(&stage,&live.config,&hooks,&r.target),true,Some(&journal),timeout).await;
    let result=match sent{
        Ok(Ran::Stale)=>return Ok(outcome("superseded",previous.as_ref())),
        Err(_)=>{
            // Pending may already be durable before spawn failure. Do not
            // guess whether any transport effect took place.
            return failure(repo,&mut journal,r,"uncertain","remote_send_outcome_unknown");
        }
        Ok(Ran::Output(out))=>out,
    };
    let proven=hook_verified(&hooks,&r.target,&r.config.reference,r.expected.as_deref());
    if proven{r.hook_verified=true;journal.active=Some(r.clone());save_journal(repo,&journal)?;}
    if result.cancelled||!scope_current(repo,&live).unwrap_or(false){
        // Do not query a now-disabled, reconfigured or relocated endpoint.
        // Server may have accepted an in-flight update before cancellation.
        return failure(repo,&mut journal,r,"uncertain","policy_changed_during_send");
    }
    let verified=probe(repo,&live,&stage,false,timeout).await.unwrap_or(RemoteRead::Failed("remote_verify_unavailable",false));
    match verified{
        RemoteRead::Stale=>failure(repo,&mut journal,r,"uncertain","policy_changed_before_verification"),
        RemoteRead::Failed(_,true)=>{
            let mut blocked=r;blocked.state="uncertain".into();blocked.reason=Some("remote_reconcile_blocked".into());blocked.retry_at_ms=None;
            let out=outcome("uncertain",Some(&blocked));journal.active=Some(blocked);save_journal(repo,&journal)?;Ok(out)
        }
        RemoteRead::Failed(reason,false)=>failure(repo,&mut journal,r,"uncertain",reason),
        RemoteRead::Actual(actual)=>{
            if actual.as_deref()==Some(r.target.as_str()){
                if !proven{return failure(repo,&mut journal,r,"permanent","remote_target_observed_without_verified_pre_push_guard");}
                return delivered(repo,&mut journal,r);
            }
            if actual!=r.expected{return failure(repo,&mut journal,r,"permanent","remote_previous_ref_changed");}
            if !proven{
                // Known-old ref, no accepted effect. A transient failure can
                // prevent negotiation/hook entirely; a successful command
                // without required hook evidence or explicit rejection is
                // permanent, never claim it sent.
                if let Some(reason)=permanent_reason(&result){return failure(repo,&mut journal,r,"permanent",reason);}
                if result.success||hooks.join("rejected").is_file(){
                    return failure(repo,&mut journal,r,"permanent","remote_pre_push_guard_not_verified");
                }
                return failure(repo,&mut journal,r,"retry","remote_send_before_guard_unavailable");
            }
            if let Some(reason)=permanent_reason(&result){return failure(repo,&mut journal,r,"permanent",reason);}
            failure(repo,&mut journal,r,"retry","remote_update_not_observed")
        }
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn canonical_endpoint_rejects_embedded_credentials_and_helpers(){
        assert_eq!(canonical_url("https://GitHub.COM:443/o/r.git").unwrap(),("https://github.com/o/r.git".into(),"https"));
        assert_eq!(canonical_url("ssh://git@EXAMPLE.org:22/group/repo.git").unwrap(),("ssh://git@example.org/group/repo.git".into(),"ssh"));
        assert_eq!(canonical_url("https://127.0.0.1:443/a.git").unwrap(),("https://127.0.0.1/a.git".into(),"https"));
        for u in ["https://127.1/a","https://127.0.0.01/a","https://0x7f000001/a","ssh://git@0x7f.0.0.1/a","https://user:pass@github.com/o/r.git","ssh://git:pass@host/r.git","https://host/a%2fb","https://host/a?token=x","https://host/a#b","https://host/a/../b","https://host//b","https://host:0/a","file:///tmp/x","ext::helper","git@host:r","http://host/r"]{
            assert!(canonical_url(u).is_err(),"{u}");
        }
        assert!(exact_ref("refs/tags/x").is_err());assert!(exact_ref("refs/heads/main").is_ok());
    }
    #[test]
    fn remote_ref_response_rejects_ambiguous_or_nonmatching(){
        let oid="1111111111111111111111111111111111111111";
        let line=format!("{oid}\trefs/heads/main\n");
        assert_eq!(parse_ref(line.as_bytes(),"refs/heads/main").unwrap(),Some(oid.into()));
        assert_eq!(parse_ref(b"","refs/heads/main").unwrap(),None);
        assert!(parse_ref(line.as_bytes(),"refs/heads/other").is_err());
        assert!(parse_ref(format!("{line}{line}").as_bytes(),"refs/heads/main").is_err());
    }
    #[test]
    fn refuses_unknown_remote_policy_schema(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join(REMOTE_POLICY);
        let mut p=RemotePolicy::default();
        durable_json(&path,&p).unwrap();assert!(load_remote(temp.path()).is_ok());
        p.schema=2;durable_json(&path,&p).unwrap();let before=fs::read(&path).unwrap();
        let error=load_remote(temp.path()).unwrap_err().to_string();
        assert!(error.contains("invalid remote mirror policy"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),before);
    }
    #[test]
    fn refuses_unknown_remote_journal_schema(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join(REMOTE_JOURNAL);
        let mut j=Journal::default();
        durable_json(&path,&j).unwrap();assert!(journal_at(temp.path()).is_ok());
        j.schema=2;durable_json(&path,&j).unwrap();let before=fs::read(&path).unwrap();
        let error=journal_at(temp.path()).unwrap_err().to_string();
        assert!(error.contains("invalid remote receipt journal"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),before);
    }
    #[test]
    fn refuses_unknown_transport_scratch(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join(OWNER);
        let binding=root_binding(temp.path()).unwrap();
        durable_json(&path,&binding).unwrap();assert!(own_marker(temp.path(),&binding).is_ok());
        let mut other=binding.clone();other.inode=other.inode.map(|n|n.wrapping_add(1));
        let mut extra=serde_json::to_value(&binding).unwrap();extra["schema"]=serde_json::json!(2);
        for (value,text) in [(serde_json::to_value(&other).unwrap(),"unknown transport scratch"),(extra,"unknown field `schema`")]{
            durable_json(&path,&value).unwrap();let before=fs::read(&path).unwrap();
            let error=own_marker(temp.path(),&binding).unwrap_err().to_string();
            assert!(error.contains(text),"{error}");
            assert_eq!(fs::read(&path).unwrap(),before);
        }
    }
    #[test]
    fn transport_output_is_bounded_and_read_errors_are_kept(){
        // Interrupted once, then output without an end.
        struct Endless(bool);
        impl Read for Endless{
            fn read(&mut self,buffer:&mut [u8])->io::Result<usize>{
                if !std::mem::replace(&mut self.0,true){return Err(io::ErrorKind::Interrupted.into());}
                buffer.fill(b'x');Ok(buffer.len())
            }
        }
        struct Broken;
        impl Read for Broken{fn read(&mut self,_:&mut [u8])->io::Result<usize>{Err(io::ErrorKind::BrokenPipe.into())}}
        let mut reader=Endless(false);let mut data=Vec::new();let mut overflow=false;
        // Each call ends, so that the caller can check its time limit.
        assert!(!pump(&mut reader,&mut data,&mut overflow).unwrap());
        assert!(!data.is_empty()&&!overflow);
        assert!(!pump(&mut reader,&mut data,&mut overflow).unwrap());
        assert_eq!((data.len(),overflow),(MAX_CAPTURE,true));
        let error=pump(&mut Broken,&mut data,&mut overflow).unwrap_err();
        assert_eq!(error.kind(),io::ErrorKind::BrokenPipe);
        assert!(pump(&mut io::empty(),&mut data,&mut overflow).unwrap());
    }
}
