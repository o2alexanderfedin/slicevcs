//! Explicit single-host content pooling for mutually trusted repositories.
//! No raw-object isolation, hostile-process protection, or GC semantics are
//! implied by this layout. Ordinary pooled backends take an exclusive lease;
//! only explicitly immutable pooled views use shared admission.
use std::{fs, io::{self, Read, Write}, path::{Path, PathBuf}};
use serde::{Deserialize, Serialize};

pub const LINK: &str = "slicevcs-pool-link";
const MARKER: &str = "slicevcs-pool";
const CHUNKS: &str = "slice-chunks";
const MEMBERS: &str = "members";
const LOCK: &str = "lease";
const LIMIT: u64 = 16384;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PoolMarker { version: u32, domain: String, id: String }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Link { version: u32, pool_id: String, repo_id: String, pool: PathBuf, store: PathBuf }

fn invalid(why: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why.into()) }
fn directory(path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_dir() { return Err(invalid(format!("not a real directory: {}",path.display()))); }
    Ok(())
}
fn file(path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_file() { return Err(invalid(format!("not a regular file: {}",path.display()))); }
    Ok(())
}
fn id_ok(id: &str) -> bool { id.len()==64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }
fn new_id() -> io::Result<String> {
    #[cfg(unix)] {
        let mut bytes=[0_u8;32];
        fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }
    #[cfg(not(unix))]
    { Err(io::Error::new(io::ErrorKind::Unsupported,"pooled repositories currently require a Unix host")) }
}
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    file(path)?;
    let mut data=Vec::new();
    fs::File::open(path)?.take(LIMIT+1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT { return Err(invalid("oversized pool metadata")); }
    serde_json::from_slice(&data).map_err(|e| invalid(e.to_string()))
}
fn publish<T: Serialize>(at: &Path, name: &str, value: &T) -> io::Result<()> {
    let data=serde_json::to_vec(value).map_err(|e| invalid(e.to_string()))?;
    if data.len() as u64 > LIMIT { return Err(invalid("oversized pool metadata")); }
    let mut f=tempfile::NamedTempFile::new_in(at)?;
    f.write_all(&data)?;
    f.as_file().sync_all()?;
    f.persist_noclobber(at.join(name)).map_err(|e| e.error)?;
    sync_dir(at)
}
fn sync_dir(at: &Path) -> io::Result<()> { fs::File::open(at)?.sync_all() }
fn absent(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind()==io::ErrorKind::NotFound => Ok(()),
        Err(e)=>Err(e), Ok(_)=>Err(invalid("unexpected local content directory in pooled repository")),
    }
}
fn read_pool(path: &Path) -> io::Result<PoolMarker> {
    directory(path)?;
    let m: PoolMarker=read_json(&path.join(MARKER))?;
    if m.version!=1 || m.domain!="trusted-local" || !id_ok(&m.id) {return Err(invalid("unsupported pool marker"));}
    directory(&path.join(CHUNKS))?;
    directory(&path.join(MEMBERS))?;
    file(&path.join(LOCK))?;
    Ok(m)
}
#[derive(Clone,Copy)]
enum Admission { Exclusive, Immutable }
fn lease(path: &Path, admission: Admission) -> io::Result<fs::File> {
    file(&path.join(LOCK))?;
    let f=fs::OpenOptions::new().read(true).write(true).open(path.join(LOCK))?;
    // Never queue indefinitely on another mount or command. A later retry
    // opens a new writer and sees all previously synced chunks.
    match admission {
        Admission::Exclusive=>f.try_lock(),
        Admission::Immutable=>f.try_lock_shared(),
    }.map_err(|e| io::Error::other(format!("pool busy or lease unavailable; retry after the conflicting command exits: {e:?}")))?;
    Ok(f)
}
pub struct OpenPool { pub chunks: PathBuf, pub guard: fs::File }
pub fn create(path: &Path) -> io::Result<()> {
    // Existing even-empty destinations are rejected. An interrupted bootstrap
    // leaves no published marker and is not reused implicitly.
    let id=new_id()?;
    let mut dir=fs::DirBuilder::new();
    #[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;dir.mode(0o700);}
    dir.create(path)?;
    let path=path.canonicalize()?;
    fs::create_dir(path.join(MEMBERS))?;
    fs::OpenOptions::new().create_new(true).write(true).open(path.join(LOCK))?.sync_all()?;
    {
        let chunks=chunk_store::ChunkStore::open(&path.join(CHUNKS),chunk_store::Options::default()).map_err(io::Error::other)?;
        chunks.sync().map_err(io::Error::other)?;
    }
    sync_dir(&path.join(CHUNKS))?;
    sync_dir(&path.join(MEMBERS))?;
    publish(&path,MARKER,&PoolMarker{version:1,domain:"trusted-local".into(),id})?;
    sync_dir(path.parent().ok_or_else(||invalid("pool has no parent"))?)
}
fn workspace_root(store: &Path) -> io::Result<&Path> {
    let repo=store.parent().ok_or_else(||invalid("missing repository directory"))?;
    let jj=repo.parent().ok_or_else(||invalid("missing workspace metadata"))?;
    if store.file_name()!=Some(std::ffi::OsStr::new("store")) || repo.file_name()!=Some(std::ffi::OsStr::new("repo")) || jj.file_name()!=Some(std::ffi::OsStr::new(".jj")) {
        return Err(invalid("pooled store must be in a native .jj/repo/store"));
    }
    jj.parent().ok_or_else(||invalid("missing workspace path"))
}
fn check_layout(pool: &Path, store: &Path) -> io::Result<()> {
    let ws=workspace_root(store)?;
    if pool.starts_with(ws) || ws.starts_with(pool) { return Err(invalid("pool and repository workspace must be disjoint")); }
    Ok(())
}
// Preflight avoids creating a .jj tree if the pool is missing or nested in the workspace.
pub fn preflight(path: &Path, workspace: &Path) -> io::Result<PathBuf> {
    directory(path)?;
    let pool=path.canonicalize()?;
    let ws=workspace.canonicalize()?;
    if pool.starts_with(&ws) || ws.starts_with(&pool) { return Err(invalid("pool and repository workspace must be disjoint")); }
    read_pool(&pool)?;
    drop(lease(&pool,Admission::Exclusive)?);
    Ok(pool)
}
pub fn attach(path: &Path, store: &Path) -> io::Result<OpenPool> {
    directory(path)?;
    directory(store)?;
    let pool=path.canonicalize()?;
    let store=store.canonicalize()?;
    check_layout(&pool,&store)?;
    let marker=read_pool(&pool)?;
    let guard=lease(&pool,Admission::Exclusive)?;
    absent(&store.join(CHUNKS))?;
    let link=Link{version:1,pool_id:marker.id,repo_id:new_id()?,pool:pool.clone(),store:store.clone()};
    // Membership first, repository-local link second, the caller publishes the
    // pooled VCS format marker last. Orphans are retained, never auto-deleted.
    publish(&pool.join(MEMBERS),&link.repo_id,&link)?;
    publish(&store,LINK,&link)?;
    Ok(OpenPool{chunks:pool.join(CHUNKS),guard})
}
pub fn load(store: &Path) -> io::Result<OpenPool> { load_mode(store,Admission::Exclusive) }
pub fn load_readonly(store:&Path)->io::Result<OpenPool> { load_mode(store,Admission::Immutable) }
fn load_mode(store: &Path, admission:Admission) -> io::Result<OpenPool> {
    directory(store)?;
    let actual=store.canonicalize()?;
    let link:Link=read_json(&store.join(LINK))?;
    if link.version!=1 || !id_ok(&link.pool_id) || !id_ok(&link.repo_id) || link.store!=actual || !link.pool.is_absolute() {
        return Err(invalid("invalid or relocated pool member"));
    }
    check_layout(&link.pool,&actual)?;
    absent(&actual.join(CHUNKS))?;
    directory(&link.pool)?;
    if link.pool.canonicalize()?!=link.pool {return Err(invalid("pool has been relocated or redirected"));}
    let m=read_pool(&link.pool)?;
    if m.id!=link.pool_id {return Err(invalid("pool identity changed"));}
    let guard=lease(&link.pool,admission)?;
    let registered:Link=read_json(&link.pool.join(MEMBERS).join(&link.repo_id))?;
    if registered!=link {return Err(invalid("repository member binding mismatch"));}
    let chunks=link.pool.join(CHUNKS);
    if matches!(admission,Admission::Immutable) { validate_engine_readonly(&chunks)?; }
    Ok(OpenPool{chunks,guard})
}


