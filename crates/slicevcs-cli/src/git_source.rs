//! Strict SHA-1 Git mirror reader for a lossless, non-checkout import.
use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// Ignore inherited Git repository/object/config redirection. Commands act
/// solely on the explicit local repository; no lazy network fetch.
pub(crate) fn isolated_git() -> Command {
    let mut c = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") { c.env_remove(name); }
    }
    c.env("GIT_NO_LAZY_FETCH","1").env("GIT_CONFIG_NOSYSTEM","1")
        .env("GIT_CONFIG_GLOBAL","/dev/null");
    c
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub(crate) struct Oid(String);
impl Oid {
    pub fn parse(s: &str) -> io::Result<Self> {
        if s.len() != 40 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(invalid("expected full lowercase SHA-1 object ID"));
        }
        Ok(Self(s.to_owned()))
    }
    pub fn from_raw(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != 20 { return Err(invalid("truncated binary object ID")); }
        let mut s = String::with_capacity(40);
        for b in bytes { use std::fmt::Write as _; write!(&mut s, "{b:02x}").unwrap(); }
        Ok(Self(s))
    }
    pub fn as_str(&self) -> &str { &self.0 }
    pub fn bytes(&self) -> [u8; 20] {
        let mut result = [0; 20];
        for (i, b) in result.iter_mut().enumerate() {
            *b = u8::from_str_radix(&self.0[i*2..i*2+2], 16).expect("validated oid");
        }
        result
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind { Blob, Tree, Commit, Tag }
impl Kind {
    pub fn as_str(self) -> &'static str {
        match self { Self::Blob => "blob", Self::Tree => "tree", Self::Commit => "commit", Self::Tag => "tag" }
    }
    fn parse(s: &str) -> io::Result<Self> {
        match s { "blob" => Ok(Self::Blob), "tree" => Ok(Self::Tree), "commit" => Ok(Self::Commit),
            "tag" => Ok(Self::Tag), _ => Err(invalid("unknown Git object type")) }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SourceRef { pub name: String, pub target: Oid, pub kind: Kind, pub symbolic_target: Option<String> }
#[derive(Debug)]
pub(crate) struct Mirror { path: PathBuf }
impl Mirror {
    pub fn open(path: &Path) -> io::Result<Self> {
        let this = Self { path: path.canonicalize()? };
        if this.text(&["rev-parse","--is-bare-repository"])?.trim() != "true" {
            return Err(invalid("import requires a local bare Git mirror"));
        }
        if this.text(&["rev-parse","--show-object-format"])?.trim() != "sha1" {
            return Err(invalid("only SHA-1 Git mirrors supported in this experiment"));
        }
        if this.text(&["rev-parse","--is-shallow-repository"])?.trim() != "false" {
            return Err(invalid("shallow source cannot preserve all history"));
        }
        // Do not silently accept missing objects, replacements, or fetch from a promisor.
        this.text(&["fsck","--full","--no-dangling"])?;
        Ok(this)
    }
    pub(crate) fn command(&self) -> Command {
        let mut c = isolated_git();
        c.arg("--no-replace-objects").arg("--git-dir").arg(&self.path);
        c
    }
    fn text(&self, args: &[&str]) -> io::Result<String> {
        let output = self.command().args(args).output()?;
        if !output.status.success() {
            return Err(invalid(format!("Git {} failed: {}", args[0], String::from_utf8_lossy(&output.stderr))));
        }
        String::from_utf8(output.stdout).map_err(|_| invalid("non-UTF-8 Git command output"))
    }
    pub fn refs(&self) -> io::Result<Vec<SourceRef>> {
        let text = self.text(&["for-each-ref","--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)"])?;
        text.lines().map(|line| {
            let items: Vec<_> = line.split('\t').collect();
            if items.len() != 4 || !items[0].starts_with("refs/") { return Err(invalid("invalid ref line")); }
            Ok(SourceRef { name: items[0].into(), target: Oid::parse(items[1])?, kind: Kind::parse(items[2])?, symbolic_target: (!items[3].is_empty()).then(||items[3].to_owned()) })
        }).collect()
    }
    pub fn head(&self) -> io::Result<Oid> { Oid::parse(self.text(&["rev-parse","--verify","HEAD"])?.trim()) }
    pub fn head_symbolic(&self) -> io::Result<Option<String>> {
        let output=self.command().args(["symbolic-ref","-q","HEAD"]).output()?;
        if output.status.success(){
            let name=String::from_utf8(output.stdout).map_err(|_|invalid("non-UTF-8 HEAD"))?;
            Ok(Some(name.trim_end_matches('\n').to_owned()))
        }else if output.status.code()==Some(1){Ok(None)}
        else{Err(invalid("cannot read HEAD symbolic target"))}
    }
    pub fn reachable_objects(&self, refs: &[SourceRef]) -> io::Result<BTreeSet<Oid>> {
        let text = self.text(&["rev-list","--objects","--all","--no-object-names"])?;
        let mut result = text.lines().map(Oid::parse).collect::<io::Result<BTreeSet<_>>>()?;
        // Explicitly retain direct ref objects (including annotated tags or non-commit refs).
        result.extend(refs.iter().map(|r| r.target.clone()));
        Ok(result)
    }
    pub fn parent_first_commits(&self) -> io::Result<Vec<Oid>> {
        self.text(&["rev-list","--reverse","--topo-order","--all"])?.lines().map(Oid::parse).collect()
    }
    pub fn batch(&self) -> io::Result<Batch> {
        let mut child = self.command().args(["cat-file","--batch"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
        let input = child.stdin.take().ok_or_else(|| invalid("missing Git batch stdin"))?;
        let output = BufReader::new(child.stdout.take().ok_or_else(|| invalid("missing Git batch stdout"))?);
        Ok(Batch { child, input, output, remaining: None })
    }
}
pub(crate) struct Batch {
    child: Child, input: ChildStdin, output: BufReader<ChildStdout>, remaining: Option<u64>,
}
impl Batch {
    pub fn begin(&mut self, id: &Oid) -> io::Result<(Kind, u64)> {
        if self.remaining.is_some() { return Err(invalid("previous object not consumed")); }
        writeln!(&mut self.input, "{}", id.as_str())?;
        self.input.flush()?;
        let mut line = String::new();
        if self.output.read_line(&mut line)? == 0 { return Err(invalid("unexpected Git batch EOF")); }
        let parts: Vec<_> = line.trim_end_matches('\n').split(' ').collect();
        if parts.len() != 3 || parts[0] != id.as_str() { return Err(invalid("missing or mismatched Git object")); }
        let len = parts[2].parse::<u64>().map_err(|_| invalid("invalid Git object length"))?;
        self.remaining = Some(len);
        Ok((Kind::parse(parts[1])?, len))
    }
    // The Read impl exposes only the current payload; no framing byte can leak to storage.
    pub fn finish(&mut self) -> io::Result<()> {
        if self.remaining != Some(0) { return Err(invalid("short Git payload")); }
        let mut separator = [0];
        self.output.read_exact(&mut separator)?;
        if separator != [b'\n'] { return Err(invalid("invalid Git batch separator")); }
        self.remaining = None;
        Ok(())
    }
}
impl Read for Batch {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let remaining = self.remaining.ok_or_else(|| invalid("no current object"))?;
        let n = remaining.min(dst.len() as u64) as usize;
        if n == 0 { return Ok(0); }
        let read = self.output.read(&mut dst[..n])?;
        if read == 0 { return Err(io::Error::new(io::ErrorKind::UnexpectedEof,"truncated Git object")); }
        self.remaining = Some(remaining - read as u64);
        Ok(read)
    }
}
impl Drop for Batch {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TreeItem { pub mode: u32, pub name: String, pub oid: Oid }
pub(crate) fn parse_tree(mut raw: &[u8]) -> io::Result<Vec<TreeItem>> {
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    while !raw.is_empty() {
        let space = raw.iter().position(|&b| b == b' ').ok_or_else(|| invalid("bad tree mode"))?;
        let mode = std::str::from_utf8(&raw[..space]).map_err(|_| invalid("invalid tree mode"))?;
        let mode = u32::from_str_radix(mode, 8).map_err(|_| invalid("invalid octal mode"))?;
        if !matches!(mode, 0o40000 | 0o100644 | 0o100755 | 0o120000 | 0o160000) {
            return Err(invalid("unsupported Git tree entry mode"));
        }
        raw = &raw[space+1..];
        let zero = raw.iter().position(|&b| b == 0).ok_or_else(|| invalid("unterminated Git tree name"))?;
        let name = std::str::from_utf8(&raw[..zero]).map_err(|_| invalid("non-UTF-8 path cannot be imported without loss"))?;
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            return Err(invalid("unsafe Git tree name"));
        }
        if !seen.insert(name.to_owned()) { return Err(invalid("duplicate Git tree entry")); }
        let tail = &raw[zero+1..];
        let oid = Oid::from_raw(tail.get(..20).ok_or_else(|| invalid("truncated Git tree entry"))?)?;
        items.push(TreeItem { mode, name: name.to_owned(), oid });
        raw = &tail[20..];
    }
    Ok(items)
}
#[derive(Debug)]
pub(crate) struct CommitFields {
    pub tree: Oid, pub parents: Vec<Oid>, pub author: String, pub committer: String, pub description: String,
}
pub(crate) fn parse_commit(raw: &[u8]) -> io::Result<CommitFields> {
    let sep = raw.windows(2).position(|x| x == b"\n\n").ok_or_else(|| invalid("missing commit message separator"))?;
    let headers = std::str::from_utf8(&raw[..sep]).map_err(|_| invalid("non-UTF-8 commit headers"))?;
    let mut tree = None;
    let mut parents = Vec::new();
    let mut author = None;
    let mut committer = None;
    for line in headers.lines() {
        if let Some(id) = line.strip_prefix("tree ") {
            if tree.replace(Oid::parse(id)?).is_some() { return Err(invalid("duplicate commit tree")); }
        } else if let Some(id) = line.strip_prefix("parent ") {
            parents.push(Oid::parse(id)?);
        } else if let Some(s) = line.strip_prefix("author ") {
            if author.replace(s.to_owned()).is_some() { return Err(invalid("duplicate author")); }
        } else if let Some(s) = line.strip_prefix("committer ") {
            if committer.replace(s.to_owned()).is_some() { return Err(invalid("duplicate committer")); }
        }
        // Unknown headers and continuation lines are preserved in the original raw object.
    }
    Ok(CommitFields { tree: tree.ok_or_else(|| invalid("missing tree"))?, parents,
        author: author.ok_or_else(|| invalid("missing author"))?,
        committer: committer.ok_or_else(|| invalid("missing committer"))?,
        description: String::from_utf8(raw[sep+2..].to_vec()).map_err(|_| invalid("non-UTF-8 commit description"))? })
}
pub(crate) fn tag_target(raw: &[u8]) -> io::Result<Oid> {
    let line = raw.split(|&b| b == b'\n').next().ok_or_else(|| invalid("empty tag"))?;
    let id = std::str::from_utf8(line).map_err(|_| invalid("invalid tag header"))?.strip_prefix("object ")
        .ok_or_else(|| invalid("missing tag target"))?;
    Oid::parse(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modes_and_binary_ids() {
        let mut raw = b"100755 executable\0".to_vec();
        raw.extend([1;20]);
        raw.extend(b"120000 link\0");
        raw.extend([2;20]);
        let entries = parse_tree(&raw).unwrap();
        assert_eq!(entries[0].mode,0o100755);
        assert_eq!(entries[0].oid.bytes(),[1;20]);
        assert_eq!(entries[1].mode,0o120000);
        assert!(parse_tree(&raw[..raw.len()-1]).is_err());
        let mut bad = b"100644 ../escape\0".to_vec(); bad.extend([0;20]);
        assert!(parse_tree(&bad).is_err());
    }
    #[test]
    fn ordered_merge_and_raw_tag() {
        let a = "01".repeat(20); let b = "ab".repeat(20);
        let raw = format!("tree {a}\nparent {b}\nparent {a}\nauthor A <a@example.invalid> 1 +0000\ncommitter C <c@example.invalid> 2 -0800\ngpgsig signature\n continued\n\nmessage\n");
        let c = parse_commit(raw.as_bytes()).unwrap();
        assert_eq!(c.parents,vec![Oid::parse(&b).unwrap(),Oid::parse(&a).unwrap()]);
        assert_eq!(c.description,"message\n");
        assert_eq!(tag_target(format!("object {a}\ntype commit\n").as_bytes()).unwrap(),Oid::parse(&a).unwrap());
    }
    fn git(path: &Path, args: &[&str]) {
        let output = isolated_git().arg("--git-dir").arg(path).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }
    #[test]
    fn unsuitable_mirrors_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let init = |name: &str, args: &[&str]| {
            let path = temp.path().join(name);
            let output = isolated_git().args(["init", "-q", "--template="]).args(args).arg(&path).output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            path
        };
        let good = init("good.git", &["--bare", "--object-format=sha1"]);
        let shallow = init("shallow.git", &["--bare", "--object-format=sha1"]);
        std::fs::write(shallow.join("shallow"), format!("{}\n", "12".repeat(20))).unwrap();
        let empty = temp.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        for (path, text) in [
            (init("worktree", &["--object-format=sha1"]).join(".git"), "import requires a local bare Git mirror"),
            (init("sha256.git", &["--bare", "--object-format=sha256"]), "only SHA-1 Git mirrors"),
            (shallow, "shallow source cannot preserve all history"),
            (empty, "Git rev-parse failed"),
        ] {
            let error = Mirror::open(&path).unwrap_err().to_string();
            assert!(error.contains(text), "{}: {error}", path.display());
        }
        // HEAD is damaged after the checks.
        let mirror = Mirror::open(&good).unwrap();
        assert!(mirror.head_symbolic().unwrap().unwrap().starts_with("refs/heads/"));
        git(&good, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        assert_eq!(mirror.head_symbolic().unwrap().as_deref(), Some("refs/heads/main"));
        std::fs::write(good.join("HEAD"), "damaged\n").unwrap();
        let error = mirror.head_symbolic().unwrap_err().to_string();
        assert!(error.contains("cannot read HEAD symbolic target"), "{error}");
    }
    #[test]
    fn unknown_ids_modes_and_tags_are_refused() {
        for id in ["AB".repeat(20), "ab".repeat(19), "g0".repeat(20)] {
            assert!(Oid::parse(&id).unwrap_err().to_string().contains("expected full lowercase SHA-1 object ID"));
        }
        let mut raw = b"100600 file\0".to_vec();
        raw.extend([1; 20]);
        assert!(parse_tree(&raw).unwrap_err().to_string().contains("unsupported Git tree entry mode"));
        assert!(tag_target(b"type commit\n").unwrap_err().to_string().contains("missing tag target"));
    }
}
