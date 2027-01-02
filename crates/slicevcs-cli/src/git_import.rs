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
    // Optional additive baseline for schema-1 imports created by this version.
    // Old manifests cannot distinguish the pre-import infrastructure head.
    #[serde(default)]
    initial_native_heads: Option<Vec<String>>,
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
    // Record only the initial native infrastructure commits, before adding
    // imported history to the published view. Needed to distinguish later
    // anonymous native heads from the original empty workspace.
    let initial_native_heads=repo.view().heads().iter().chain(repo.view().wc_commit_ids().values())
        .map(|id|id.hex()).collect::<BTreeSet<_>>().into_iter().collect();
    let manifest=Manifest{schema:1,head:head.as_str().into(),head_symbolic,objects,refs:mapped,parent_first:ordered.iter().map(|i|i.as_str().to_owned()).collect(),
        initial_native_heads:Some(initial_native_heads)};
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

// Lossless export is deliberately limited to a completed, frozen Git import.
// Raw Git metadata is never synthesized from native commit objects; doing
// so would change original object IDs, signatures, or ordered ancestry.
fn git_command(path: &Path) -> std::process::Command {
    let mut command=crate::git_source::isolated_git();
    command.arg("--no-replace-objects").arg("--git-dir").arg(path);
    command
}
fn git_status(path:&Path,args:&[&str])->Result<()> {
    let output=git_command(path).args(args).output()?;
    if !output.status.success(){
        return Err(invalid(format!("Git {} failed: {}",args[0],String::from_utf8_lossy(&output.stderr))).into());
    }
    Ok(())
}
struct ExportChild(std::process::Child);
impl Drop for ExportChild {
    fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}
}
// Stream each blob or raw metadata object into Git itself. No worktree,
// temporary uncompressed blob, or in-memory object-sized allocation.
async fn export_object(path:&Path,oid:&Oid,kind:&str,size:u64,
    reader:&mut (dyn futures::AsyncRead+Unpin))->Result<()> {
    use std::process::Stdio;
    if !matches!(kind,"blob"|"tree"|"commit"|"tag"){return Err(invalid("unknown imported object kind").into());}
    let mut child=ExportChild(git_command(path).args(["hash-object","-w","--stdin","-t",kind])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?);
    let mut input=child.0.stdin.take().ok_or_else(||invalid("missing Git hash-object input"))?;
    let mut buffer=[0u8;64*1024];
    let mut remaining=size;
    while remaining>0{
        let n=remaining.min(buffer.len() as u64) as usize;
        reader.read_exact(&mut buffer[..n]).await?;
        input.write_all(&buffer[..n])?;
        remaining-=n as u64;
    }
    if reader.read(&mut buffer[..1]).await?!=0{return Err(invalid("native object has trailing bytes").into());}
    drop(input);
    let mut stdout=child.0.stdout.take().ok_or_else(||invalid("missing Git hash-object output"))?;
    let mut id=String::new();
    stdout.by_ref().take(42).read_to_string(&mut id)?;
    let mut extra=[0u8;1];
    if stdout.read(&mut extra)?!=0{return Err(invalid("oversized Git object ID response").into());}
    let status=child.0.wait()?;
    if !status.success() || id!=format!("{}\n",oid.as_str()){
        return Err(invalid(format!("Git object identity mismatch for {}",oid.as_str())).into());
    }
    Ok(())
}

