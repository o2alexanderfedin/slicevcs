//! Extension for trees containing opaque Git submodule commit IDs. Upstream
//! SimpleBackend panics on GitSubmodule. Normal tree bytes/IDs remain unchanged.
//! An extended object uses the same canonical Jujutsu Tree hash and its own
//! magic/version; older binaries cannot silently decode it as a normal tree.
use std::{fs, io::{self, Read, Write}, path::Path};
use jj_core::{backend::{CommitId, CopyId, FileId, SymlinkId, Tree, TreeId, TreeValue},
    content_hash::blake2b_hash, object_id::ObjectId, repo_path::RepoPathComponentBuf};
use serde::{Deserialize, Serialize};
const MAGIC: &[u8] = b"\xffSLICE-GITLINK-TREE-V1\n";
const PACKED_MAGIC: &[u8] = b"\xffSLICE-PACKED-BINARY-TREE-V1\n";
const LIMIT: u64 = 256 * 1024 * 1024;
fn invalid(message: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message.into()) }
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry { name: String, value: Value }
#[derive(Serialize, Deserialize)]
#[serde(tag="kind", deny_unknown_fields)]
enum Value {
    File { id: String, executable: bool, copy_id: String },
    Symlink { id: String },
    Tree { id: String },
    Gitlink { id: String },
}
pub(crate) fn contains_gitlink(tree: &Tree) -> bool {
    tree.entries().any(|e| matches!(e.value(), TreeValue::GitSubmodule(_)))
}
pub(crate) fn id_for(tree: &Tree) -> TreeId { TreeId::new(blake2b_hash(tree).to_vec()) }
fn encode_with_magic(tree: &Tree, magic:&[u8]) -> io::Result<Vec<u8>> {
    let entries: Vec<_> = tree.entries().map(|e| Entry { name: e.name().as_internal_str().to_owned(),
        value: match e.value() {
            TreeValue::File { id, executable, copy_id } => Value::File { id: id.hex(), executable: *executable, copy_id: copy_id.hex() },
            TreeValue::Symlink(id) => Value::Symlink { id: id.hex() },
            TreeValue::Tree(id) => Value::Tree { id: id.hex() },
            TreeValue::GitSubmodule(id) => Value::Gitlink { id: id.hex() },
        }
    }).collect();
    let mut bytes = magic.to_vec();
    serde_json::to_writer(&mut bytes, &entries).map_err(io::Error::other)?;
    if bytes.len() as u64 > LIMIT { return Err(invalid("extended tree exceeds size limit")); }
    Ok(bytes)
}
fn decode_with_magic(bytes: &[u8], expected: &TreeId, magic:&[u8], require_gitlink:bool) -> io::Result<Tree> {
    let body = bytes.strip_prefix(magic).ok_or_else(|| invalid("unknown extended tree format"))?;
    let entries: Vec<Entry> = serde_json::from_slice(body).map_err(io::Error::other)?;
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries {
        let name = RepoPathComponentBuf::new(entry.name).map_err(io::Error::other)?;
        let value = match entry.value {
            Value::File { id, executable, copy_id } => TreeValue::File {
                id: FileId::try_from_hex(&id).filter(|x|x.as_bytes().len()==33).ok_or_else(||invalid("invalid file id"))?,
                executable, copy_id: CopyId::try_from_hex(&copy_id).ok_or_else(||invalid("invalid copy id"))?,
            },
            Value::Symlink { id } => TreeValue::Symlink(SymlinkId::try_from_hex(&id).filter(|x|x.as_bytes().len()==64).ok_or_else(||invalid("invalid symlink id"))?),
            Value::Tree { id } => TreeValue::Tree(TreeId::try_from_hex(&id).filter(|x|x.as_bytes().len()==64).ok_or_else(||invalid("invalid tree id"))?),
            Value::Gitlink { id } => TreeValue::GitSubmodule(CommitId::try_from_hex(&id).filter(|x|matches!(x.as_bytes().len(),20|32)).ok_or_else(||invalid("invalid external Git commit id"))?),
        };
        if result.last().is_some_and(|(prev, _)| prev >= &name) { return Err(invalid("unsorted or duplicate extended tree entries")); }
        result.push((name,value));
    }
    let tree = Tree::from_sorted_entries(result);
    if (require_gitlink && !contains_gitlink(&tree)) || &id_for(&tree)!=expected { return Err(invalid("extended tree content hash mismatch")); }
    Ok(tree)
}
fn encode(tree:&Tree)->io::Result<Vec<u8>>{encode_with_magic(tree,MAGIC)}
fn decode(bytes:&[u8],id:&TreeId)->io::Result<Tree>{decode_with_magic(bytes,id,MAGIC,true)}
// Compact typed payload. The canonical Jujutsu tree hash remains the ID;
// this representation is just storage encoding. Lengths are canonical
// unsigned LEB128, bounded by the prototype object and entry limits.
const MAX_ENTRIES: usize=1_000_000;
fn add(out:&mut Vec<u8>,bytes:&[u8])->io::Result<()>{
    if out.len().checked_add(bytes.len()).is_none_or(|n|n as u64>LIMIT){
        return Err(invalid("packed binary tree exceeds size limit"))
    }
    out.extend_from_slice(bytes);Ok(())
}
fn put_len(out:&mut Vec<u8>,mut n:usize)->io::Result<()>{
    if n as u64>LIMIT{return Err(invalid("packed binary length exceeds limit"))}
    loop{
        let low=(n&0x7f) as u8;n>>=7;
        add(out,&[if n==0{low}else{low|0x80}])?;
        if n==0{return Ok(())}
    }
}
fn put_raw(out:&mut Vec<u8>,bytes:&[u8],len:usize)->io::Result<()>{
    if bytes.len()!=len{return Err(invalid("invalid packed binary object ID length"))}
    add(out,bytes)
}
fn take<'a>(input:&mut &'a [u8],len:usize)->io::Result<&'a [u8]>{
    if len>input.len(){return Err(invalid("truncated packed binary tree"))}
    let (value,rest)=input.split_at(len);*input=rest;Ok(value)
}
fn get_len(input:&mut &[u8])->io::Result<usize>{
    let mut n=0u64;
    for i in 0..5{
        let b=take(input,1)?[0];let low=(b&0x7f) as u64;
        n|=low<<(7*i);
        if b&0x80==0{
            if (i>0&&low==0)||n>LIMIT{return Err(invalid("noncanonical or oversized packed binary length"))}
            return Ok(n as usize)
        }
    }
    Err(invalid("invalid packed binary length"))
}
pub(crate) fn encode_packed(tree:&Tree)->io::Result<Vec<u8>>{
    let count=tree.entries().count();
    if count>MAX_ENTRIES{return Err(invalid("too many packed tree entries"))}
    let mut out=PACKED_MAGIC.to_vec();put_len(&mut out,count)?;
    for e in tree.entries(){
        let name=e.name().as_internal_str().as_bytes();put_len(&mut out,name.len())?;add(&mut out,name)?;
        match e.value(){
            TreeValue::File{id,executable,copy_id}=>{
                add(&mut out,&[if *executable{1}else{0}])?;
                put_raw(&mut out,id.as_bytes(),33)?;
                put_len(&mut out,copy_id.as_bytes().len())?;add(&mut out,copy_id.as_bytes())?;
            }
            TreeValue::Symlink(id)=>{add(&mut out,&[2])?;put_raw(&mut out,id.as_bytes(),64)?;}
            TreeValue::Tree(id)=>{add(&mut out,&[3])?;put_raw(&mut out,id.as_bytes(),64)?;}
            TreeValue::GitSubmodule(id)=>{
                let n=id.as_bytes().len();
                let tag=match n{20=>4,32=>5,_=>return Err(invalid("invalid external Git commit id"))};
                add(&mut out,&[tag])?;put_raw(&mut out,id.as_bytes(),n)?;
            }
        }
    }
    Ok(out)
}
pub(crate) fn decode_packed(bytes:&[u8],expected:&TreeId)->io::Result<Tree>{
    if bytes.len() as u64>LIMIT{return Err(invalid("packed binary tree exceeds size limit"))}
    let mut input=bytes.strip_prefix(PACKED_MAGIC).ok_or_else(||invalid("unknown packed binary tree format"))?;
    let count=get_len(&mut input)?;
    if count>MAX_ENTRIES||count>input.len()/23{return Err(invalid("invalid packed binary entry count"))}
    let mut result=Vec::with_capacity(count);
    for _ in 0..count{
        let n=get_len(&mut input)?;
        let name=RepoPathComponentBuf::new(std::str::from_utf8(take(&mut input,n)?).map_err(io::Error::other)?.to_owned()).map_err(io::Error::other)?;
        if result.last().is_some_and(|(prev,_)|prev>=&name){return Err(invalid("unsorted or duplicate packed binary tree entries"))}
        let value=match take(&mut input,1)?[0]{
            tag @ (0|1)=>{
                let id=FileId::from_bytes(take(&mut input,33)?);
                let copy_len=get_len(&mut input)?;
                let copy_id=CopyId::from_bytes(take(&mut input,copy_len)?);
                TreeValue::File{id,executable:tag==1,copy_id}
            }
            2=>TreeValue::Symlink(SymlinkId::from_bytes(take(&mut input,64)?)),
            3=>TreeValue::Tree(TreeId::from_bytes(take(&mut input,64)?)),
            4=>TreeValue::GitSubmodule(CommitId::from_bytes(take(&mut input,20)?)),
            5=>TreeValue::GitSubmodule(CommitId::from_bytes(take(&mut input,32)?)),
            _=>return Err(invalid("unknown packed binary tree value tag")),
        };
        result.push((name,value));
    }
    if !input.is_empty(){return Err(invalid("trailing packed binary tree bytes"))}
    let tree=Tree::from_sorted_entries(result);
    if &id_for(&tree)!=expected{return Err(invalid("packed binary tree content hash mismatch"))}
    Ok(tree)
}

