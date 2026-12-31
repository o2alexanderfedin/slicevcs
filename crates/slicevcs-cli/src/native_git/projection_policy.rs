//! Canonical local mirror policy. Explicit path-prefix inclusion is the
//! authority boundary; size/text/secret-marker rules are defense in depth,
//! not a claim that retained source text is free of credentials.
use std::io;
use serde::{Serialize,Deserialize};
use super::RawBytes;
use jj_core::content_hash::blake2b_hash;

pub(crate) const DEFAULT_SOURCE_BYTES:u64=8*1024*1024;
const MAX_SOURCE_BYTES:u64=64*1024*1024;
const MAX_RULES:usize=1024;
const MAX_RULE_BYTES:usize=1024;
fn invalid(reason:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,reason)}
#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="mode",rename_all="snake_case",deny_unknown_fields)]
pub(crate) enum Projection{
    #[default]
    Full,
    Source{filter:SourceFilter},
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceFilter{
    includes:Vec<String>,
    excludes:Vec<String>,
    pub(crate) max_file_bytes:u64,
    pub(crate) keep_messages:bool,
}
fn rule_ok(rule:&str)->bool{
    !rule.is_empty()&&rule.len()<=MAX_RULE_BYTES&&!rule.starts_with('/')&&
    !rule.contains(['\\','\0','\n','\r','*','?','[',']'])&&
    rule.split('/').all(|part|!part.is_empty()&&!matches!(part,"."|"..")&&!part.eq_ignore_ascii_case(".git")&&!part.eq_ignore_ascii_case(".jj"))
}
fn validate_rules(rules:&[String])->io::Result<()>{
    if rules.len()>MAX_RULES||rules.iter().any(|r|!rule_ok(r))||rules.windows(2).any(|w|w[0]>=w[1]){
        return Err(invalid("invalid or noncanonical source path-prefix rules"));
    }
    Ok(())
}
fn prefix(rule:&str,path:&str)->bool{
    path==rule||path.strip_prefix(rule).is_some_and(|rest|rest.starts_with('/'))
}
fn secret_path(path:&str)->bool{
    path.split('/').any(|part|{
        let p=part.to_ascii_lowercase();
        matches!(p.as_str(),".env"|".ssh"|".aws"|".gnupg"|"secrets"|"secret"|"credentials"|"credential"|
            "credentials.json"|".netrc"|".npmrc"|".pypirc"|".git-credentials"|"id_rsa"|"id_dsa"|"id_ecdsa"|"id_ed25519")||
        p.starts_with(".env.")||[".pem",".key",".p12",".pfx",".jks",".keystore",".kdbx"].iter().any(|suffix|p.ends_with(suffix))
    })
}
impl Projection{
    pub(crate) fn source(mut includes:Vec<String>,mut excludes:Vec<String>,max_file_bytes:u64,keep_messages:bool)->io::Result<Self>{
        includes.sort();includes.dedup();excludes.sort();excludes.dedup();
        let p=Self::Source{filter:SourceFilter{includes,excludes,max_file_bytes,keep_messages}};
        p.validate()?;Ok(p)
    }
    pub(crate) fn validate(&self)->io::Result<()>{
        if let Self::Source{filter}=self{
            if filter.includes.is_empty(){return Err(invalid("source mirror requires an explicit path allowlist"));}
            validate_rules(&filter.includes)?;validate_rules(&filter.excludes)?;
            if !(1..=MAX_SOURCE_BYTES).contains(&filter.max_file_bytes){return Err(invalid("source max-file-bytes outside 1..64MiB"));}
        }
        Ok(())
    }
    pub(crate) fn filter(&self)->Option<&SourceFilter>{match self{Self::Full=>None,Self::Source{filter}=>Some(filter)}}
    pub(crate) fn mode(&self)->&'static str{match self{Self::Full=>"full",Self::Source{..}=>"source"}}
    // An absent recorded ID is grandfathered only for the pre-filter full
    // projection. Never infer a source projection's prior semantic version.
    pub(crate) fn matches_recorded_id(&self,recorded:Option<&str>)->bool{
        match recorded{Some(id)=>id==self.fingerprint(),None=>matches!(self,Self::Full)}
    }
    pub(crate) fn fingerprint(&self)->String{
        // Bump this source semantic version whenever built-in deny, text,
        // metadata or path-matching semantics change; stored ID fences reuse.
        // Versioned canonical binary encoding of normalized explicit rules,
        // independent of serde representation and user argument order.
        let mut bytes=b"SliceVCS Git projection\0".to_vec();
        match self{
            Self::Full=>bytes.extend_from_slice(b"full-v1\0"),
            Self::Source{filter}=>{
                bytes.extend_from_slice(b"source-v1\0");bytes.extend_from_slice(&filter.max_file_bytes.to_be_bytes());bytes.push(u8::from(filter.keep_messages));
                for rules in [&filter.includes,&filter.excludes]{
                    bytes.extend_from_slice(&(rules.len() as u64).to_be_bytes());
                    for rule in rules{
                        bytes.extend_from_slice(&(rule.len() as u64).to_be_bytes());bytes.extend_from_slice(rule.as_bytes());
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
impl SourceFilter{
    fn denied(&self,path:&str)->bool{secret_path(path)||self.excludes.iter().any(|r|prefix(r,path))}
    pub(crate) fn allows_file(&self,path:&str)->bool{
        !self.denied(path)&&self.includes.iter().any(|r|prefix(r,path))
    }
    pub(crate) fn may_descend(&self,path:&str)->bool{
        path.is_empty()||(!self.denied(path)&&self.includes.iter().any(|r|prefix(r,path)||prefix(path,r)))
    }
    pub(crate) fn reject_content(&self,bytes:&[u8])->Option<&'static str>{
        let Ok(text)=std::str::from_utf8(bytes)else{return Some("nontext");};
        if bytes.contains(&0){return Some("nontext");}
        if text.lines().any(|line|{
            let line=line.trim_start();line.starts_with("-----BEGIN ")&&line.contains("PRIVATE KEY-----")
        }){return Some("credential_marker");}
        None
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn source_prefix_policy_or_order_and_secret_defense(){
        let a=Projection::source(vec!["src".into(),"Makefile".into(),"src".into()],vec!["src/generated".into()],8,false).unwrap();
        let b=Projection::source(vec!["Makefile".into(),"src".into()],vec!["src/generated".into()],8,false).unwrap();
        assert_eq!(a,b);assert_eq!(a.fingerprint(),b.fingerprint());
        let f=a.filter().unwrap();
        assert!(f.allows_file("src/main.rs"));assert!(f.allows_file("Makefile"));assert!(!f.allows_file("srcx/main.rs"));
        for path in ["src/generated/big","src/.env","src/id_ed25519","src/.AWS/config","src/secrets/a.txt","src/private.pem"]{assert!(!f.allows_file(path));}
        assert!(!f.may_descend("src/generated"));assert!(f.may_descend("src/sub"));
        assert_eq!(f.reject_content(b"a\0b"),Some("nontext"));
        assert_eq!(f.reject_content(b"-----BEGIN OPENSSH PRIVATE KEY-----"),Some("credential_marker"));
        assert_eq!(f.reject_content(b"normal source\n"),None);
        for rule in ["/src","src/../a","src/*","src//a",".git/a",""]{assert!(Projection::source(vec![rule.into()],vec![],8,false).is_err());}
        assert!(Projection::source(vec![],vec![],8,false).is_err());
        let c=Projection::source(vec!["src".into()],vec![],8,false).unwrap();
        assert_ne!(a.fingerprint(),c.fingerprint());assert_ne!(Projection::Full.fingerprint(),c.fingerprint());
    }
}