fn ref_name(path:&Path,name:&str)->Result<()> {
    if !name.starts_with("refs/"){return Err(invalid("expected full Git reference name").into());}
    git_status(path,&["check-ref-format",name])
}
fn validate_export_refs(path:&Path,manifest:&Manifest)->Result<()> {
    let mut names=BTreeSet::new();
    let mut refs=BTreeMap::new();
    for r in &manifest.refs{
        ref_name(path,&r.name)?;
        if !names.insert(&r.name){return Err(invalid("duplicate imported ref").into());}
        let id=Oid::parse(&r.target)?;
        if record(&manifest.objects,&id)?.kind!=r.kind{return Err(invalid("ref target kind mismatch").into());}
        refs.insert(r.name.as_str(),r);
    }
    for r in &manifest.refs{
        let mut current=r;
        let mut seen=BTreeSet::new();
        while let Some(next)=&current.symbolic_target{
            if !seen.insert(current.name.as_str()){return Err(invalid("symbolic ref cycle").into());}
            ref_name(path,next)?;
            current=refs.get(next.as_str()).copied().ok_or_else(||invalid("symbolic target was not captured by import"))?;
            if current.target!=r.target{return Err(invalid("symbolic ref resolved target mismatch").into());}
        }
    }
    let head=Oid::parse(&manifest.head)?;
    if record(&manifest.objects,&head)?.kind!="commit"{return Err(invalid("HEAD must be an imported commit").into());}
    if let Some(name)=&manifest.head_symbolic{
        ref_name(path,name)?;
        if refs.get(name.as_str()).is_none_or(|r|r.target!=manifest.head){
            return Err(invalid("HEAD symbolic target was not captured by import").into());
        }
    }
    Ok(())
}

// Extra local native refs must never be silently truncated. New import
// manifests record the initial native infrastructure commits, allowing a
// strict check of currently visible anonymous native heads as well. Old
// schema-1 imports lack this baseline; the required imported-only opt-in
// and explicit reporting are retained for them, never an all-history claim.
fn check_export_scope(repo:&Arc<ReadonlyRepo>,manifest:&Manifest)->Result<()> {
    verify_native_refs(repo,manifest)?;
    let expected_bookmarks:BTreeSet<_>=manifest.refs.iter().filter(|r|r.native_kind.as_deref()==Some("bookmark"))
        .filter_map(|r|r.native_name.as_deref()).collect();
    let expected_tags:BTreeSet<_>=manifest.refs.iter().filter(|r|r.native_kind.as_deref()==Some("tag"))
        .filter_map(|r|r.native_name.as_deref()).collect();
    let extra_bookmarks:Vec<_>=repo.view().local_bookmarks().filter(|(name,_)|!expected_bookmarks.contains(name.as_str()))
        .map(|(name,_)|name.as_str()).collect();
    let extra_tags:Vec<_>=repo.view().local_tags().filter(|(name,_)|!expected_tags.contains(name.as_str()))
        .map(|(name,_)|name.as_str()).collect();
    if !extra_bookmarks.is_empty() || !extra_tags.is_empty(){
        return Err(invalid(format!("Native-only local refs cannot be exported: bookmarks={extra_bookmarks:?} tags={extra_tags:?}")).into());
    }
    let imported:BTreeSet<_>=manifest.objects.values().filter(|r|r.kind=="commit")
        .map(commit_id).collect::<Result<Vec<_>>>()?.into_iter().map(|id|id.hex()).collect();
    let mut nonimported:BTreeSet<_>=repo.view().heads().iter().map(|id|id.hex())
        .filter(|id|!imported.contains(id)).collect();
    let native_head_count=nonimported.len();
    let baseline_recorded=manifest.initial_native_heads.is_some();
    if let Some(initial)=&manifest.initial_native_heads{
        for id in initial{
            let value=CommitId::try_from_hex(id).filter(|value|value.hex()==*id && value.as_bytes().len()==repo.store().commit_id_length())
                .ok_or_else(||invalid("invalid initial native head ID in import manifest"))?;
            nonimported.remove(&value.hex());
        }
        if !nonimported.is_empty(){
            let preview:Vec<_>=nonimported.iter().take(32).collect();
            return Err(invalid(format!("Native-only published heads cannot be exported: count={} IDs={preview:?}",nonimported.len())).into());
        }
    }
    let preview:Vec<_>=nonimported.iter().take(32).collect();
    println!("EXPORT_SCOPE: imported_history_only=true imported_commits={} recorded_git_refs={} native_nonimported_heads={} initial_baseline_recorded={} unclassified_native_heads={} unclassified_ids={preview:?} native_workspaces={} native_remote_bookmarks={} native_remote_tags={} uncommitted_worktree=excluded_uninspected",
        imported.len(),manifest.refs.len(),native_head_count,baseline_recorded,nonimported.len(),repo.view().wc_commit_ids().len(),
        repo.view().all_remote_bookmarks().count(),repo.view().all_remote_tags().count());
    Ok(())
}

