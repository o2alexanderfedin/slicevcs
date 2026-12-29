//! Extension for trees containing opaque Git submodule commit IDs. Upstream
//! SimpleBackend panics on GitSubmodule. Normal tree bytes/IDs remain unchanged.
//! An extended object uses the same canonical Jujutsu Tree hash and its own
//! magic/version; older binaries cannot silently decode it as a normal tree.
use std::{fs, io::{self, Read, Write}, path::Path};
use jj_core::{backend::{CommitId, CopyId, FileId, SymlinkId, Tree, TreeId, TreeValue},
    content_hash::blake2b_hash, object_id::ObjectId, repo_path::RepoPathComponentBuf};
use serde::{Deserialize, Serialize};
const MAGIC: &[u8] = b"\xffSLICE-GITLINK-TREE-V1\n";
const PACKED_MAGIC: &[u8] = b"\xffSLICE-PACKED-TREE-V1\n";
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
pub(crate) fn encode_packed(tree:&Tree)->io::Result<Vec<u8>>{encode_with_magic(tree,PACKED_MAGIC)}
pub(crate) fn decode_packed(bytes:&[u8],id:&TreeId)->io::Result<Tree>{decode_with_magic(bytes,id,PACKED_MAGIC,false)}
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
}
