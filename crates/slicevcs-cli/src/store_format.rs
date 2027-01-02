//! Product-owned format marker. Unknown, missing or incomplete stores fail closed.
//! No implicit upgrade of the experimental backend and no raw SliceFS store import.
use std::{fs, io::{self, Read, Write}, path::Path};

const MARKER: &str = "slicevcs-format";
const FORMAT: &[u8] = b"slicevcs\nversion=1\ncontent=slicefs-sfm1\nmetadata=jj-simple-0.48\ngc=disabled\n";
const PACKED_FORMAT: &[u8] = b"slicevcs\nversion=4\ncontent=slicefs-sfm1\nmetadata=jj-simple-0.48+tree-arena-binary-v1\ngc=disabled\n";
const POOLED_FORMAT: &[u8] = b"slicevcs\nversion=5\ncontent=slicefs-sfm1+trusted-local-pool-v1\nmetadata=jj-simple-0.48\ngc=disabled\n";
const POOLED_PACKED_FORMAT: &[u8] = b"slicevcs\nversion=6\ncontent=slicefs-sfm1+trusted-local-pool-v1\nmetadata=jj-simple-0.48+tree-arena-binary-v1\ngc=disabled\n";
const DIRS: &[&str] = &["slice-chunks", "commits", "trees", "files", "symlinks", "conflicts"];
#[derive(Clone, Copy, Debug)]
pub struct Mode { pub packed: bool, pub pooled: bool }

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.into())
}
pub fn require_new(path: &Path) -> io::Result<()> {
    for name in DIRS.iter().copied().chain([MARKER,crate::packed_trees::INDEX,crate::packed_trees::DATA,crate::pool::LINK]) {
        match fs::symlink_metadata(path.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
            Ok(_) => return Err(invalid(format!("refusing to initialize over existing SliceVCS data: {name}"))),
        }
    }
    Ok(())
}
fn check_components(path: &Path, pooled: bool) -> io::Result<()> {
    for name in DIRS {
        if pooled && *name=="slice-chunks" {continue;}
        let meta = fs::symlink_metadata(path.join(name))
            .map_err(|e| invalid(format!("incomplete SliceVCS store: {name}: {e}")))?;
        if !meta.is_dir() {
            return Err(invalid(format!("invalid SliceVCS store directory: {name}")));
        }
    }
    let (required, forbidden)=if pooled {(crate::pool::LINK,"slice-chunks")} else {("slice-chunks",crate::pool::LINK)};
    let entry=fs::symlink_metadata(path.join(required))?;
    if (pooled && !entry.is_file()) || (!pooled && !entry.is_dir()) {return Err(invalid("invalid content storage component"));}
    match fs::symlink_metadata(path.join(forbidden)) {
        Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
        Err(e)=>return Err(e),
        Ok(_)=>return Err(invalid("conflicting pooled/local content storage component")),
    }
    Ok(())
}
pub fn publish(path: &Path) -> io::Result<()> { publish_mode(path,false,false) }
pub fn publish_packed(path:&Path)->io::Result<()>{publish_mode(path,true,false)}
pub fn publish_pooled(path:&Path,packed:bool)->io::Result<()>{publish_mode(path,packed,true)}
fn publish_mode(path: &Path, packed:bool, pooled:bool) -> io::Result<()> {
    check_components(path,pooled)?;
    if packed { for component in [crate::packed_trees::INDEX,crate::packed_trees::DATA] { if !fs::symlink_metadata(path.join(component))?.is_file(){return Err(invalid("tree arena component required"));} } }
    let mut f = tempfile::NamedTempFile::new_in(path)?;
    f.write_all(match (pooled,packed) {(true,true)=>POOLED_PACKED_FORMAT,(true,false)=>POOLED_FORMAT,(false,true)=>PACKED_FORMAT,(false,false)=>FORMAT})?;
    f.flush()?;
    f.as_file().sync_all()?;
    // Never replace an existing marker. A partial initialization is not
    // opened as a valid repository and must be recovered explicitly.
    f.persist_noclobber(path.join(MARKER)).map_err(|e| e.error)?;
    fs::File::open(path)?.sync_all()
}
#[cfg(test)]
pub fn validate(path: &Path) -> io::Result<bool> { Ok(validate_mode(path)?.packed) }
pub fn validate_mode(path: &Path) -> io::Result<Mode> {
    let marker = path.join(MARKER);
    if !fs::symlink_metadata(&marker)
        .map_err(|e| invalid(format!("missing SliceVCS format marker: {e}")))?.is_file() {
        return Err(invalid("invalid SliceVCS format marker: not a regular file"));
    }
    let mut bytes = Vec::new();
    fs::File::open(marker)?.take((POOLED_PACKED_FORMAT.len().max(PACKED_FORMAT.len()).max(POOLED_FORMAT.len()).max(FORMAT.len())+1) as u64).read_to_end(&mut bytes)?;
    let (packed,pooled)=if bytes==PACKED_FORMAT{(true,false)}else if bytes==FORMAT{(false,false)}else if bytes==POOLED_PACKED_FORMAT{(true,true)}else if bytes==POOLED_FORMAT{(false,true)}else{return Err(invalid("unsupported SliceVCS store format; refusing implicit migration"));};
    check_components(path,pooled)?;
    for component in [crate::packed_trees::INDEX,crate::packed_trees::DATA] {
        match fs::symlink_metadata(path.join(component)){
            Ok(meta) if packed && meta.is_file()=>(),
            Err(e) if !packed && e.kind()==io::ErrorKind::NotFound=>(),
            _=>return Err(invalid("tree arena component contradicts store format or is missing")),
        }
    }
    Ok(Mode { packed, pooled })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    fn initialized(path: &Path) {
        require_new(path).unwrap();
        for name in DIRS { fs::create_dir(path.join(name)).unwrap(); }
        publish(path).unwrap();
    }
    #[test]
    fn valid_store_and_no_overwrite() {
        let t = tempdir().unwrap();
        initialized(t.path());
        validate(t.path()).unwrap();
        assert!(require_new(t.path()).is_err());
        assert!(publish(t.path()).is_err());
        assert_eq!(fs::read(t.path().join(MARKER)).unwrap(), FORMAT);
    }
    #[test]
    fn packed_marker_requires_index_and_legacy_rejects_it() {
        let t=tempdir().unwrap();
        for name in DIRS{fs::create_dir(t.path().join(name)).unwrap();}
        assert!(publish_packed(t.path()).is_err());
        fs::write(t.path().join(crate::packed_trees::INDEX),b"fixture").unwrap();
        assert!(publish_packed(t.path()).is_err());
        fs::write(t.path().join(crate::packed_trees::DATA),b"fixture").unwrap();
        publish_packed(t.path()).unwrap();
        assert!(validate(t.path()).unwrap());
        fs::remove_file(t.path().join(crate::packed_trees::INDEX)).unwrap();
        assert!(validate(t.path()).is_err());
        let v1=tempdir().unwrap();initialized(v1.path());
        fs::write(v1.path().join(crate::packed_trees::INDEX),b"unexpected").unwrap();
        assert!(validate(v1.path()).is_err());
    }
    #[test]
    fn incomplete_and_unknown_are_rejected_without_mutation() {
        let t = tempdir().unwrap();
        assert!(validate(t.path()).is_err());
        fs::create_dir(t.path().join("commits")).unwrap();
        assert!(publish(t.path()).is_err());
        assert!(require_new(t.path()).is_err());
        assert!(!t.path().join(MARKER).exists());
        fs::write(t.path().join(MARKER), b"future version").unwrap();
        assert!(validate(t.path()).is_err());
        assert_eq!(fs::read(t.path().join(MARKER)).unwrap(), b"future version");
    }
    #[test]
    fn missing_component_does_not_recreate_store() {
        let t = tempdir().unwrap();
        initialized(t.path());
        fs::remove_dir(t.path().join("slice-chunks")).unwrap();
        assert!(validate(t.path()).is_err());
        assert!(!t.path().join("slice-chunks").exists());
    }
    #[cfg(unix)]
    #[test]
    fn symlink_marker_and_component_refused() {
        use std::os::unix::fs::symlink;
        let t = tempdir().unwrap();
        initialized(t.path());
        let real = t.path().join("real");
        fs::rename(t.path().join(MARKER), &real).unwrap();
        symlink(&real, t.path().join(MARKER)).unwrap();
        assert!(validate(t.path()).is_err());
        fs::remove_file(t.path().join(MARKER)).unwrap();
        fs::rename(real, t.path().join(MARKER)).unwrap();
        let component = t.path().join("commits");
        fs::rename(&component, t.path().join("elsewhere")).unwrap();
        symlink(t.path().join("elsewhere"), component).unwrap();
        assert!(validate(t.path()).is_err());
    }
    #[test]
    fn standalone_store_with_a_pool_link_is_refused() {
        let t = tempdir().unwrap();
        initialized(t.path());
        let link = t.path().join(crate::pool::LINK);
        fs::write(&link, b"{}").unwrap();
        let error = validate(t.path()).unwrap_err().to_string();
        assert!(error.contains("conflicting pooled/local content storage component"), "{error}");
        assert_eq!(fs::read(t.path().join(MARKER)).unwrap(), FORMAT);
        fs::remove_file(link).unwrap();
        validate(t.path()).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn file_at_the_store_path_is_not_a_new_store() {
        let t = tempdir().unwrap();
        let path = t.path().join("store");
        fs::write(&path, b"other data").unwrap();
        assert_eq!(require_new(&path).unwrap_err().kind(), io::ErrorKind::NotADirectory);
        assert_eq!(fs::read(&path).unwrap(), b"other data");
    }
}