/// Reconstruct the exact object IDs and recorded ref topology of a completed
/// imported SHA-1 mirror. The current native ref mappings must still match
/// that frozen import; arbitrary native commits have no original Git ID.
pub(crate) async fn export(repo:&Arc<ReadonlyRepo>,repo_path:&Path,destination:&Path)->Result<()> {
    let start=Instant::now();
    let path=repo_path.join("store").join(STORE_DIR);
    // Missing/corrupt marker metadata must not be treated as successful import.
    match fs::symlink_metadata(path.join("INCOMPLETE")){
        Ok(_)=>return Err(invalid("import did not finish qualification").into()),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(e.into()),
    }
    let manifest:Manifest=serde_json::from_reader(File::open(path.join("manifest.json"))?)?;
    if manifest.schema!=1{return Err(invalid("unknown import manifest version").into());}
    check_export_scope(repo,&manifest)?;
    // Validate the bounded original metadata stream before creating output.
    let mut raw=File::open(path.join("metadata.bin"))?;
    let metadata_len=raw.metadata()?.len();
    if metadata_len>MAX_METADATA{return Err(invalid("metadata budget exceeded").into());}
    let mut offset=0u64;
    for (name,r) in &manifest.objects{
        Oid::parse(name)?;
        if r.kind=="blob"{
            file_id(r)?;
            if r.raw_offset.is_some(){return Err(invalid("blob unexpectedly has raw metadata").into());}
        }else{
            if !matches!(r.kind.as_str(),"tree"|"commit"|"tag") || r.raw_offset!=Some(offset){
                return Err(invalid("invalid raw metadata record").into());
            }
            offset=offset.checked_add(r.size).ok_or_else(||invalid("metadata length overflow"))?;
            if offset>metadata_len{return Err(invalid("truncated metadata stream").into());}
        }
    }
    if offset!=metadata_len{return Err(invalid("trailing metadata bytes").into());}
    // Reserve a never-existing destination. A partial export is explicitly
    // marked; no existing repository or directory may ever be overwritten.
    fs::create_dir(destination)?;
    let incomplete=destination.join("EXPORT_INCOMPLETE");
    File::create(&incomplete)?.sync_all()?;
    File::open(destination)?.sync_all()?;
    let output=crate::git_source::isolated_git().args(["init","--bare","--object-format=sha1","--template="])
        .arg(destination).output()?;
    if !output.status.success(){return Err(invalid(format!("Git init failed: {}",String::from_utf8_lossy(&output.stderr))).into());}
    validate_export_refs(destination,&manifest)?;
    let store=repo.store();
    let mut total=0u64;
    for (id,record) in &manifest.objects{
        let oid=Oid::parse(id)?;
        if record.kind=="blob"{
            let mut reader=store.read_file(RepoPath::root(),&file_id(record)?).await?;
            export_object(destination,&oid,"blob",record.size,&mut reader).await?;
        }else{
            raw.seek(SeekFrom::Start(record.raw_offset.ok_or_else(||invalid("metadata offset absent"))?))?;
            let mut reader=AllowStdIo::new((&mut raw).take(record.size));
            export_object(destination,&oid,&record.kind,record.size,&mut reader).await?;
        }
        total=total.checked_add(record.size).ok_or_else(||invalid("object byte count overflow"))?;
    }
    // All objects exist before any ref is installed. First write direct
    // refs, then symbolic names, then the imported HEAD. No dereferencing
    // of a symbolic destination can overwrite another reference.
    for r in &manifest.refs{
        if r.symbolic_target.is_none(){git_status(destination,&["update-ref","--no-deref",&r.name,&r.target])?;}
    }
    for r in &manifest.refs{
        if let Some(target)=&r.symbolic_target{git_status(destination,&["symbolic-ref",&r.name,target])?;}
    }
    match &manifest.head_symbolic{
        Some(target)=>git_status(destination,&["symbolic-ref","HEAD",target])?,
        None=>git_status(destination,&["update-ref","--no-deref","HEAD",&manifest.head])?,
    }
    // Reopen the reconstructed mirror with independent Git reads, fsck and
    // the original importer verifier: all OIDs, ordered parent DAG, refs,
    // raw metadata, native tree modes/gitlinks and every blob byte.
    let mirror=Mirror::open(destination)?;
    verify_inner(&mirror,repo,&path,&manifest).await?;
    fs::remove_file(incomplete)?;
    File::open(destination)?.sync_all()?;
    println!("EXPORT_COMPLETE: objects={} refs={} raw_bytes={} elapsed_seconds={:.6}",manifest.objects.len(),manifest.refs.len(),total,start.elapsed().as_secs_f64());
    Ok(())
}


