//! Standard Git-ignore projection. Evaluate only immutable committed rules
//! using Git itself, never a mutable workspace, global excludes, destination
//! configuration, clean filters, or hooks. Existing Git parent entries are
//! tracked even if a new rule matches them. Never stream excluded payloads.
use super::*;

fn path_join(parent:&str,name:&str)->String{
    if parent.is_empty(){name.to_owned()}else{format!("{parent}/{name}")}
}
fn has_descendant(selected:&BTreeSet<String>,path:&str)->bool{
    let prefix=format!("{path}/");
    selected.range(prefix.clone()..).next().is_some_and(|p|p.starts_with(&prefix))
}
fn decode_paths(raw:&[u8],dot_prefix:bool)->Result<BTreeSet<String>>{
    if !raw.is_empty()&&raw.last()!=Some(&0){return Err(invalid("invalid NUL-terminated Git path output").into());}
    let mut out=BTreeSet::new();
    for field in raw.split(|b|*b==0){
        if field.is_empty(){continue;}
        let value=std::str::from_utf8(field)?;
        let path=if dot_prefix{value.strip_prefix("./").ok_or_else(||invalid("unexpected Git check-ignore output path"))?}else{value};
        checked_repo_path(path)?;
        if !out.insert(path.to_owned())||out.len()>MAX_OBJECTS{return Err(invalid("invalid Git path inventory").into());}
    }
    Ok(out)
}
fn bounded_output(mut command:Command,dir:&Path,allow_one:bool)->Result<Vec<u8>>{
    let out=tempfile::NamedTempFile::new_in(dir)?;
    let status=command.stdout(out.reopen()?).status()?;
    if !(status.success()||(allow_one&&status.code()==Some(1))){return Err(invalid("Git ignore/track enumeration failed").into());}
    if out.as_file().metadata()?.len()>MAX_MAP{return Err(invalid("Git path inventory exceeds bound").into());}
    Ok(fs::read(out.path())?)
}

