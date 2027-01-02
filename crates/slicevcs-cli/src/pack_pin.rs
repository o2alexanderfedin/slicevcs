//! A conservative local-only pack pin for current GC-disabled native modes.
//! The pinned SliceFS SharedPacks contract says visible pack bytes never
//! change and names are never reused. Hardlink only sure pack files into a
//! private same-filesystem depot; never copy payloads or load a native writer.
use std::{collections::BTreeMap,fs::{self,File,OpenOptions},io::{self,Read,Write},path::{Path,PathBuf}};
const ROOT:&str=".slicevcs-mirror-pack-pin-v1";
const OWNER:&str="owner.json";
const ACTIVE:&str="active";
const MAX_PACKS:usize=100_000;
const MAX_BYTES:u64=4*1024*1024*1024*1024;
#[derive(Debug)]
pub(crate) struct PackPin{active:PathBuf,pub(crate) depot:PathBuf,pub(crate) scratch:PathBuf,_guard:File}
impl Drop for PackPin{
    fn drop(&mut self){
        // Only this process holds the pin-root lock while deleting its own
        // private active directory. Failure leaves a recoverable owned orphan.
        let _=fs::remove_dir_all(&self.active);
        let _=self._guard.unlock();
    }
}
fn invalid(s:impl Into<String>)->io::Error{io::Error::new(io::ErrorKind::InvalidData,s.into())}
#[derive(serde::Serialize,serde::Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Owner{schema:u32,source:PathBuf,device:u64,inode:u64}
#[cfg(unix)]
fn identity(path:&Path,dir:bool)->io::Result<(u64,u64,u64)>{
    use std::os::unix::fs::MetadataExt;
    let m=fs::symlink_metadata(path)?;
    if if dir{!m.is_dir()}else{!m.is_file()}{return Err(invalid("unexpected pin source type (symlinks refused)"));}
    Ok((m.dev(),m.ino(),m.len()))
}