// Per-selected-history original Git materialization for the native bridge.
// Unlike frozen export this neither reads nor writes imported refs. In
// particular, objects reachable only from unrelated refs are not exported.
pub(crate) struct OriginalHistory {
    manifest: Manifest,
    raw: File,
    commits: BTreeMap<CommitId, Oid>,
}
impl OriginalHistory {
    pub(crate) fn open(repo_path: &Path) -> Result<Option<Self>> {
        let path=repo_path.join("store").join(STORE_DIR);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(None),
            Err(e)=>return Err(e.into()),
            Ok(m) if !m.is_dir() || m.file_type().is_symlink()=>return Err(invalid("invalid import metadata directory").into()),
            Ok(_)=>{}
        }
        match fs::symlink_metadata(path.join("INCOMPLETE")) {
            Ok(_)=>return Err(invalid("incomplete import").into()),
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.into()),
        }
        let manifest_file=File::open(path.join("manifest.json"))?;
        if manifest_file.metadata()?.len()>MAX_METADATA{return Err(invalid("import manifest too large").into())}
        let manifest:Manifest=serde_json::from_reader(manifest_file)?;
        if manifest.schema!=1{return Err(invalid("unknown import schema").into())}
        let raw=File::open(path.join("metadata.bin"))?;
        let len=raw.metadata()?.len();
        if len>MAX_METADATA{return Err(invalid("import metadata too large").into())}
        let mut offset=0u64;
        let mut commits=BTreeMap::new();
        for(name,r)in &manifest.objects{
            let oid=Oid::parse(name)?;
            if r.kind=="blob"{
                file_id(r)?;
                if r.raw_offset.is_some(){return Err(invalid("unexpected blob metadata").into())}
            }else{
                if !matches!(r.kind.as_str(),"tree"|"commit"|"tag") || r.raw_offset!=Some(offset){
                    return Err(invalid("invalid imported metadata record").into())
                }
                offset=offset.checked_add(r.size).filter(|&v|v<=len).ok_or_else(||invalid("invalid imported metadata bounds"))?;
                if r.kind=="commit" && commits.insert(commit_id(r)?,oid).is_some(){
                    return Err(invalid("ambiguous native-to-original Git commit identity").into());
                }
            }
        }
        if offset!=len{return Err(invalid("trailing imported metadata").into())}
        Ok(Some(Self{manifest,raw,commits}))
    }
    pub(crate) fn contains(&self,id:&CommitId)->bool{self.commits.contains_key(id)}
    /// Export the original commit and tree bytes, preserving original SHA-1
    /// even for annotated headers/signatures. Parents have already been
    /// materialized by the native bridge. Do not emit tags or other refs.
    /// Validate original metadata against native typed objects before writing.
    pub(crate) async fn materialize_commit(&mut self,store:&Arc<Store>,destination:&Path,
        id:&CommitId,native_commit:&backend::Commit,parents:&[Oid],tree_cache:&mut BTreeSet<Oid>,
        file_map:&mut BTreeMap<String,String>, symlink_map:&mut BTreeMap<String,String>,remaining:&mut Option<u64>)->Result<Oid>{
        let oid=self.commits.get(id).ok_or_else(||invalid("unmapped imported commit"))?.clone();
        let commit_raw=self.read_raw(&oid)?;
        if &expected_commit(store,&oid,&commit_raw,&self.manifest.objects)?!=native_commit{
            return Err(invalid("preserved commit differs from native commit").into());
        }
        let fields=parse_commit(&commit_raw)?;
        if fields.parents.as_slice()!=parents{return Err(invalid("original parent OIDs mismatch").into())}
        let mut todo=vec![fields.tree];
        while let Some(tree)=todo.pop(){
            if !tree_cache.insert(tree.clone()){continue;}
            if tree_cache.len()>1_000_000{return Err(invalid("imported tree count limit exceeded").into())}
            let raw=self.read_raw(&tree)?;
            let items=parse_tree(&raw)?;
            let expected=expected_tree(&items,&self.manifest.objects)?;
            let expected_id=tree_id(record(&self.manifest.objects,&tree)?)?;
            if expected_id.as_bytes()!=&jj_core::content_hash::blake2b_hash(&expected)[..]{return Err(invalid("imported native tree identity mismatch").into())}
            let native=store.get_tree(RepoPathBuf::root(),&expected_id).await?;
            if native.data()!=&expected{return Err(invalid("preserved original tree differs from native tree").into())}
            for item in items{
                match item.mode{
                    0o40000=>todo.push(item.oid),
                    0o160000=>{}, // Opaque external gitlink, never dereference.
                    _=>{
                        let r=record(&self.manifest.objects,&item.oid)?;
                        let native_file=file_id(r)?;
                        if file_map.get(&native_file.hex()).map(String::as_str)!=Some(item.oid.as_str()){
                            let mut reader=store.read_file(RepoPath::root(),&native_file).await?;
                            crate::native_git::consume_stage_bytes(remaining,r.size)?;
                            export_object(destination,&item.oid,"blob",r.size,&mut reader).await?;
                            file_map.insert(native_file.hex(),item.oid.as_str().to_owned());
                        }
                        if item.mode==0o120000 {
                            let sid=SymlinkId::try_from_hex(r.symlink.as_deref().ok_or_else(||invalid("missing symlink ID"))?)
                                .ok_or_else(||invalid("invalid symlink ID"))?;
                            let target=store.read_symlink(RepoPath::root(),&sid).await?;
                            if target.len() as u64!=r.size || r.size>MAX_SYMLINK{
                                return Err(invalid("preserved original symlink length mismatch").into());
                            }
                            let mut reader=futures::io::Cursor::new(target.into_bytes());
                            crate::native_git::consume_stage_bytes(remaining,r.size)?;
                            export_object(destination,&item.oid,"blob",r.size,&mut reader).await?;
                            symlink_map.insert(sid.hex(),item.oid.as_str().to_owned());
                        }
                    }
                }
            }
            let size=raw.len() as u64;
            let mut reader=futures::io::Cursor::new(raw);
            crate::native_git::consume_stage_bytes(remaining,size)?;
            export_object(destination,&tree,"tree",size,&mut reader).await?;
        }
        let size=commit_raw.len() as u64;
        let mut reader=futures::io::Cursor::new(commit_raw);
        crate::native_git::consume_stage_bytes(remaining,size)?;
        export_object(destination,&oid,"commit",size,&mut reader).await?;
        Ok(oid)
    }
    fn read_raw(&mut self,oid:&Oid)->Result<Vec<u8>>{
        let r=record(&self.manifest.objects,oid)?;
        let offset=r.raw_offset.ok_or_else(||invalid("missing original metadata"))?;
        let mut bytes=vec![0;usize::try_from(r.size)?];
        self.raw.seek(SeekFrom::Start(offset))?;
        self.raw.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests{
  use super::*;
  #[test]fn identity_timestamp(){
     let s=signature("A Person <a@example.invalid> 123 -0730").unwrap();
     assert_eq!(s.name,"A Person");assert_eq!(s.timestamp.timestamp.0,123000);assert_eq!(s.timestamp.tz_offset,-450);
     assert!(signature("A <a> 123 +9999").is_err());
  }
  use std::{path::PathBuf,process::Stdio};
  use futures::executor::block_on;
  use jj_lib::{local_working_copy::LocalWorkingCopyFactory,workspace::Workspace};

  fn git(dir:&Path,args:&[&str],input:&[u8])->String{
     let mut child=git_command(dir).args(["-c","user.name=Fixture","-c","user.email=fixture@example.invalid"]).args(args)
         .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
     child.stdin.take().unwrap().write_all(input).unwrap();
     let output=child.wait_with_output().unwrap();
     assert!(output.status.success(),"{args:?}");
     String::from_utf8(output.stdout).unwrap().trim().to_owned()
  }
  fn bare(path:&Path){
     assert!(crate::git_source::isolated_git().args(["init","-q","--bare","--object-format=sha1","--template=","-b","main"])
         .arg(path).status().unwrap().success());
  }
  // Two commits with a file, a symlink, a folder and a tag, and their import.
  struct Imported{temp:tempfile::TempDir,source:PathBuf,workspace:Workspace,repo:Arc<ReadonlyRepo>,commits:[String;2]}
  impl Imported{
     fn new()->Self{
         let temp=tempfile::tempdir().unwrap();let source=temp.path().join("source.git");bare(&source);
         let blob=|bytes:&[u8]|git(&source,&["hash-object","-w","--stdin"],bytes);
         let tree=|text:String|git(&source,&["mktree"],text.as_bytes());
         let (one,two,link)=(blob(b"one\n"),blob(b"two\n"),blob(b"file.txt"));
         let sub=tree(format!("100755 blob {one}\tinner.sh\n"));
         let root=|file:&str|tree(format!("100644 blob {file}\tfile.txt\n120000 blob {link}\tlink\n040000 tree {sub}\tsub\n"));
         let (first,second)=(root(&one),root(&two));
         let base=git(&source,&["commit-tree",&first,"-m","base"],b"");
         let tip=git(&source,&["commit-tree",&second,"-p",&base,"-m","tip"],b"");
         git(&source,&["update-ref","refs/heads/main",&tip],b"");
         git(&source,&["tag","-a","v1","-m","tag",&base],b"");
         let root=temp.path().join("native");fs::create_dir(&root).unwrap();
         let (workspace,repo)=block_on(crate::native_ignore_tests::fixture(&root,&LocalWorkingCopyFactory{}));
         let repo=block_on(import(&Mirror::open(&source).unwrap(),repo,workspace.repo_path())).unwrap();
         Self{temp,source,workspace,repo,commits:[base,tip]}
     }
     fn data(&self)->PathBuf{self.workspace.repo_path().join("store").join(STORE_DIR)}
     fn export(&self,name:&str)->(PathBuf,Option<String>){
         let path=self.temp.path().join(name);
         let error=block_on(export(&self.repo,self.workspace.repo_path(),&path)).err().map(|e|e.to_string());
         (path,error)
     }
     fn open_error(&self)->String{OriginalHistory::open(self.workspace.repo_path()).err().unwrap().to_string()}
     // Runs `check` with a changed manifest, and puts the manifest back.
     fn altered(&self,change:impl FnOnce(&mut serde_json::Value),check:impl FnOnce()){
         let path=self.data().join("manifest.json");let valid=fs::read(&path).unwrap();
         let mut value:serde_json::Value=serde_json::from_slice(&valid).unwrap();change(&mut value);
         let bytes=serde_json::to_vec(&value).unwrap();fs::write(&path,&bytes).unwrap();
         check();
         assert_eq!(fs::read(&path).unwrap(),bytes);fs::write(&path,valid).unwrap();
     }
     fn exports_original(&self,name:&str){
         let (path,error)=self.export(name);assert_eq!(error,None);
         for name in ["refs/heads/main","refs/tags/v1","HEAD"]{
             assert_eq!(git(&path,&["rev-parse",name],b""),git(&self.source,&["rev-parse",name],b""));
         }
     }
  }

  #[test]fn changed_import_data_is_refused_before_export(){
     let i=Imported::new();let [base,tip]=&i.commits;
     i.exports_original("good.git");
     let refused=|text:&str|{
         let (path,error)=i.export("refused.git");let error=error.unwrap();
         assert!(error.contains(text),"{error}");assert!(!path.exists());
     };
     i.altered(|m|{m["objects"][base]["raw_offset"]=1_000_000.into();},||{
         refused("invalid raw metadata record");
         assert_eq!(i.open_error(),"invalid imported metadata record");
     });
     // Two Git commits with one native commit: the original ID is not known.
     i.altered(|m|{m["objects"][base]["native"]=m["objects"][tip]["native"].clone();},||{
         assert_eq!(i.open_error(),"ambiguous native-to-original Git commit identity");
     });
     i.altered(|m|{m["initial_native_heads"]=serde_json::json!(["not-hex"]);},||{
         refused("invalid initial native head ID in import manifest");
     });
     // Imports of an earlier version have no list of initial heads.
     i.altered(|m|{m["initial_native_heads"]=serde_json::Value::Null;},||i.exports_original("earlier.git"));
     // These are found after Git has made the destination. It stays marked.
     for (name,key,value,text) in [
         ("head.git","head_symbolic","refs/heads/absent","HEAD symbolic target was not captured by import"),
         ("name.git","refs","refs/heads/bad..name","Git check-ref-format failed"),
     ]{
         i.altered(|m|{if key=="refs"{m["refs"][0]["name"]=value.into();}else{m[key]=value.into();}},||{
             let (path,error)=i.export(name);let error=error.unwrap();
             assert!(error.contains(text),"{error}");
             assert!(path.join("EXPORT_INCOMPLETE").exists());
             assert_eq!(git(&path,&["for-each-ref"],b""),"");
         });
     }
     let marker=i.data().join("INCOMPLETE");fs::write(&marker,b"").unwrap();
     refused("import did not finish qualification");
     assert_eq!(i.open_error(),"incomplete import");
     fs::remove_file(marker).unwrap();
     i.exports_original("last.git");
  }

  #[test]fn native_tag_and_new_source_commit_are_refused(){
     let mut i=Imported::new();
     let mirror=Mirror::open(&i.source).unwrap();
     block_on(verify(&mirror,&i.repo,i.workspace.repo_path())).unwrap();
     let [base,tip]=i.commits.clone();
     git(&i.source,&["update-ref","refs/heads/extra",&git(&i.source,&["commit-tree",&format!("{tip}^{{tree}}"),"-p",&tip,"-m","extra"],b"")],b"");
     let error=block_on(verify(&mirror,&i.repo,i.workspace.repo_path())).unwrap_err().to_string();
     assert_eq!(error,"source history manifest mismatch");
     let native=OriginalHistory::open(i.workspace.repo_path()).unwrap().unwrap().commits.into_iter()
         .find(|(_,oid)|oid.as_str()==base).unwrap().0;
     let mut tx=i.repo.start_transaction();
     tx.repo_mut().set_local_tag_target(RefName::new("native-only"),RefTarget::normal(native));
     i.repo=block_on(tx.commit("tag")).unwrap();
     let (path,error)=i.export("refused.git");let error=error.unwrap();
     assert!(error.contains("Native-only local refs cannot be exported")&&error.contains("native-only"),"{error}");
     assert!(!path.exists());
  }

  #[test]fn original_commit_is_written_only_for_an_equal_native_commit(){
     let i=Imported::new();let destination=i.temp.path().join("selected.git");bare(&destination);
     let mut history=OriginalHistory::open(i.workspace.repo_path()).unwrap().unwrap();
     let base=Oid::parse(&i.commits[0]).unwrap();
     let id=history.commits.iter().find(|(_,oid)|**oid==base).unwrap().0.clone();
     assert!(history.contains(&id));
     let store=i.repo.store().clone();
     let commit=store.get_commit(&id).unwrap().store_commit().as_ref().clone();
     let mut materialize=|commit:&backend::Commit|block_on(history.materialize_commit(&store,&destination,&id,commit,&[],
         &mut BTreeSet::new(),&mut BTreeMap::new(),&mut BTreeMap::new(),&mut None)).map_err(|e|e.to_string());
     let changed=backend::Commit{description:"changed".into(),..commit.clone()};
     assert_eq!(materialize(&changed).unwrap_err(),"preserved commit differs from native commit");
     assert_eq!(git(&destination,&["count-objects"],b""),"0 objects, 0 kilobytes");
     assert_eq!(materialize(&commit).unwrap(),base);
     // The commit, its two trees, the file and the symlink: no other commit or tag.
     assert!(git(&destination,&["count-objects"],b"").starts_with("5 objects"));
     assert_eq!(git(&destination,&["ls-tree","-r",base.as_str()],b""),git(&i.source,&["ls-tree","-r",base.as_str()],b""));
  }

  #[test]fn damaged_store_paths_are_errors(){
     let temp=tempfile::tempdir().unwrap();
     fs::create_dir(temp.path().join("store")).unwrap();
     assert!(OriginalHistory::open(temp.path()).unwrap().is_none());
     fs::write(temp.path().join("store").join(STORE_DIR),b"").unwrap();
     assert_eq!(OriginalHistory::open(temp.path()).err().unwrap().to_string(),"invalid import metadata directory");
     // Not the same as a repository without an import.
     fs::write(temp.path().join("file"),b"").unwrap();
     let store=temp.path().join("other");fs::create_dir(&store).unwrap();fs::write(store.join("store"),b"").unwrap();
     assert!(OriginalHistory::open(&store).is_err());
  }

  #[test]fn unknown_git_values_are_refused(){
     for zone in ["+00","UTC00","+0x00"]{
         let error=signature(&format!("A <a> 1 {zone}")).unwrap_err().to_string();
         assert_eq!(error,"invalid Git timezone","{zone}");
     }
     let oid=Oid::parse(&"12".repeat(20)).unwrap();
     let item=TreeItem{mode:0o100600,name:"file".into(),oid:oid.clone()};
     assert_eq!(expected_tree(&[item],&BTreeMap::new()).unwrap_err().to_string(),"unsupported mode");
     let objects=|kind:&str|BTreeMap::from([(oid.as_str().to_owned(),
         ObjectRecord{kind:kind.into(),size:0,native:None,raw_offset:None,symlink:None})]);
     assert_eq!(peel_commit(&oid,&objects("note"),&BTreeMap::new()).unwrap_err().to_string(),"invalid tag target type");
     let branch=SourceRef{name:"refs/heads/main".into(),target:oid.clone(),kind:Kind::Blob,symbolic_target:None};
     assert_eq!(mapped_refs(&[branch],&objects("blob"),&BTreeMap::new()).unwrap_err().to_string(),
         "branch does not point directly to a commit");
  }
}
