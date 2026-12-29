//! Experimental lossless Git-history migration into native SliceVCS storage.
//! Metadata is retained verbatim in one indexed stream; file payloads are native chunks.
use std::{collections::{BTreeMap,BTreeSet},io::{self,Read,Write,Seek,SeekFrom},fs::{self,File},path::Path,sync::Arc,time::Instant};
use futures::{AsyncReadExt,io::AllowStdIo};
use jj_core::{backend::{self,ChangeId,CommitId,CopyId,FileId,Tree,TreeId,TreeValue,SymlinkId,Signature,Timestamp,MillisSinceEpoch},merge::Merge,object_id::ObjectId,op_store::RefTarget,ref_name::RefName,repo_path::{RepoPath,RepoPathBuf,RepoPathComponentBuf},store::Store};
use jj_lib::repo::{ReadonlyRepo,Repo as _};
use serde::{Serialize,Deserialize};
use crate::git_source::{Mirror,Oid,Kind,SourceRef,TreeItem,parse_tree,parse_commit,tag_target};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn invalid(s:impl Into<String>)->io::Error{io::Error::new(io::ErrorKind::InvalidData,s.into())}
const MAX_METADATA: u64 = 256 * 1024 * 1024;
const MAX_SYMLINK: u64 = 1024 * 1024;
const STORE_DIR: &str = "git-import-v1";

#[derive(Clone,Debug,Serialize,Deserialize)]
struct ObjectRecord {
    kind: String, size: u64, native: Option<String>, raw_offset: Option<u64>, symlink: Option<String>,
}
#[derive(Clone,Debug,Eq,PartialEq,Serialize,Deserialize)]
struct RefRecord {
    name: String, target: String, kind: String, symbolic_target: Option<String>,
    peeled_commit: Option<String>, native_name: Option<String>, native_kind: Option<String>,
}
#[derive(Debug,Serialize,Deserialize)]
struct Manifest {
    schema: u32, head: String, head_symbolic: Option<String>, objects: BTreeMap<String,ObjectRecord>,
    refs: Vec<RefRecord>, parent_first: Vec<String>,
}
fn record<'a>(objects:&'a BTreeMap<String,ObjectRecord>,id:&Oid)->Result<&'a ObjectRecord>{
    objects.get(id.as_str()).ok_or_else(||invalid(format!("missing object {}",id.as_str())).into())
}
fn native(rec:&ObjectRecord)->Result<&str>{
    rec.native.as_deref().ok_or_else(||invalid("native object missing").into())
}
fn file_id(rec:&ObjectRecord)->Result<FileId>{
    if rec.kind!="blob"{return Err(invalid("tree expects blob").into())}
    FileId::try_from_hex(native(rec)?).ok_or_else(||invalid("invalid native file ID").into())
}
fn tree_id(rec:&ObjectRecord)->Result<TreeId>{
    if rec.kind!="tree"{return Err(invalid("commit/tree expects tree").into())}
    TreeId::try_from_hex(native(rec)?).ok_or_else(||invalid("invalid native tree ID").into())
}
fn commit_id(rec:&ObjectRecord)->Result<CommitId>{
    if rec.kind!="commit"{return Err(invalid("expected commit").into())}
    CommitId::try_from_hex(native(rec)?).ok_or_else(||invalid("invalid native commit ID").into())
}

