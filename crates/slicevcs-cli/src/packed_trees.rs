//! Opt-in tree metadata packing: content bytes through the SliceFS library,
//! stable Jujutsu tree IDs indexed by a checksummed append-only mapping.
//! No GC, index replacement or automatic migration. Pre-alpha: memory index.
use std::{collections::BTreeMap,fs::{self,File,OpenOptions},io::{self,Read,Seek,SeekFrom,Write},path::{Path,PathBuf},sync::Mutex};
use jj_core::{backend::{Tree,TreeId},content_hash::blake2b_hash,object_id::ObjectId};
use chunk_store::ChunkStore;
use slicefs::content;
use slicefs_traits::ObjectKey;
const MAGIC:&[u8]=b"SVCS-TREE-INDEX-V1\n";
const RECORD:usize=64+33+16;
const MAX_RECORDS:u64=1_000_000;
const MAX_TREE:u64=256*1024*1024;
pub(crate) const INDEX:&str="packed-tree-index";
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidData,s.to_owned())}
fn tree_key(id:&TreeId)->io::Result<[u8;64]>{id.as_bytes().try_into().map_err(|_|invalid("invalid native tree ID"))}
struct Cache{entries:BTreeMap<[u8;64],[u8;33]>,offset:u64}
impl Cache{
    fn new()->Self{Self{entries:BTreeMap::new(),offset:MAGIC.len() as u64}}
    // Called only with both the process-local cache mutex and file lock.
    fn reload(&mut self,f:&mut File)->io::Result<()>{
        let end=f.metadata()?.len();
        let header=MAGIC.len() as u64;
        if end<header||end<self.offset||(end-header)%(RECORD as u64)!=0||(end-header)/(RECORD as u64)>MAX_RECORDS{
            return Err(invalid("truncated, replaced or oversized packed tree index; explicit recovery required"));
        }
        f.seek(SeekFrom::Start(0))?;
        let mut magic=vec![0;MAGIC.len()];f.read_exact(&mut magic)?;
        if magic!=MAGIC{return Err(invalid("unknown packed tree index format"))}
        f.seek(SeekFrom::Start(self.offset))?;
        while self.offset<end{
            let mut bytes=[0;RECORD];f.read_exact(&mut bytes)?;
            let digest=blake2b_hash(&bytes[..97]);
            if bytes[97..]!=digest[..16]{return Err(invalid("packed tree index checksum mismatch"))}
            let id:[u8;64]=bytes[..64].try_into().unwrap();
            let key:[u8;33]=bytes[64..97].try_into().unwrap();
            if self.entries.get(&id).is_some_and(|prev|prev!=&key){return Err(invalid("conflicting immutable tree mappings"))}
            self.entries.insert(id,key);self.offset+=RECORD as u64;
        }
        Ok(())
    }
}
pub(crate) struct PackedTrees{path:PathBuf,cache:Mutex<Cache>}
impl PackedTrees{
    pub(crate) fn init(path:&Path)->io::Result<Self>{
        let p=path.join(INDEX);
        let mut f=OpenOptions::new().create_new(true).write(true).open(&p)?;
        f.write_all(MAGIC)?;f.sync_all()?;File::open(path)?.sync_all()?;
        Self::load(path)
    }
    pub(crate) fn load(path:&Path)->io::Result<Self>{
        let p=path.join(INDEX);
        if !fs::symlink_metadata(&p)?.is_file(){return Err(invalid("packed tree index is not a regular file"))}
        let mut f=File::open(&p)?;
        f.lock_shared()?;
        let mut c=Cache::new();c.reload(&mut f)?;
        Ok(Self{path:p,cache:Mutex::new(c)})
    }
    fn lookup(&self,id:&[u8;64])->io::Result<Option<[u8;33]>>{
        let mut c=self.cache.lock().map_err(|_|invalid("packed tree index mutex poisoned"))?;
        if let Some(k)=c.entries.get(id){return Ok(Some(*k))}
        let mut f=File::open(&self.path)?;f.lock_shared()?;c.reload(&mut f)?;
        Ok(c.entries.get(id).copied())
    }
    pub(crate) fn read(&self,chunks:&ChunkStore,id:&TreeId)->io::Result<Tree>{
        let k=self.lookup(&tree_key(id)?)?.ok_or_else(||io::Error::new(io::ErrorKind::NotFound,"native packed tree not indexed"))?;
        let mut reader=content::Reader::open(chunks,&ObjectKey(k))?;
        let len=reader.len();
        if len>MAX_TREE{return Err(invalid("packed tree payload exceeds limit"))}
        let mut data=Vec::with_capacity(len as usize);
        while (data.len() as u64)<len{
            let start=data.len() as u64;
            let n=(len-start).min(1024*1024) as usize;
            let part=reader.read(chunks,start,n)?;
            if part.len()!=n{return Err(invalid("short packed tree payload"))}
            data.extend_from_slice(&part);
        }
        crate::gitlink_tree::decode_packed(&data,id)
    }
    pub(crate) fn write(&self,chunks:&ChunkStore,tree:&Tree)->io::Result<TreeId>{
        let id=crate::gitlink_tree::id_for(tree);
        let id_bytes=tree_key(&id)?;
        if self.lookup(&id_bytes)?.is_some(){
            if &self.read(chunks,&id)?!=tree{return Err(invalid("packed tree identity collision"))}
            return Ok(id)
        }
        let bytes=crate::gitlink_tree::encode_packed(tree)?;
        let mut stream=content::Stream::default();
        for part in bytes.chunks(64*1024){stream.push(chunks,part)?}
        let key=stream.finish(chunks)?.0;
        // Data first, then durably publish its immutable mapping. A failed
        // append can leak unreachable chunks, not a reference to absent bytes.
        chunks.sync().map_err(io::Error::other)?;
        let mut c=self.cache.lock().map_err(|_|invalid("packed tree index mutex poisoned"))?;
        let mut f=OpenOptions::new().read(true).append(true).open(&self.path)?;
        f.lock()?;c.reload(&mut f)?;
        if let Some(prev)=c.entries.get(&id_bytes){
            if prev!=&key{return Err(invalid("conflicting immutable tree mapping"))}
            return Ok(id)
        }
        if c.entries.len() as u64>=MAX_RECORDS{return Err(invalid("packed tree index exceeds prototype limit"))}
        let mut record=[0u8;RECORD];record[..64].copy_from_slice(&id_bytes);record[64..97].copy_from_slice(&key);
        let digest=blake2b_hash(&record[..97]);record[97..].copy_from_slice(&digest[..16]);
        f.write_all(&record)?;f.sync_all()?;
        c.entries.insert(id_bytes,key);c.offset+=RECORD as u64;
        Ok(id)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use jj_core::{backend::{TreeValue,CommitId},repo_path::RepoPathComponentBuf};
    #[test]
    fn immutable_roundtrip_reopen_and_incomplete_index(){
        let t=tempfile::tempdir().unwrap();
        let chunks=ChunkStore::open(&t.path().join("chunks"),chunk_store::Options::default()).unwrap();
        let a=PackedTrees::init(t.path()).unwrap();
        let b=PackedTrees::load(t.path()).unwrap();
        let tree=Tree::from_sorted_entries(vec![(RepoPathComponentBuf::new("sub".to_owned()).unwrap(),TreeValue::GitSubmodule(CommitId::from_bytes(&[9;20])))]);
        let id=a.write(&chunks,&tree).unwrap();
        assert_eq!(b.read(&chunks,&id).unwrap(),tree);
        assert_eq!(b.write(&chunks,&tree).unwrap(),id);
        assert_eq!(fs::metadata(t.path().join(INDEX)).unwrap().len(),MAGIC.len() as u64+RECORD as u64);
        assert_eq!(PackedTrees::load(t.path()).unwrap().read(&chunks,&id).unwrap(),tree);
        drop(a);drop(b);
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
        let digest=blake2b_hash(&record[..97]);
        record[97..].copy_from_slice(&digest[..16]);
        record[0]=1; // mutate data without its checksum
        f.write_all(&record).unwrap();f.sync_all().unwrap();
        assert!(PackedTrees::load(d.path()).is_err());
    }
}