// Read-only source identity for the *independent hardlink pin* only. Pool
// membership/marker are immutable in supported GC-disabled mode; the caller
// revalidates after pin capture. Never use this as an admission substitute
// for direct source-front reads/writes. No pool lease is acquired.
#[cfg(unix)]
pub(crate) fn mirror_pin_source(store:&Path)->io::Result<PathBuf>{
    directory(store)?;
    let actual=store.canonicalize()?;
    let link:Link=read_json(&store.join(LINK))?;
    if link.version!=1||!id_ok(&link.pool_id)||!id_ok(&link.repo_id)||link.store!=actual||!link.pool.is_absolute(){
        return Err(invalid("invalid or relocated pool member"));
    }
    check_layout(&link.pool,&actual)?;absent(&actual.join(CHUNKS))?;
    directory(&link.pool)?;
    if link.pool.canonicalize()?!=link.pool{return Err(invalid("pool relocated or redirected"));}
    if read_pool(&link.pool)?.id!=link.pool_id||
        read_json::<Link>(&link.pool.join(MEMBERS).join(&link.repo_id))?!=link{
        return Err(invalid("pin pool membership changed"));
    }
    let chunks=link.pool.join(CHUNKS);directory(&chunks)?;
    if chunks.canonicalize()?!=chunks{return Err(invalid("pool depot redirected"));}
    Ok(chunks)
}