pub(crate) fn read(store: &Path, id: &TreeId) -> io::Result<Option<Tree>> {
    if id.as_bytes().len()!=64 { return Err(invalid("invalid tree ID length")); }
    let path=store.join("trees").join(id.hex());
    let mut file=match fs::File::open(path) {
        Ok(f)=>f, Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(None), Err(e)=>return Err(e),
    };
    let mut byte=[0u8;1];
    if file.read(&mut byte)?==0 || byte[0]!=MAGIC[0] { return Ok(None); }
    let mut bytes=vec![byte[0]];
    file.take(LIMIT).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT { return Err(invalid("oversized extended tree")); }
    decode(&bytes,id).map(Some)
}
pub(crate) fn write(store: &Path, tree: &Tree) -> io::Result<TreeId> {
    let id=id_for(tree);
    let bytes=encode(tree)?;
    // Check the entire representation before publishing a content address.
    if decode(&bytes,&id)?!=*tree { return Err(invalid("extended tree round-trip mismatch")); }
    let dir=store.join("trees");
    let mut tmp=tempfile::NamedTempFile::new_in(&dir)?;
    tmp.write_all(&bytes)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    match tmp.persist_noclobber(dir.join(id.hex())) {
        Ok(_)=>(),
        Err(e) if e.error.kind()==io::ErrorKind::AlreadyExists => {
            if fs::read(dir.join(id.hex()))?!=bytes { return Err(invalid("existing extended tree differs")); }
        },
        Err(e)=>return Err(e.error),
    }
    fs::File::open(&dir)?.sync_all()?;
    Ok(id)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packed_binary_roundtrip_every_value_and_reject_bad_encoding(){
        let entries=vec![
            ("a",TreeValue::File{id:FileId::from_bytes(&[1;33]),executable:false,copy_id:CopyId::placeholder()}),
            ("b",TreeValue::File{id:FileId::from_bytes(&[2;33]),executable:true,copy_id:CopyId::from_bytes(&[4;64])}),
            ("c",TreeValue::Symlink(SymlinkId::from_bytes(&[3;64]))),
            ("d",TreeValue::Tree(TreeId::from_bytes(&[5;64]))),
            ("e",TreeValue::GitSubmodule(CommitId::from_bytes(&[6;20]))),
            ("f",TreeValue::GitSubmodule(CommitId::from_bytes(&[7;32]))),
        ];
        let tree=Tree::from_sorted_entries(entries.into_iter().map(|(n,v)|(RepoPathComponentBuf::new(n.to_owned()).unwrap(),v)).collect());
        let id=id_for(&tree);let bytes=encode_packed(&tree).unwrap();
        assert_eq!(decode_packed(&bytes,&id).unwrap(),tree);
        assert!(bytes.len()<encode_with_magic(&tree,MAGIC).unwrap().len());
        assert!(decode_packed(&bytes[..bytes.len()-1],&id).is_err());
        let mut trailing=bytes.clone();trailing.push(0);
        assert!(decode_packed(&trailing,&id).is_err());
        let mut corrupt=bytes.clone();let last=corrupt.len()-1;corrupt[last]^=1;
        assert!(decode_packed(&corrupt,&id).is_err());
        let mut noncanonical=PACKED_MAGIC.to_vec();noncanonical.extend_from_slice(&[0x86,0]);
        noncanonical.extend_from_slice(&bytes[PACKED_MAGIC.len()+1..]);
        assert!(decode_packed(&noncanonical,&id).is_err());
    }
    #[test]
    fn mixed_tree_gitlink_roundtrip_and_corruption() {
        let t=tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("trees")).unwrap();
        let gitlink=CommitId::from_bytes(&[0x42;20]);
        let tree=Tree::from_sorted_entries(vec![
            (RepoPathComponentBuf::new("file".to_owned()).unwrap(),TreeValue::File { id:FileId::from_bytes(&[0x21;33]),executable:true,copy_id:CopyId::placeholder() }),
            (RepoPathComponentBuf::new("submodule".to_owned()).unwrap(),TreeValue::GitSubmodule(gitlink)),
        ]);
        let id=write(t.path(),&tree).unwrap();
        assert_eq!(read(t.path(),&id).unwrap(),Some(tree.clone()));
        assert_eq!(write(t.path(),&tree).unwrap(),id);
        let path=t.path().join("trees").join(id.hex());
        let mut bytes=fs::read(&path).unwrap();
        let last=bytes.len()-1;
        bytes[last]=b'!';
        fs::write(path,bytes).unwrap();
        assert!(read(t.path(),&id).is_err());
    }
    #[test]
    fn refuses_unknown_extended_tree_magic() {
        let t=tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("trees")).unwrap();
        let tree=Tree::from_sorted_entries(vec![
            (RepoPathComponentBuf::new("submodule".to_owned()).unwrap(),TreeValue::GitSubmodule(CommitId::from_bytes(&[0x42;20]))),
        ]);
        let id=write(t.path(),&tree).unwrap();
        assert_eq!(read(t.path(),&id).unwrap(),Some(tree));
        let path=t.path().join("trees").join(id.hex());
        // The first byte stays 0xff. The name now ends in V2, which is unknown.
        let mut bytes=fs::read(&path).unwrap();
        bytes[MAGIC.len()-2]=b'2';
        fs::write(&path,&bytes).unwrap();
        let error=read(t.path(),&id).unwrap_err().to_string();
        assert!(error.contains("unknown extended tree format"),"{error}");
        assert_eq!(fs::read(&path).unwrap(),bytes);
    }
    #[test]
    fn refuses_unknown_packed_value_and_endless_length(){
        let tree=Tree::from_sorted_entries(vec![
            (RepoPathComponentBuf::new("sub".to_owned()).unwrap(),TreeValue::GitSubmodule(CommitId::from_bytes(&[0x42;20]))),
        ]);
        let id=id_for(&tree);let valid=encode_packed(&tree).unwrap();
        assert_eq!(decode_packed(&valid,&id).unwrap(),tree);
        // The tag follows the entry count, the name length and the name.
        let tag=PACKED_MAGIC.len()+1+1+"sub".len();
        assert_eq!(valid[tag],4);
        let mut unknown=valid;unknown[tag]=6;
        let mut endless=PACKED_MAGIC.to_vec();endless.extend_from_slice(&[0x80;5]);
        for (bytes,text) in [(unknown,"unknown packed binary tree value tag"),(endless,"invalid packed binary length")]{
            let error=decode_packed(&bytes,&id).unwrap_err().to_string();
            assert_eq!(error,text);
        }
    }
}
