//! Versioned mirror identity. Git-ignore mode delegates rule interpretation
//! to Git itself; no filename, content, extension or arbitrary file-size filter.
//! The retired Source representation is decode-only: an existing destination
//! must never silently receive a wider selection or rewritten history.
use std::io;
use serde::{Serialize,Deserialize};
use super::RawBytes;
use jj_core::content_hash::blake2b_hash;

#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="mode",rename_all="snake_case",deny_unknown_fields)]
pub(crate) enum Projection{
    // Keep the serde default for pre-projection persisted full mirror policies.
    #[default]
    Full,
    Gitignore,
    Source{filter:LegacySourceFilter},
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct LegacySourceFilter{
    includes:Vec<String>,
    excludes:Vec<String>,
    max_file_bytes:u64,
    keep_messages:bool,
}
impl Projection{
    pub(crate) fn is_gitignore(&self)->bool{matches!(self,Self::Gitignore)}
    pub(crate) fn retired(&self)->bool{matches!(self,Self::Source{..})}
    pub(crate) fn validate(&self)->io::Result<()>{Ok(())}
    pub(crate) fn matches_recorded_id(&self,recorded:Option<&str>)->bool{
        // Legacy source policies are inert, even if the ID matched v1.
        // Missing IDs are grandfathered only for the original full mode.
        if self.retired(){return false;}
        match recorded{Some(id)=>id==self.fingerprint(),None=>matches!(self,Self::Full)}
    }
    pub(crate) fn fingerprint(&self)->String{
        let mut bytes=b"SliceVCS Git projection\0".to_vec();
        match self{
            Self::Full=>bytes.extend_from_slice(b"full-v1\0"),
            Self::Gitignore=>bytes.extend_from_slice(b"gitignore-v1\0"),
            // Still display the historic identity in status/migration diagnostics.
            Self::Source{filter}=>{
                bytes.extend_from_slice(b"source-v1\0");bytes.extend_from_slice(&filter.max_file_bytes.to_be_bytes());bytes.push(u8::from(filter.keep_messages));
                for rules in [&filter.includes,&filter.excludes]{
                    bytes.extend_from_slice(&(rules.len() as u64).to_be_bytes());
                    for rule in rules{
                        bytes.extend_from_slice(&(rule.len() as u64).to_be_bytes());
                        bytes.extend_from_slice(rule.as_bytes());
                    }
                }
            }
        }
        hash_hex(&bytes)
    }
}
pub(crate) fn hash_hex(bytes:&[u8])->String{
    blake2b_hash(&RawBytes(bytes)).iter().map(|b|format!("{b:02x}")).collect()
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn projection_migration_is_never_implicit(){
        let legacy:Projection=serde_json::from_str(r#"{"mode":"source","filter":{"includes":["src"],"excludes":[],"max_file_bytes":128,"keep_messages":false}}"#).unwrap();
        assert!(legacy.retired());assert!(!legacy.matches_recorded_id(Some(&legacy.fingerprint())));
        assert!(!legacy.matches_recorded_id(None));
        assert!(Projection::Full.matches_recorded_id(None));
        assert!(!Projection::Gitignore.matches_recorded_id(None));
        assert_ne!(Projection::Full.fingerprint(),Projection::Gitignore.fingerprint());
        assert_ne!(legacy.fingerprint(),Projection::Gitignore.fingerprint());
    }
    #[test]
    fn refuses_unknown_mirror_projection_mode(){
        let parse=|text:&str|serde_json::from_str::<Projection>(text);
        assert!(parse(r#"{"mode":"full"}"#).is_ok());
        let error=parse(r#"{"mode":"future"}"#).unwrap_err().to_string();
        assert!(error.contains("unknown variant `future`"),"{error}");
        let filter=r#""filter":{"includes":["src"],"excludes":[],"max_file_bytes":128,"keep_messages":false}"#;
        assert!(parse(&format!(r#"{{"mode":"source",{filter}}}"#)).unwrap().retired());
        let error=parse(&format!(r#"{{"mode":"source",{filter},"future":1}}"#)).unwrap_err().to_string();
        assert!(error.contains("unknown field `future`"),"{error}");
    }
    #[test]
    fn extra_projection_field_is_ignored_today(){
        // serde skips an extra field next to a mode that has no fields, also with
        // deny_unknown_fields. The next write does not keep the field.
        for (name,mode) in [("full",Projection::Full),("gitignore",Projection::Gitignore)]{
            let read:Projection=serde_json::from_str(&format!(r#"{{"mode":"{name}","future":1}}"#)).unwrap();
            assert_eq!(read,mode);
            assert_eq!(serde_json::to_string(&read).unwrap(),format!(r#"{{"mode":"{name}"}}"#));
        }
    }
}