fn signature(s:&str)->Result<Signature>{
    let (identity,zone)=s.rsplit_once(' ').ok_or_else(||invalid("missing Git timezone"))?;
    let (identity,epoch)=identity.rsplit_once(' ').ok_or_else(||invalid("missing Git timestamp"))?;
    let identity=identity.strip_suffix('>').ok_or_else(||invalid("invalid Git email terminator"))?;
    let (name,email)=identity.rsplit_once(" <").ok_or_else(||invalid("invalid Git identity"))?;
    let z=zone.as_bytes();
    if z.len()!=5 || !matches!(z[0],b'+'|b'-') || !z[1..].iter().all(u8::is_ascii_digit){
        return Err(invalid("invalid Git timezone").into())
    }
    let hours: i32=zone[1..3].parse()?; let mins:i32=zone[3..5].parse()?;
    if hours>23 || mins>59{return Err(invalid("Git timezone out of range").into())}
    let tz_offset=(hours*60+mins)*if z[0]==b'-'{-1}else{1};
    let timestamp=epoch.parse::<i64>()?.checked_mul(1000).ok_or_else(||invalid("Git timestamp overflow"))?;
    Ok(Signature{name:name.into(),email:email.into(),timestamp:Timestamp{timestamp:MillisSinceEpoch(timestamp),tz_offset}})
}
fn expected_tree(items:&[TreeItem],objects:&BTreeMap<String,ObjectRecord>)->Result<Tree>{
    let mut entries=Vec::with_capacity(items.len());
    for item in items{
        let value=match item.mode{
            0o40000=>TreeValue::Tree(tree_id(record(objects,&item.oid)?)?),
            0o100644|0o100755=>TreeValue::File{id:file_id(record(objects,&item.oid)?)?,executable:item.mode==0o100755,copy_id:CopyId::placeholder()},
            0o120000=>{
                let rec=record(objects,&item.oid)?;
                let id=rec.symlink.as_deref().ok_or_else(||invalid("missing native symlink"))?;
                TreeValue::Symlink(SymlinkId::try_from_hex(id).ok_or_else(||invalid("invalid symlink ID"))?)
            },
            // Gitlinks are opaque external Git SHA-1 identifiers, not native commits.
            0o160000=>TreeValue::GitSubmodule(CommitId::from_bytes(&item.oid.bytes())),
            _=>return Err(invalid("unsupported mode").into())
        };
        entries.push((RepoPathComponentBuf::new(item.name.clone())?,value));
    }
    entries.sort_by(|a,b|a.0.cmp(&b.0));
    Ok(Tree::from_sorted_entries(entries))
}
async fn ensure_symlinks(store:&Arc<Store>,items:&[TreeItem],objects:&mut BTreeMap<String,ObjectRecord>)->Result<()>{
    for item in items.iter().filter(|i|i.mode==0o120000){
        let rec=objects.get_mut(item.oid.as_str()).ok_or_else(||invalid("missing symlink blob"))?;
        if rec.symlink.is_none(){
            if rec.size>MAX_SYMLINK{return Err(invalid("oversized symlink payload").into())}
            let mut reader=store.read_file(RepoPath::root(),&file_id(rec)?).await?;
            let mut bytes=Vec::new();reader.read_to_end(&mut bytes).await?;
            if bytes.len() as u64!=rec.size{return Err(invalid("symlink payload length mismatch").into())}
            let target=String::from_utf8(bytes)?;
            let id=store.write_symlink(RepoPath::root(),&target).await?;
            rec.symlink=Some(id.hex());
        }
    }
    Ok(())
}
fn expected_commit(store:&Arc<Store>,oid:&Oid,raw:&[u8],objects:&BTreeMap<String,ObjectRecord>)->Result<backend::Commit>{
    let f=parse_commit(raw)?;
    let mut parents=f.parents.iter().map(|p|commit_id(record(objects,p)?)).collect::<Result<Vec<_>>>()?;
    if parents.is_empty(){parents.push(store.root_commit_id().clone())}
    let len=store.change_id_length();
    if len!=16{return Err(invalid("unexpected native change ID length").into())}
    let change_id=ChangeId::from_bytes(&oid.bytes()[..len]);
    if &change_id==store.root_change_id(){return Err(invalid("Git change ID collides with synthetic root").into())}
    Ok(backend::Commit{
      parents,predecessors:vec![],root_tree:Merge::resolved(tree_id(record(objects,&f.tree)?)?),
      conflict_labels:Merge::resolved(String::new()),change_id,description:f.description,
      author:signature(&f.author)?,committer:signature(&f.committer)?,secure_sig:None,
    })
}
fn peel_commit(id:&Oid,objects:&BTreeMap<String,ObjectRecord>,meta:&BTreeMap<Oid,Vec<u8>>)->Result<Option<Oid>>{
    let mut id=id.clone();let mut seen=BTreeSet::new();
    loop{
        if !seen.insert(id.clone()){return Err(invalid("tag cycle").into())}
        match record(objects,&id)?.kind.as_str(){
            "commit"=>return Ok(Some(id)),
            "tag"=>id=tag_target(meta.get(&id).ok_or_else(||invalid("tag metadata missing"))?)?,
            "tree"|"blob"=>return Ok(None),
            _=>return Err(invalid("invalid tag target type").into())
        }
    }
}
fn mapped_refs(refs:&[SourceRef],objects:&BTreeMap<String,ObjectRecord>,meta:&BTreeMap<Oid,Vec<u8>>)->Result<Vec<RefRecord>>{
    // Native branch and tag names retain their ordinary names. Nonstandard
    // commit refs map to a distinct reserved bookmark namespace; all raw targets
    // (including blob/tree tags) are always retained verbatim in the manifest.
    let mut names=BTreeSet::new();let mut result=Vec::new();
    for r in refs{
        let peeled=peel_commit(&r.target,objects,meta)?;
        let (name,kind)=if peeled.is_some(){
            if let Some(name)=r.name.strip_prefix("refs/heads/"){(Some(name.to_owned()),Some("bookmark".to_owned()))}
            else if let Some(name)=r.name.strip_prefix("refs/tags/"){(Some(name.to_owned()),Some("tag".to_owned()))}
            else{(Some(format!("git-import/{}",r.name)),Some("bookmark".to_owned()))}
        }else{(None,None)};
        if r.name.starts_with("refs/heads/") && (r.kind!=Kind::Commit || peeled.is_none()){
            return Err(invalid("branch does not point directly to a commit").into())
        }
        if let (Some(n),Some(k))=(&name,&kind){
            if !names.insert((n.clone(),k.clone())){return Err(invalid("native ref namespace collision").into())}
        }
        result.push(RefRecord{name:r.name.clone(),target:r.target.as_str().into(),kind:r.kind.as_str().into(),symbolic_target:r.symbolic_target.clone(),
            peeled_commit:peeled.map(|p|p.as_str().to_owned()),native_name:name,native_kind:kind});
    }
    Ok(result)
}
fn verify_native_refs(repo:&Arc<ReadonlyRepo>,manifest:&Manifest)->Result<()>{
    for r in &manifest.refs{
        if let (Some(name),Some(kind),Some(peeled))=(&r.native_name,&r.native_kind,&r.peeled_commit){
            let id=commit_id(record(&manifest.objects,&Oid::parse(peeled)?)?)?;
            let actual=if kind=="tag"{repo.view().get_local_tag(RefName::new(name))}
                 else{repo.view().get_local_bookmark(RefName::new(name))};
            if actual!=&RefTarget::normal(id){return Err(invalid(format!("reference mapping mismatch: {}",r.name)).into())}
        }
    }
    Ok(())
}