impl Converter<'_>{
    // Build a scratch worktree of *directories and regular .gitignore files
    // only*. No arbitrary native file, symlink or gitlink payload is written.
    // Git check-ignore performs directory-pruning and precedence itself.
    async fn walk_rules(&mut self,id:&TreeId,path:&str,depth:usize,work:&Path,leaves:&mut BTreeSet<String>,path_bytes:&mut usize,entries:&mut usize)->Result<()>{
        if depth>MAX_DEPTH{return Err(invalid("native tree too deep for Git ignore").into());}
        let native=self.store.backend().read_tree(RepoPath::root(),id).await?;
        check_hash(id,&native)?;
        for entry in native.entries(){
            let name=entry.name().as_internal_str();name_ok(name)?;
            let child_path=path_join(path,name);
            *entries=entries.checked_add(1).filter(|&n|n<=MAX_OBJECTS).ok_or_else(||invalid("Git ignore tree inventory limit exceeded"))?;
            *path_bytes=path_bytes.checked_add(child_path.len()+1).filter(|&n|n as u64<=MAX_MAP).ok_or_else(||invalid("Git ignore path inventory exceeds bound"))?;
            match entry.value(){
                TreeValue::Tree(child)=>{
                    fs::create_dir(work.join(&child_path))?;
                    Box::pin(self.walk_rules(child,&child_path,depth+1,work,leaves,path_bytes,entries)).await?;
                }
                _=>{
                    if !leaves.insert(child_path.clone()){return Err(invalid("duplicate native path").into());}
                    if let TreeValue::File{id,..}=entry.value(){
                        if name==".gitignore"{
                            let mut input=self.store.backend().read_file(RepoPath::root(),id).await?;
                            let mut file=OpenOptions::new().create_new(true).write(true).open(work.join(&child_path))?;
                            let mut buffer=[0u8;64*1024];
                            loop{
                                let n=input.read(&mut buffer).await?;
                                if n==0{break;}
                                // Resource exhaustion aborts the projection; it is
                                // never a per-file policy silently dropping data.
                                consume_stage_bytes(&mut self.scan_remaining,n as u64)?;
                                self.counts.source_bytes_inspected=self.counts.source_bytes_inspected.checked_add(n as u64).ok_or_else(||invalid("ignore rule byte count overflow"))?;
                                file.write_all(&buffer[..n])?;
                            }
                        }
                    }else if matches!(entry.value(),TreeValue::GitSubmodule(_)){
                        // A gitlink behaves as a directory for Git ignore rules.
                        fs::create_dir(work.join(&child_path))?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) async fn selected_paths(&mut self,root:&TreeId,parents:&[Oid],forced:&BTreeSet<String>)->Result<BTreeSet<String>>{
        let dir=tempfile::tempdir_in(self.path.parent().ok_or_else(||invalid("no mirror scratch parent"))?)?;
        let work=dir.path().join("work");fs::create_dir(&work)?;
        let oracle=dir.path().join("oracle.git");
        let mut init=isolated_git();init.args(["init","--bare","--object-format=sha1","--template="]).arg(&oracle);
        checked(init)?;

        let mut leaves=BTreeSet::new();let mut bytes=0;let mut entries=0;
        self.walk_rules(root,"",0,&work,&mut leaves,&mut bytes,&mut entries).await?;
        let mut tracked=BTreeSet::new();let mut tracked_bytes=0usize;
        for parent in parents{
            let mut cmd=git(self.path);cmd.args(["ls-tree","-r","--name-only","-z",parent.as_str()]);
            for path in decode_paths(&bounded_output(cmd,dir.path(),false)?,false)?{
                let len=path.len()+1;
                if tracked.insert(path){
                    tracked_bytes=tracked_bytes.checked_add(len).filter(|&n|n as u64<=MAX_MAP).ok_or_else(||invalid("Git tracked path inventory exceeds byte bound"))?;
                    if tracked.len()>MAX_OBJECTS{return Err(invalid("Git tracked path inventory exceeds bound").into());}
                }
            }
        }
        if !forced.is_subset(&leaves){return Err(invalid("force-add path missing from native revision").into());}

        // ./ makes even leading-colon filenames literal to check-ignore. Git's
        // --literal-pathspecs is not supported by check-ignore (including 2.56).
        // NUL framing handles whitespace/newlines in file names losslessly.
        let mut input=tempfile::NamedTempFile::new_in(dir.path())?;
        for path in &leaves{
            if !tracked.contains(path)&&!forced.contains(path){
                write!(input,"./{path}\0")?;
            }
        }
        input.flush()?;
        let mut cmd=isolated_git();
        cmd.current_dir(&work)
            .args(["-c","core.bare=false","-c","core.excludesFile=/dev/null","-c","core.ignoreCase=false","-c","core.hooksPath=/dev/null","-c","protocol.allow=never","-c","core.fsmonitor=false","--no-replace-objects","--git-dir"]).arg(&oracle).arg("--work-tree").arg(&work)
            .args(["check-ignore","--no-index","--stdin","-z"]).stdin(File::open(input.path())?);
        let ignored=decode_paths(&bounded_output(cmd,dir.path(),true)?,true)?;
        if ignored.iter().any(|p|!leaves.contains(p)||tracked.contains(p)||forced.contains(p)){
            return Err(invalid("Git check-ignore returned an unexpected path").into());
        }
        self.counts.excluded_paths+=ignored.len() as u64;
        leaves.retain(|path|!ignored.contains(path));
        Ok(leaves)
    }

    pub(super) async fn ignored_tree(&mut self,id:&TreeId,path:&str,depth:usize,selected:&BTreeSet<String>)->Result<(Oid,bool)>{
        if depth>MAX_DEPTH{return Err(invalid("native Git ignore tree too deep").into());}
        // A selection depends on parent Git trees and committed ignore context.
        // Key the tree cache by native tree ID AND actual selected relative paths.
        // Identical subtrees with different tracking/ignore decisions cannot alias.
        let prefix=if path.is_empty(){String::new()}else{format!("{path}/")};
        let mut context=Vec::new();
        for item in selected.range(prefix.clone()..).take_while(|p|p.starts_with(&prefix)){
            context.extend_from_slice(item[prefix.len()..].as_bytes());
            context.push(0);
        }
        let key=format!("{}:{}",id.hex(),hash_hex(&context));drop(context);
        if let Some(oid)=self.map.trees.get(&key){
            self.counts.cache_hits+=1;return Ok((Oid::parse(oid)?,!self.map.empty_trees.contains(&key)));
        }
        self.budget()?;
        let native=self.store.backend().read_tree(RepoPath::root(),id).await?;
        check_hash(id,&native)?;
        let mut entries=Vec::new();let mut bytes=0usize;
        for entry in native.entries(){
            let name=entry.name().as_internal_str();name_ok(name)?;
            let child_path=path_join(path,name);
            let (mode,oid)=match entry.value(){
                TreeValue::Tree(child)=>{
                    if !has_descendant(selected,&child_path){continue;}
                    let (oid,nonempty)=Box::pin(self.ignored_tree(child,&child_path,depth+1,selected)).await?;
                    if !nonempty{continue;}
                    (0o40000,oid)
                }
                v if !selected.contains(&child_path)=>{let _=v;continue;},
                TreeValue::File{id,executable,copy_id}=>{
                    if copy_id!=&CopyId::placeholder(){return Err(invalid("Git copy metadata projection not supported").into());}
                    let native=id.hex();
                    let oid=if let Some(oid)=self.map.files.get(&native){self.counts.cache_hits+=1;Oid::parse(oid)?}
                    else{self.budget()?;let mut stream=self.store.read_file(RepoPath::root(),id).await?;
                        let oid=hash(self.path,"blob",&mut stream,&mut self.remaining).await?;
                        self.map.files.insert(native,oid.as_str().to_owned());self.counts.files_written+=1;oid};
                    (if *executable{0o100755}else{0o100644},oid)
                }
                TreeValue::Symlink(id)=>{
                    let native=id.hex();
                    let oid=if let Some(oid)=self.map.symlinks.get(&native){self.counts.cache_hits+=1;Oid::parse(oid)?}
                    else{self.budget()?;let target=self.store.read_symlink(RepoPath::root(),id).await?;
                        check_hash(id,&RawBytes(target.as_bytes()))?;
                        if target.contains('\0'){return Err(invalid("unrepresentable symlink target").into());}
                        let oid=hash_bytes(self.path,"blob",target.into_bytes(),&mut self.remaining).await?;
                        self.map.symlinks.insert(native,oid.as_str().to_owned());self.counts.symlinks_written+=1;oid};
                    (0o120000,oid)
                }
                TreeValue::GitSubmodule(id)=>(0o160000,Oid::from_raw(id.as_bytes())?),
            };
            let mut sort_key=name.as_bytes().to_vec();if mode==0o40000{sort_key.push(b'/');}
            let mut raw=format!("{mode:o} {name}\0").into_bytes();raw.extend(oid.bytes());
            bytes=bytes.checked_add(raw.len()).filter(|&n|n<=MAX_TREE_BYTES).ok_or_else(||invalid("projected Git tree entry bytes exceed limit"))?;
            entries.push((sort_key,raw));
        }
        entries.sort_by(|a,b|a.0.cmp(&b.0));let nonempty=!entries.is_empty();
        let mut raw=Vec::with_capacity(bytes);for (_,entry) in entries{raw.extend(entry);}
        let oid=hash_bytes(self.path,"tree",raw,&mut self.remaining).await?;
        self.budget()?;if !nonempty{self.map.empty_trees.insert(key.clone());}
        self.map.trees.insert(key,oid.as_str().to_owned());self.counts.trees_written+=1;
        Ok((oid,nonempty))
    }
}