// Do not infer locality from a successful hardlink alone (NFS/SMB can also
// hardlink). This first qualified implementation is Linux only; fail closed
// on FUSE, overlayfs (unknown backing), network and unknown filesystem types.
#[cfg(target_os="linux")]
fn allowed_local_magic(magic:u64)->bool{
    matches!(magic,
        0x0000EF53 | // ext2/ext3/ext4
        0x58465342 | // XFS
        0x9123683E | // Btrfs
        0x2FC12FC1 | // ZFS
        0xF2F52010 | // F2FS
        0x01021994   // tmpfs (volatile, test/dev only)
    )
}
#[cfg(target_os="linux")]
pub(crate) fn require_local_fs(path:&Path)->io::Result<()>{
    use std::os::fd::AsRawFd;
    let file=File::open(path)?;
    let mut stat=std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: fstatfs writes a statfs struct to the valid out pointer on
    // success; the opened directory fd stays alive across the call.
    let result=unsafe{libc::fstatfs(file.as_raw_fd(),stat.as_mut_ptr())};
    if result!=0{return Err(io::Error::last_os_error());}
    let stat=unsafe{stat.assume_init()};
    let magic=(stat.f_type as u64)&0xffff_ffff;
    if !allowed_local_magic(magic){return Err(io::Error::new(io::ErrorKind::Unsupported,format!("unsupported pack pin filesystem 0x{magic:x}; need a qualified local Linux filesystem")));}
    Ok(())
}
#[cfg(all(unix,not(target_os="linux")))]
pub(crate) fn require_local_fs(_path:&Path)->io::Result<()>{
    Err(io::Error::new(io::ErrorKind::Unsupported,"local pack pins are not qualified on this operating system"))
}
#[cfg(unix)]
fn owner_of(source:&Path)->io::Result<Owner>{
    if source.canonicalize()?.as_path()!=source{return Err(invalid("source depot moved or redirected"));}
    let (device,inode,_)=identity(source,true)?;
    require_local_fs(source)?;
    Ok(Owner{schema:1,source:source.to_path_buf(),device,inode})
}
fn write_owner(path:&Path,owner:&Owner)->io::Result<()>{
    let mut file=OpenOptions::new().write(true).create_new(true).open(path)?;
    serde_json::to_writer(&mut file,owner).map_err(io::Error::other)?;
    file.write_all(b"\n")?;file.sync_all()?;
    File::open(path.parent().ok_or_else(||invalid("no owner parent"))?)?.sync_all()
}
fn valid_owner(path:&Path,expected:&Owner)->io::Result<()>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_file()||m.len()>16_384{return Err(invalid("invalid pin ownership marker"));}
    let mut raw=Vec::new();File::open(path)?.take(16_385).read_to_end(&mut raw)?;
    if raw.len()>16_384{return Err(invalid("oversized pin owner"));}
    let owner:Owner=serde_json::from_slice(&raw).map_err(io::Error::other)?;
    if owner!=*expected{return Err(invalid("pin scratch belongs to a different source depot"));}
    Ok(())
}
#[cfg(unix)]
fn private_dir(path:&Path)->io::Result<()>{
    use std::os::unix::fs::DirBuilderExt;
    let mut b=fs::DirBuilder::new();b.mode(0o700);b.create(path)
}
#[cfg(unix)]
fn existing_dir(path:&Path)->io::Result<()>{
    identity(path,true).map(|_|())
}
fn hex(s:&str,len:usize)->bool{s.len()==len&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
#[cfg(unix)]
type Inventory=BTreeMap<PathBuf,(u64,u64,u64)>;
#[cfg(unix)]
fn inventory(source:&Path,owner:&Owner)->io::Result<Inventory>{
    let pack=source.join("pack");existing_dir(&pack)?;
    let mut result=BTreeMap::new();let mut bytes=0u64;
    // Matches pinned storage::PackKey::path and SharedDir::each: the 66
    // lowercase hex name's first digest byte is the two-digit shard.
    // .new is not a sure pack; never pin a partially published name.
    for item in fs::read_dir(pack)?{
        let item=item?;let name=item.file_name();let Some(shard)=name.to_str() else{continue;};
        if !hex(shard,2){continue;}
        existing_dir(&item.path())?;
        for entry in fs::read_dir(item.path())?{
            let entry=entry?;let name=entry.file_name();let Some(key)=name.to_str() else{continue;};
            if !hex(key,66)||&key[2..4]!=shard{continue;}
            let meta=identity(&entry.path(),false)?;
            if meta.0!=owner.device{return Err(invalid("pack crosses source filesystem"));}
            bytes=bytes.checked_add(meta.2).filter(|n|*n<=MAX_BYTES).ok_or_else(||invalid("pack pin logical byte budget exceeded"))?;
            if result.len()>=MAX_PACKS{return Err(invalid("pack pin inventory exceeds limit"));}
            if result.insert(PathBuf::from(shard).join(key),meta).is_some(){return Err(invalid("duplicate pack pin name"));}
        }
    }
    Ok(result)
}
#[cfg(unix)]
fn acquire_root(source:&Path,owner:&Owner)->io::Result<(PathBuf,File)>{
    let parent=source.parent().ok_or_else(||invalid("pin source has no parent"))?;
    let root=parent.join(ROOT);
    match private_dir(&root){
        Ok(())=>write_owner(&root.join(OWNER),owner)?,
        Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{},
        Err(e)=>return Err(e),
    }
    if identity(&root,true)?.0!=owner.device{return Err(invalid("pin root crosses source filesystem"));}
    valid_owner(&root.join(OWNER),owner)?;
    let lock_path=root.join("lease");
    match fs::symlink_metadata(&lock_path) {
        Ok(m) if !m.is_file()=>return Err(invalid("invalid pin lock file")),
        Ok(_)=>(),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
        Err(e)=>return Err(e),
    }
    let lock=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lock_path)?;
    lock.try_lock().map_err(|e|io::Error::other(format!("pack pin already active or unavailable; retry later: {e:?}")))?;
    valid_owner(&root.join(OWNER),owner)?;
    Ok((root,lock))
}
#[cfg(unix)]
fn clear_owned_active(active:&Path,owner:&Owner)->io::Result<()>{
    match fs::symlink_metadata(active){
        Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),
        Err(e)=>return Err(e),
        Ok(m) if !m.is_dir()=>return Err(invalid("unknown pin scratch: not an actual directory")),
        Ok(_)=>(),
    }
    // A crash before the active marker was written can leave only the empty
    // newly created directory. Anything else without ownership is refused.
    if fs::read_dir(active)?.next().is_none(){return fs::remove_dir(active);}
    valid_owner(&active.join(OWNER),owner)?;
    fs::remove_dir_all(active)
}
impl PackPin{
    #[cfg(unix)]
    pub(crate) fn acquire(source:&Path)->io::Result<Self>{
        let owner=owner_of(source)?;
        let (root,guard)=acquire_root(source,&owner)?;
        let active=root.join(ACTIVE);
        clear_owned_active(&active,&owner)?;
        private_dir(&active)?;
        // Guard must stay alive through any rollback and through every later
        // payload stream. On failure only the newly owned active dir is removed.
        let pin=Self{depot:active.join("depot"),scratch:active.join("scratch"),active,_guard:guard};
        write_owner(&pin.active.join(OWNER),&owner)?;
        private_dir(&pin.depot)?;private_dir(&pin.scratch)?;
        let pinned=pin.depot.join("pack");private_dir(&pinned)?;
        let before=inventory(source,&owner)?;
        for (relative,meta) in &before{
            let src=source.join("pack").join(relative);
            let dst=pinned.join(relative);
            let dir=dst.parent().ok_or_else(||invalid("missing pack shard"))?;
            if !dir.exists(){private_dir(dir)?;}
            // No copy fallback. A replaced/missing source or cross-device link
            // fails closed; check the inode again on both paths.
            if identity(&src,false)?!=*meta{return Err(invalid("pack changed during pin capture; retry"));}
            fs::hard_link(&src,&dst)?;
            if identity(&dst,false)?!=*meta || identity(&src,false)?!=*meta{return Err(invalid("pack identity changed during pin capture; retry"));}
        }
        // A concurrent writer is never locked out. A changed inventory is a
        // transient failed acquisition; retry, rather than treating a partial
        // set as a valid reader. Later additions cannot modify private links.
        if owner_of(source)?!=owner || inventory(source,&owner)?!=before{
            return Err(invalid("pack inventory changed during pin capture; retry"));
        }
        Ok(pin)
    }
}
#[cfg(all(test,target_os="linux"))]
mod tests{
    use super::*;
    #[test]
    fn local_fs_allowlist_rejects_remote_and_unknown(){
        for magic in [0x6969,0xFF534D42,0x65735546,0x794c7630,0]{assert!(!allowed_local_magic(magic));}
        for magic in [0xEF53,0x58465342,0x9123683E,0x2FC12FC1,0xF2F52010,0x01021994]{assert!(allowed_local_magic(magic));}
    }
    #[test]
    fn hardlink_retains_bytes_after_original_unlink_and_refuses_second_pin(){
        // Fixture-only explicit alternative; product never falls back to
        // a different filesystem. Some hosted build scratch is overlayfs.
        let parent=if require_local_fs(&std::env::temp_dir()).is_ok(){std::env::temp_dir()}else{PathBuf::from("/dev/shm")};
        let temp=tempfile::tempdir_in(parent).unwrap();let src=temp.path().join("chunks");
        fs::create_dir_all(src.join("pack/ab")).unwrap();
        let key=format!("00ab{}","0".repeat(62));
        let pack=src.join("pack/ab").join(&key);
        fs::write(&pack,b"immutable fixture").unwrap();
        fs::write(src.join("pack/ab").join(format!("{key}.new")),b"not sure").unwrap();
        let pinned=PackPin::acquire(&src).unwrap();let linked=pinned.depot.join("pack/ab").join(&key);
        assert_eq!(identity(&pack,false).unwrap(),identity(&linked,false).unwrap());
        assert!(!pinned.depot.join("pack/ab").join(format!("{key}.new")).exists());
        assert!(PackPin::acquire(&src).is_err());
        fs::remove_file(&pack).unwrap();
        assert_eq!(fs::read(&linked).unwrap(),b"immutable fixture");
        drop(pinned);
        assert!(!linked.exists());
        let again=PackPin::acquire(&src).expect("reacquire after first pin fully dropped and original removed");
        drop(again);
    }
    #[test]
    fn refuses_unknown_pin_owner(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join(OWNER);
        let owner=|schema|Owner{schema,source:PathBuf::from("/disposable"),device:1,inode:2};
        write_owner(&path,&owner(1)).unwrap();assert!(valid_owner(&path,&owner(1)).is_ok());
        let unknown=serde_json::to_vec(&owner(2)).unwrap();
        fs::write(&path,&unknown).unwrap();
        let error=valid_owner(&path,&owner(1)).unwrap_err().to_string();
        assert!(error.contains("pin scratch belongs to a different source depot"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),unknown);
    }
}