// The pinned SharedDir constructor creates absent components, and each read
// opens lock-<space> with create=true. Check them *under the pool lease* before
// invoking it, so an incomplete layout is refused rather than silently repaired.
// This is valid against cooperating SliceVCS processes, not hostile host users.
fn validate_engine_readonly(chunks: &Path)->io::Result<()> {
    for component in ["pack","snap","name","lease","gc","branch","moved","temp"] {
        directory(&chunks.join(component))?;
        if component!="temp" { file(&chunks.join(format!("lock-{component}")))?; }
    }
    Ok(())
}


#[cfg(unix)]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct OverlayBinding {
    pub pool:PathBuf, pub store:PathBuf, pub pool_id:String, pub repo_id:String,
}
// Caller must hold an immutable or exclusive pool lease. Recheck membership
// and reject a staging directory in the pool or any registered workspace.
// Never make local staging part of a tracked native workspace.
#[cfg(unix)]
pub(crate) fn overlay_binding(repo:&Path, overlay:&Path)->io::Result<OverlayBinding> {
    let store=repo.join("store").canonicalize()?;
    let link:Link=read_json(&store.join(LINK))?;
    if link.store!=store || !id_ok(&link.pool_id)||!id_ok(&link.repo_id)||link.version!=1 {
        return Err(invalid("invalid pooled overlay binding"));
    }
    if read_pool(&link.pool)?.id!=link.pool_id ||
        read_json::<Link>(&link.pool.join(MEMBERS).join(&link.repo_id))?!=link {
        return Err(invalid("overlay pool membership changed"));
    }
    let disjoint=|p:&Path| -> io::Result<()> {
        if p.starts_with(overlay)||overlay.starts_with(p){return Err(invalid("overlay directory must be disjoint from the pool and all registered workspaces"));}
        Ok(())
    };
    disjoint(&link.pool)?;
    for entry in fs::read_dir(link.pool.join(MEMBERS))? {
        let entry=entry?;
        let member:Link=read_json(&entry.path())?;
        if member.version!=1||member.pool!=link.pool||member.pool_id!=link.pool_id||
            !id_ok(&member.repo_id)||entry.file_name().as_os_str()!=std::ffi::OsStr::new(&member.repo_id) {
            return Err(invalid("invalid registered pool member"));
        }
        disjoint(workspace_root(&member.store)?)?;
    }
    Ok(OverlayBinding{pool:link.pool,store,pool_id:link.pool_id,repo_id:link.repo_id})
}

