//! Opt-in shared metadata arena. File content remains in the SliceFS chunk
//! store. Canonical Jujutsu tree IDs map to immutable ranges within one
//! append-only file. Data is synced before index publication. No GC or
//! automatic truncation/migration. Pre-alpha only.
use std::{collections::BTreeMap,fs::{self,File,OpenOptions},io::{self,Read,Seek,SeekFrom,Write},path::{Path,PathBuf},sync::Mutex};
use jj_core::{backend::{Tree,TreeId},content_hash::blake2b_hash,object_id::ObjectId};
const MAGIC:&[u8]=b"SVCS-TREE-ARENA-INDEX-V2\n";
const PACK_MAGIC:&[u8]=b"SVCS-TREE-ARENA-DATA-V2\n";
const RECORD:usize=64+8+8+16;
const MAX_RECORDS:u64=1_000_000;
const MAX_TREE:u64=256*1024*1024;
pub(crate) const INDEX:&str="packed-tree-index";
pub(crate) const DATA:&str="packed-tree-data";
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidData,s.to_owned())}
fn tree_key(id:&TreeId)->io::Result<[u8;64]>{id.as_bytes().try_into().map_err(|_|invalid("invalid native tree ID"))}
fn check_magic(f:&mut File,magic:&[u8])->io::Result<()>{
    f.seek(SeekFrom::Start(0))?;
    let mut got=vec![0;magic.len()];f.read_exact(&mut got)?;
    if got!=magic{return Err(invalid("unknown tree arena file format"))}
    Ok(())
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Location{offset:u64,len:u64}
impl Location{
    fn end(self)->io::Result<u64>{
        if self.offset < PACK_MAGIC.len() as u64 || self.len==0 || self.len>MAX_TREE{
            return Err(invalid("invalid arena metadata range"))
        }
        self.offset.checked_add(self.len).ok_or_else(||invalid("arena metadata range overflow"))
    }
}
struct Cache{entries:BTreeMap<[u8;64],Location>,offset:u64,last_end:u64}
impl Cache{
    fn new()->Self{Self{entries:BTreeMap::new(),offset:MAGIC.len() as u64,last_end:PACK_MAGIC.len() as u64}}
    // Caller holds the process mutex and index file lock; pack is immutable
    // except for append under that same lock.
    fn reload(&mut self,f:&mut File,data:&mut File)->io::Result<()>{
        check_magic(data,PACK_MAGIC)?;
        let data_len=data.metadata()?.len();
        let end=f.metadata()?.len();
        let header=MAGIC.len() as u64;
        if end<header||end<self.offset||(end-header)%(RECORD as u64)!=0||(end-header)/(RECORD as u64)>MAX_RECORDS||data_len<self.last_end{
            return Err(invalid("truncated, replaced or oversized tree arena; explicit recovery required"));
        }
        check_magic(f,MAGIC)?;
        f.seek(SeekFrom::Start(self.offset))?;
        while self.offset<end{
            let mut bytes=[0;RECORD];f.read_exact(&mut bytes)?;
            let digest=blake2b_hash(&bytes[..80]);
            if bytes[80..]!=digest[..16]{return Err(invalid("tree arena index checksum mismatch"))}
            let id:[u8;64]=bytes[..64].try_into().unwrap();
            let location=Location{offset:u64::from_le_bytes(bytes[64..72].try_into().unwrap()),len:u64::from_le_bytes(bytes[72..80].try_into().unwrap())};
            let loc_end=location.end()?;
            if location.offset<self.last_end||loc_end>data_len||self.entries.contains_key(&id){
                return Err(invalid("overlapping, missing or duplicate immutable tree arena mapping"))
            }
            self.entries.insert(id,location);self.last_end=loc_end;self.offset+=RECORD as u64;
        }
        Ok(())
    }
}
pub(crate) struct PackedTrees{path:PathBuf,data:PathBuf,cache:Mutex<Cache>}
impl PackedTrees{
    pub(crate) fn init(path:&Path)->io::Result<Self>{
        let mut data=OpenOptions::new().create_new(true).write(true).open(path.join(DATA))?;
        data.write_all(PACK_MAGIC)?;data.sync_all()?;
        let mut f=OpenOptions::new().create_new(true).write(true).open(path.join(INDEX))?;
        f.write_all(MAGIC)?;f.sync_all()?;File::open(path)?.sync_all()?;
        Self::load(path)
    }
    pub(crate) fn load(path:&Path)->io::Result<Self>{
        let p=path.join(INDEX);let data_path=path.join(DATA);
        if !fs::symlink_metadata(&p)?.is_file()||!fs::symlink_metadata(&data_path)?.is_file(){
            return Err(invalid("tree arena index or data is not a regular file"))
        }
        let mut f=File::open(&p)?;f.lock_shared()?;
        let mut data=File::open(&data_path)?;
        let mut c=Cache::new();c.reload(&mut f,&mut data)?;
        Ok(Self{path:p,data:data_path,cache:Mutex::new(c)})
    }
    fn lookup(&self,id:&[u8;64])->io::Result<Option<Location>>{
        let mut c=self.cache.lock().map_err(|_|invalid("tree arena index mutex poisoned"))?;
        if let Some(k)=c.entries.get(id){return Ok(Some(*k))}
        let mut f=File::open(&self.path)?;f.lock_shared()?;
        let mut data=File::open(&self.data)?;c.reload(&mut f,&mut data)?;
        Ok(c.entries.get(id).copied())
    }
    fn read_at(data:&mut File,location:Location,id:&TreeId)->io::Result<Tree>{
        check_magic(data,PACK_MAGIC)?;
        if location.end()?>data.metadata()?.len(){return Err(invalid("tree arena range outside data"))}
        let mut bytes=vec![0;location.len as usize];
        data.seek(SeekFrom::Start(location.offset))?;data.read_exact(&mut bytes)?;
        crate::gitlink_tree::decode_packed(&bytes,id)
    }
    pub(crate) fn read(&self,id:&TreeId)->io::Result<Tree>{
        let loc=self.lookup(&tree_key(id)?)?.ok_or_else(||io::Error::new(io::ErrorKind::NotFound,"native packed tree not indexed"))?;
        Self::read_at(&mut File::open(&self.data)?,loc,id)
    }
    pub(crate) fn write(&self,tree:&Tree)->io::Result<TreeId>{
        let id=crate::gitlink_tree::id_for(tree);
        let id_bytes=tree_key(&id)?;
        if let Some(loc)=self.lookup(&id_bytes)?{
            if &Self::read_at(&mut File::open(&self.data)?,loc,&id)?!=tree{return Err(invalid("packed tree identity collision"))}
            return Ok(id)
        }
        let bytes=crate::gitlink_tree::encode_packed(tree)?;
        let mut c=self.cache.lock().map_err(|_|invalid("tree arena index mutex poisoned"))?;
        let mut f=OpenOptions::new().read(true).append(true).open(&self.path)?;
        f.lock()?;
        let mut data=OpenOptions::new().read(true).append(true).open(&self.data)?;
        c.reload(&mut f,&mut data)?;
        if let Some(loc)=c.entries.get(&id_bytes){
            if &Self::read_at(&mut data,*loc,&id)?!=tree{return Err(invalid("packed tree identity collision"))}
            return Ok(id)
        }
        if c.entries.len() as u64>=MAX_RECORDS{return Err(invalid("tree arena index exceeds prototype limit"))}
        let loc=Location{offset:data.metadata()?.len(),len:bytes.len() as u64};
        let end=loc.end()?;
        // Sync data before mapping. A crash can leave an unindexed suffix
        // (intentionally retained), not a published pointer to missing bytes.
        data.write_all(&bytes)?;data.sync_all()?;
        let mut record=[0u8;RECORD];record[..64].copy_from_slice(&id_bytes);
        record[64..72].copy_from_slice(&loc.offset.to_le_bytes());record[72..80].copy_from_slice(&loc.len.to_le_bytes());
        let digest=blake2b_hash(&record[..80]);record[80..].copy_from_slice(&digest[..16]);
        f.write_all(&record)?;f.sync_all()?;
        c.entries.insert(id_bytes,loc);c.last_end=end;c.offset+=RECORD as u64;
        Ok(id)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use jj_core::{backend::{TreeValue,CommitId},repo_path::RepoPathComponentBuf};
    fn tree(n:u8)->Tree{
        Tree::from_sorted_entries(vec![(RepoPathComponentBuf::new("sub".to_owned()).unwrap(),TreeValue::GitSubmodule(CommitId::from_bytes(&[n;20])))])
    }
    #[test]
    fn immutable_roundtrip_reopen_and_incomplete_index(){
        let t=tempfile::tempdir().unwrap();
        let a=PackedTrees::init(t.path()).unwrap();
        let b=PackedTrees::load(t.path()).unwrap();
        let ta=tree(9);let tb=tree(10);
        let id=a.write(&ta).unwrap();
        assert_eq!(b.read(&id).unwrap(),ta);
        assert_eq!(b.write(&ta).unwrap(),id);
        let id2=b.write(&tb).unwrap();
        assert_eq!(a.read(&id2).unwrap(),tb);
        assert_eq!(fs::metadata(t.path().join(INDEX)).unwrap().len(),MAGIC.len() as u64+2*RECORD as u64);
        let r=PackedTrees::load(t.path()).unwrap();
        assert_eq!(r.read(&id).unwrap(),ta);
        assert_eq!(r.read(&id2).unwrap(),tb);
        drop(r);drop(a);drop(b);
        let mut f=OpenOptions::new().append(true).open(t.path().join(INDEX)).unwrap();
        f.write_all(b"incomplete").unwrap();f.sync_all().unwrap();
        assert!(PackedTrees::load(t.path()).is_err());
    }
    #[test]
    fn checksum_corruption_is_not_silently_accepted(){
        let d=tempfile::tempdir().unwrap();
        let p=d.path().join(INDEX);
        let _=PackedTrees::init(d.path()).unwrap();
        let mut f=OpenOptions::new().append(true).open(&p).unwrap();
        let mut record=[0u8;RECORD];
        let digest=blake2b_hash(&record[..80]);
        record[80..].copy_from_slice(&digest[..16]);
        record[0]=1;
        f.write_all(&record).unwrap();f.sync_all().unwrap();
        assert!(PackedTrees::load(d.path()).is_err());
    }
    #[test]
    fn arena_child_process(){
        let Some(root)=std::env::var_os("SLICEVCS_ARENA_TEST_ROOT") else{return};
        let root=PathBuf::from(root);
        let start:u8=std::env::var("SLICEVCS_ARENA_TEST_START").unwrap().parse().unwrap();
        let a=PackedTrees::load(&root).unwrap();
        for n in start..start+20{
            let t=tree(n);let id=a.write(&t).unwrap();
            assert_eq!(a.read(&id).unwrap(),t);
        }
    }
    #[test]
    fn independent_processes_serialize_overlapping_appends(){
        let d=tempfile::tempdir().unwrap();
        let _=PackedTrees::init(d.path()).unwrap();
        let exe=std::env::current_exe().unwrap();
        let child=|start:u8|std::process::Command::new(&exe)
            .args(["--exact","packed_trees::tests::arena_child_process","--nocapture"])
            .env("SLICEVCS_ARENA_TEST_ROOT",d.path())
            .env("SLICEVCS_ARENA_TEST_START",start.to_string())
            .spawn().unwrap();
        let mut a=child(10);let mut b=child(20);
        assert!(a.wait().unwrap().success());
        assert!(b.wait().unwrap().success());
        let arena=PackedTrees::load(d.path()).unwrap();
        assert_eq!(arena.cache.lock().unwrap().entries.len(),30);
        for n in 10..40{
            let t=tree(n);let id=crate::gitlink_tree::id_for(&t);
            assert_eq!(arena.read(&id).unwrap(),t);
        }
    }
    #[test]
    fn orphan_suffix_is_retained_and_truncated_data_is_rejected(){
        let d=tempfile::tempdir().unwrap();
        let a=PackedTrees::init(d.path()).unwrap();
        let one=tree(1);let id=a.write(&one).unwrap();
        let mut data=OpenOptions::new().append(true).open(d.path().join(DATA)).unwrap();
        data.write_all(b"unindexed suffix").unwrap();data.sync_all().unwrap();drop(data);
        let b=PackedTrees::load(d.path()).unwrap();
        assert_eq!(b.read(&id).unwrap(),one);
        let two=tree(2);let id2=b.write(&two).unwrap();
        assert_eq!(a.read(&id2).unwrap(),two);
        let data=OpenOptions::new().write(true).open(d.path().join(DATA)).unwrap();
        data.set_len(PACK_MAGIC.len() as u64).unwrap();data.sync_all().unwrap();
        assert!(PackedTrees::load(d.path()).is_err());
        assert!(a.read(&id).is_err());
    }
    #[test]
    fn refuses_unknown_arena_magic(){
        let d=tempfile::tempdir().unwrap();
        let one=tree(1);
        let id=PackedTrees::init(d.path()).unwrap().write(&one).unwrap();
        for (name,magic) in [(INDEX,MAGIC),(DATA,PACK_MAGIC)]{
            let path=d.path().join(name);
            let valid=fs::read(&path).unwrap();
            assert_eq!(PackedTrees::load(d.path()).unwrap().read(&id).unwrap(),one);
            // The digit before the newline: V2 becomes V3.
            let mut unknown=valid.clone();unknown[magic.len()-2]=b'3';
            fs::write(&path,&unknown).unwrap();
            let error=PackedTrees::load(d.path()).err().unwrap().to_string();
            assert!(error.contains("unknown tree arena file format"),"{name}: {error}");
            assert_eq!(fs::read(&path).unwrap(),unknown);
            fs::write(&path,&valid).unwrap();
        }
        assert!(PackedTrees::load(d.path()).is_ok());
    }
    #[cfg(unix)]
    #[test]
    fn refuses_linked_files_and_ranges_outside_the_data(){
        let d=tempfile::tempdir().unwrap();
        let one=tree(1);
        let id=PackedTrees::init(d.path()).unwrap().write(&one).unwrap();
        for name in [INDEX,DATA]{
            let path=d.path().join(name);let elsewhere=d.path().join("elsewhere");
            fs::rename(&path,&elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere,&path).unwrap();
            let error=PackedTrees::load(d.path()).err().unwrap().to_string();
            assert!(error.contains("tree arena index or data is not a regular file"),"{name}: {error}");
            fs::rename(&elsewhere,&path).unwrap();
        }
        let path=d.path().join(INDEX);let valid=fs::read(&path).unwrap();
        // The checksum is correct, so only the range is wrong: offset, length.
        for range in [[0,1],[PACK_MAGIC.len() as u64,0],[PACK_MAGIC.len() as u64,MAX_TREE+1]]{
            let mut record=[0u8;RECORD];
            record[64..72].copy_from_slice(&range[0].to_le_bytes());
            record[72..80].copy_from_slice(&range[1].to_le_bytes());
            let digest=blake2b_hash(&record[..80]);record[80..].copy_from_slice(&digest[..16]);
            let mut altered=MAGIC.to_vec();altered.extend_from_slice(&record);
            fs::write(&path,&altered).unwrap();
            let error=PackedTrees::load(d.path()).err().unwrap().to_string();
            assert!(error.contains("invalid arena metadata range"),"{range:?}: {error}");
            assert_eq!(fs::read(&path).unwrap(),altered);
        }
        fs::write(&path,&valid).unwrap();
        assert_eq!(PackedTrees::load(d.path()).unwrap().read(&id).unwrap(),one);
    }
}