pub(crate) async fn import(mirror:&Mirror,repo:Arc<ReadonlyRepo>,repo_path:&Path)->Result<Arc<ReadonlyRepo>>{
    let start=Instant::now();
    let refs=mirror.refs()?;let head=mirror.head()?;let head_symbolic=mirror.head_symbolic()?;let ordered=mirror.parent_first_commits()?;
    let ids=mirror.reachable_objects(&refs)?;
    let path=repo_path.join("store").join(STORE_DIR);
    fs::create_dir(&path)?; File::create(path.join("INCOMPLETE"))?.sync_all()?;
    let mut raw_stream=File::create(path.join("metadata.bin"))?;
    let store=repo.store().clone();
    let mut batch=mirror.batch()?;
    let mut meta=BTreeMap::new();let mut objects=BTreeMap::new();let mut total=0u64;
    // The Git batch stream is never fed a path or program from repository data.
    for id in &ids{
        let (kind,size)=batch.begin(id)?;
        let mut rec=ObjectRecord{kind:kind.as_str().into(),size,native:None,raw_offset:None,symlink:None};
        if kind==Kind::Blob{
            let mut reader=AllowStdIo::new(&mut batch);
            let native=store.write_file(RepoPath::root(),&mut reader).await?;
            rec.native=Some(native.hex());
        }else{
            let end=total.checked_add(size).ok_or_else(||invalid("metadata length overflow"))?;
            if end>MAX_METADATA{return Err(invalid("metadata exceeds experiment's bounded metadata budget").into())}
            let mut raw=vec![0;usize::try_from(size)?];batch.read_exact(&mut raw)?;
            raw_stream.write_all(&raw)?;rec.raw_offset=Some(total);total=end;
            meta.insert(id.clone(),raw);
        }
        batch.finish()?;objects.insert(id.as_str().to_owned(),rec);
    }
    raw_stream.sync_all()?;
    let mut trees=BTreeMap::new();
    for(id,raw)in &meta{
        if record(&objects,id)?.kind=="tree"{trees.insert(id.clone(),parse_tree(raw)?);}
    }
    // Bottom-up identity conversion. Bounded metadata in the initial experiment;
    // no entire revision is checked out or expanded into paths.
    while !trees.is_empty(){
        let ready:Vec<_>=trees.iter().filter(|(_,items)|items.iter().filter(|x|x.mode==0o40000)
            .all(|x|objects.get(x.oid.as_str()).is_some_and(|r|r.native.is_some()))).map(|(id,_)|id.clone()).collect();
        if ready.is_empty(){return Err(invalid("unresolved or cyclic tree dependencies").into())}
        for id in ready{
            let items=trees.remove(&id).unwrap();
            ensure_symlinks(&store,&items,&mut objects).await?;
            let tree=expected_tree(&items,&objects)?;
            let native=store.write_tree(RepoPath::root(),tree).await?;
            objects.get_mut(id.as_str()).unwrap().native=Some(native.id().hex());
        }
    }
    let mut change_ids=BTreeSet::new();let mut commits=Vec::with_capacity(ordered.len());
    for id in &ordered{
        let raw=meta.get(id).ok_or_else(||invalid("commit metadata absent"))?;
        let c=expected_commit(&store,id,raw,&objects)?;
        if !change_ids.insert(c.change_id.clone()){return Err(invalid("native change ID collision").into())}
        let native=store.write_commit(c,None).await?;
        objects.get_mut(id.as_str()).unwrap().native=Some(native.id().hex());
        commits.push(native);
    }
    if objects.values().any(|r|r.kind!="tag" && r.native.is_none()){
        return Err(invalid("unconverted reachable objects").into())
    }
    let mapped=mapped_refs(&refs,&objects,&meta)?;
    if refs!=mirror.refs()? || head!=mirror.head()? || head_symbolic!=mirror.head_symbolic()? || ids!=mirror.reachable_objects(&refs)?{
        return Err(invalid("source refs or object set changed during import").into())
    }
    let manifest=Manifest{schema:1,head:head.as_str().into(),head_symbolic,objects,refs:mapped,parent_first:ordered.iter().map(|i|i.as_str().to_owned()).collect()};
    let mut f=File::create(path.join("manifest.json"))?;
    serde_json::to_writer(&mut f,&manifest)?;f.write_all(b"\n")?;f.sync_all()?;
    File::open(&path)?.sync_all()?;
    let mut tx=repo.start_transaction();
    // Index every commit once; the transaction normalizes reachable heads.
    tx.repo_mut().add_heads(&commits).await?;
    for r in &manifest.refs{
        if let (Some(name),Some(kind),Some(peeled))=(&r.native_name,&r.native_kind,&r.peeled_commit){
            let id=commit_id(record(&manifest.objects,&Oid::parse(peeled)?)?)?;
            if kind=="tag"{tx.repo_mut().set_local_tag_target(RefName::new(name),RefTarget::normal(id));}
            else{tx.repo_mut().set_local_bookmark_target(RefName::new(name),RefTarget::normal(id));}
        }
    }
    let repo=tx.commit("Import complete Git history").await?;
    println!("IMPORT_WRITTEN: objects={} commits={} refs={} elapsed_seconds={:.6}",manifest.objects.len(),ordered.len(),manifest.refs.len(),start.elapsed().as_secs_f64());
    // Re-read the independent source using a fresh batch and every native
    // object. A failure leaves the marker in this disposable new repository.
    verify_inner(mirror,&repo,&path,&manifest).await?;
    fs::remove_file(path.join("INCOMPLETE"))?;File::open(&path)?.sync_all()?;
    println!("IMPORT_COMPLETE: verified history is available");
    Ok(repo)
}
async fn verify_inner(mirror:&Mirror,repo:&Arc<ReadonlyRepo>,path:&Path,manifest:&Manifest)->Result<()>{
    let start=Instant::now();
    if manifest.schema!=1{return Err(invalid("unknown import manifest version").into())}
    let refs=mirror.refs()?;let head=mirror.head()?;let head_symbolic=mirror.head_symbolic()?;
    let ids=mirror.reachable_objects(&refs)?;
    let ordered=mirror.parent_first_commits()?;
    if manifest.head!=head.as_str() || manifest.head_symbolic!=head_symbolic || manifest.parent_first!=ordered.iter().map(|i|i.as_str().to_owned()).collect::<Vec<_>>() ||
       ids.iter().map(|i|i.as_str()).ne(manifest.objects.keys().map(String::as_str)){
        return Err(invalid("source history manifest mismatch").into())
    }
    let store=repo.store();let mut batch=mirror.batch()?;
    let mut raw_file=File::open(path.join("metadata.bin"))?;
    let mut raw_offset=0u64;let mut meta=BTreeMap::new();
    let mut source_buf=[0u8;64*1024];let mut native_buf=[0u8;64*1024];
    let mut blobs=0u64;let mut blob_bytes=0u64;let mut tree_count=0;let mut commit_count=0;let mut gitlinks=0u64;
    for id in &ids{
        let (kind,size)=batch.begin(id)?;
        let rec=record(&manifest.objects,id)?;
        if rec.kind!=kind.as_str() || rec.size!=size{return Err(invalid("object metadata mismatch").into())}
        if kind==Kind::Blob{
            let mut reader=store.read_file(RepoPath::root(),&file_id(rec)?).await?;
            let mut remaining=size;
            while remaining>0{
                let n=remaining.min(source_buf.len() as u64) as usize;
                batch.read_exact(&mut source_buf[..n])?;reader.read_exact(&mut native_buf[..n]).await?;
                if source_buf[..n]!=native_buf[..n]{return Err(invalid("native blob bytes mismatch").into())}
                remaining-=n as u64;
            }
            if reader.read(&mut native_buf[..1]).await?!=0{return Err(invalid("native blob has trailing bytes").into())}
            if let Some(sid)=&rec.symlink{
                if size>MAX_SYMLINK{return Err(invalid("oversized symlink payload").into())}
                let sid=SymlinkId::try_from_hex(sid).ok_or_else(||invalid("invalid symlink ID"))?;
                let target=store.read_symlink(RepoPath::root(),&sid).await?;
                let mut original=store.read_file(RepoPath::root(),&file_id(rec)?).await?;
                let mut bytes=vec![];original.read_to_end(&mut bytes).await?;
                if target.as_bytes()!=bytes{return Err(invalid("native symlink target mismatch").into())}
            }
            blobs+=1;blob_bytes=blob_bytes.checked_add(size).ok_or_else(||invalid("blob size overflow"))?;
        }else{
            let end=raw_offset.checked_add(size).ok_or_else(||invalid("metadata overflow"))?;
            if end>MAX_METADATA || rec.raw_offset!=Some(raw_offset){return Err(invalid("invalid raw metadata offset").into())}
            let mut raw=vec![0;usize::try_from(size)?];
            let mut saved=vec![0;raw.len()];
            batch.read_exact(&mut raw)?;raw_file.seek(SeekFrom::Start(raw_offset))?;raw_file.read_exact(&mut saved)?;
            if raw!=saved{return Err(invalid("original Git metadata bytes mismatch").into())}
            raw_offset=end;
            if kind==Kind::Tree{
                let parsed=parse_tree(&raw)?;
                gitlinks+=parsed.iter().filter(|item|item.mode==0o160000).count() as u64;
                let expected=expected_tree(&parsed,&manifest.objects)?;
                let tree=store.get_tree(RepoPathBuf::root(),&tree_id(rec)?).await?;
                if tree.data()!=&expected{return Err(invalid("native tree entries/modes mismatch").into())}
                tree_count+=1;
            }else if kind==Kind::Commit{
                let expected=expected_commit(store,id,&raw,&manifest.objects)?;
                let c=store.get_commit_async(&commit_id(rec)?).await?;
                if !repo.index().has_id(c.id()).await? || c.store_commit().as_ref()!=&expected{return Err(invalid("native commit DAG or metadata mismatch").into())}
                commit_count+=1;
            }
            meta.insert(id.clone(),raw);
        }
        batch.finish()?;
    }
    if raw_file.metadata()?.len()!=raw_offset{return Err(invalid("trailing raw metadata").into())}
    if mapped_refs(&refs,&manifest.objects,&meta)?!=manifest.refs{return Err(invalid("ref translation mismatch").into())}
    verify_native_refs(repo,manifest)?;
    if refs!=mirror.refs()? || head!=mirror.head()? || head_symbolic!=mirror.head_symbolic()? || ids!=mirror.reachable_objects(&refs)?{
        return Err(invalid("Git source changed during verification").into())
    }
    println!("VERIFY_PASS: blobs={blobs} blob_bytes={blob_bytes} trees={tree_count} commits={commit_count} refs={} raw_metadata_bytes={raw_offset} gitlink_entries={gitlinks} elapsed_seconds={:.6}",manifest.refs.len(),start.elapsed().as_secs_f64());
    Ok(())
}
pub(crate) async fn verify(mirror:&Mirror,repo:&Arc<ReadonlyRepo>,repo_path:&Path)->Result<()>{
    let path=repo_path.join("store").join(STORE_DIR);
    if path.join("INCOMPLETE").exists(){return Err(invalid("import did not finish qualification").into())}
    let manifest:Manifest=serde_json::from_reader(File::open(path.join("manifest.json"))?)?;
    verify_inner(mirror,repo,&path,&manifest).await
}

#[cfg(test)]
mod tests{
  use super::*;
  #[test]fn identity_timestamp(){
     let s=signature("A Person <a@example.invalid> 123 -0730").unwrap();
     assert_eq!(s.name,"A Person");assert_eq!(s.timestamp.timestamp.0,123000);assert_eq!(s.timestamp.tz_offset,-450);
     assert!(signature("A <a> 123 +9999").is_err());
  }
}