#[cfg(all(test,unix))]
mod tests {
    use super::*;
    fn store(root:&Path,name:&str)->PathBuf {
        let p=root.join(name).join(".jj/repo/store");fs::create_dir_all(&p).unwrap();p
    }
    #[test]
    fn distinct_members_same_pool_and_busy_lease() {
        let t=tempfile::tempdir().unwrap();let pool=t.path().join("pool");create(&pool).unwrap();
        let a=store(t.path(),"a");let b=store(t.path(),"b");
        let first=attach(&pool,&a).unwrap();
        assert!(attach(&pool,&b).is_err());drop(first);
        let second=attach(&pool,&b).unwrap();drop(second);
        let left:Link=read_json(&a.join(LINK)).unwrap();let right:Link=read_json(&b.join(LINK)).unwrap();
        assert_ne!(left.repo_id,right.repo_id);assert_eq!(left.pool_id,right.pool_id);
        let one=load(&a).unwrap();let path=one.chunks.clone();drop(one);
        let two=load(&b).unwrap();assert_eq!(path,two.chunks);drop(two);
        assert!(!a.join(CHUNKS).exists() && !b.join(CHUNKS).exists());
    }
    #[test]
    fn immutable_admission_excludes_writer_and_allows_other_readers() {
        let t=tempfile::tempdir().unwrap();let pool=t.path().join("pool");create(&pool).unwrap();
        let a=store(t.path(),"a");let b=store(t.path(),"b");
        drop(attach(&pool,&a).unwrap());drop(attach(&pool,&b).unwrap());
        let writer=load(&a).unwrap();
        assert!(load_readonly(&b).is_err());drop(writer);
        let first=load_readonly(&a).unwrap();let second=load_readonly(&b).unwrap();
        let third=load_readonly(&a).unwrap();
        assert!(load(&a).is_err());assert!(load(&b).is_err());
        drop(first);drop(second);assert!(load(&b).is_err());drop(third);
        assert!(load(&b).is_ok());
    }
    #[test]
    fn immutable_open_does_not_repair_missing_engine_lock() {
        let t=tempfile::tempdir().unwrap();let pool=t.path().join("pool");create(&pool).unwrap();
        let a=store(t.path(),"a");drop(attach(&pool,&a).unwrap());
        let lock=pool.join(CHUNKS).join("lock-pack");fs::remove_file(&lock).unwrap();
        assert!(load_readonly(&a).is_err());assert!(!lock.exists());
    }
    #[test]
    fn wrong_store_missing_member_and_pooled_local_directory_fail_closed() {
        let t=tempfile::tempdir().unwrap();let pool=t.path().join("pool");create(&pool).unwrap();
        let a=store(t.path(),"a");let b=store(t.path(),"b");drop(attach(&pool,&a).unwrap());
        fs::copy(a.join(LINK),b.join(LINK)).unwrap();assert!(load(&b).is_err());
        assert!(!b.join(CHUNKS).exists());
        fs::create_dir(a.join(CHUNKS)).unwrap();assert!(load(&a).is_err());fs::remove_dir(a.join(CHUNKS)).unwrap();
        let link:Link=read_json(&a.join(LINK)).unwrap();fs::remove_file(pool.join(MEMBERS).join(link.repo_id)).unwrap();
        assert!(load(&a).is_err());assert!(!a.join(CHUNKS).exists());
    }
    #[test]
    fn symlink_pool_or_registry_refused() {
        let t=tempfile::tempdir().unwrap();let pool=t.path().join("pool");create(&pool).unwrap();
        let a=store(t.path(),"a");drop(attach(&pool,&a).unwrap());
        let link:Link=read_json(&a.join(LINK)).unwrap();let entry=pool.join(MEMBERS).join(&link.repo_id);
        let elsewhere=t.path().join("entry");fs::rename(&entry,&elsewhere).unwrap();std::os::unix::fs::symlink(&elsewhere,&entry).unwrap();
        assert!(load(&a).is_err());
        let alias=t.path().join("alias");std::os::unix::fs::symlink(&pool,&alias).unwrap();
        assert!(preflight(&alias,&t.path().join("a")).is_err());
    }
}
