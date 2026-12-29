//! Read-only FUSE adapter for the projected root. No eager import or checkout.
use std::{collections::HashMap, ffi::OsStr, io, os::unix::fs::MetadataExt, path::Path,
    sync::Mutex, time::{Duration, UNIX_EPOCH}};
use fuser::{Filesystem, Request, ReplyEntry, ReplyAttr, ReplyData, ReplyOpen, ReplyDirectory,
    ReplyEmpty, Errno, FopenFlags, Generation, INodeNo, FileHandle, FileAttr, FileType, OpenFlags, OpenAccMode, LockOwner};
use jj_lib::{backend::{TreeId, TreeValue}, repo_path::{RepoPath, RepoPathBuf, RepoPathComponent}};
use crate::projection::Projection;

const ROOT: INodeNo = INodeNo(1);
const TTL: Duration = Duration::ZERO;
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Node { root: TreeId, path: RepoPathBuf }
#[derive(Default)]
struct Index {
    // Proof-only: inode numbers never reused during a mount, preserving open
    // handles over root switches. Reclaiming forgotten nodes is future work.
    nodes: Vec<Node>,
    numbers: HashMap<Node, u64>,
    dirs: HashMap<u64, Node>,
    next_dir: u64,
}
struct Fs { view: Projection, index: Mutex<Index>, uid: u32, gid: u32 }

fn eno(e: io::Error) -> Errno {
    match e.kind() {
        io::ErrorKind::NotFound => Errno::ENOENT,
        io::ErrorKind::PermissionDenied => Errno::EACCES,
        io::ErrorKind::InvalidInput => Errno::EINVAL,
        io::ErrorKind::Unsupported => Errno::ENOTSUP,
        _ => { eprintln!("projection: {e}"); Errno::EIO }
    }
}
fn invalid(msg: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidInput, msg.to_owned()) }
fn missing() -> io::Error { io::Error::new(io::ErrorKind::NotFound, "unknown projected inode") }
fn kind(value: &TreeValue) -> io::Result<FileType> {
    match value {
        TreeValue::Tree(_) | TreeValue::GitSubmodule(_) => Ok(FileType::Directory),
        TreeValue::File { .. } => Ok(FileType::RegularFile),
        TreeValue::Symlink(_) => Ok(FileType::Symlink),
    }
}
impl Fs {
    fn node(&self, ino: INodeNo) -> io::Result<Node> {
        if ino == ROOT { return Ok(Node { root: self.view.active_root()?, path: RepoPathBuf::root() }); }
        let n = ino.0.checked_sub(2).ok_or_else(missing)?;
        self.index.lock().unwrap().nodes.get(n as usize).cloned().ok_or_else(missing)
    }
    fn inode(&self, node: &Node) -> INodeNo {
        if node.path.is_root() { return ROOT; }
        let mut i = self.index.lock().unwrap();
        if let Some(n) = i.numbers.get(node) { return INodeNo(*n); }
        let n = i.nodes.len() as u64 + 2;
        i.nodes.push(node.clone());
        i.numbers.insert(node.clone(), n);
        INodeNo(n)
    }
    fn value(&self, node: &Node) -> io::Result<TreeValue> {
        futures::executor::block_on(self.view.value(&node.root, &node.path))
    }
    fn attr(&self, node: &Node, ino: INodeNo) -> io::Result<FileAttr> {
        let (size, perm, nlink, kind) = match self.value(node)? {
            TreeValue::Tree(_) | TreeValue::GitSubmodule(_) => (0, 0o555, 2, FileType::Directory),
            TreeValue::File { id, executable, .. } =>
                (self.view.reader(&id)?.len(), if executable {0o555} else {0o444}, 1, FileType::RegularFile),
            TreeValue::Symlink(id) => (futures::executor::block_on(self.view.store.read_symlink(&node.path, &id))
                .map_err(io::Error::other)?.len() as u64, 0o777, 1, FileType::Symlink),
        };
        Ok(FileAttr { ino, size, blocks: size.div_ceil(512), atime: UNIX_EPOCH, mtime: UNIX_EPOCH,
            ctime: UNIX_EPOCH, crtime: UNIX_EPOCH, kind, perm, nlink, uid: self.uid, gid: self.gid,
            rdev: 0, blksize: 4096, flags: 0 })
    }
    fn child(&self, parent: &Node, name: &OsStr) -> io::Result<Node> {
        let name = name.to_str().ok_or_else(|| invalid("non-UTF8 projected name"))?;
        let name = RepoPathComponent::new(name).map_err(io::Error::other)?;
        name.to_fs_name().map_err(io::Error::other)?;
        Ok(Node { root: parent.root.clone(), path: parent.path.join(name) })
    }
    fn read_file(&self, ino: INodeNo, offset: u64, size: u32) -> io::Result<Vec<u8>> {
        let node = self.node(ino)?;
        let TreeValue::File { id, .. } = self.value(&node)? else { return Err(invalid("not a regular file")); };
        if size > 8 * 1024 * 1024 { return Err(invalid("oversized read")); }
        let mut out = Vec::with_capacity(size as usize);
        while out.len() < size as usize {
            let at = offset.checked_add(out.len() as u64).ok_or_else(|| invalid("offset overflow"))?;
            let bytes = self.view.range(&id, at, size as usize - out.len())?;
            if bytes.is_empty() { break; }
            out.extend_from_slice(&bytes);
        }
        Ok(out)
    }
    fn list(&self, node: &Node) -> io::Result<Vec<(INodeNo, FileType, String)>> {
        let value=self.value(node)?;
        let parent = Node {root: node.root.clone(), path: node.path.parent().unwrap_or(RepoPath::root()).to_owned()};
        let mut entries = vec![(self.inode(node), FileType::Directory, ".".into()), (self.inode(&parent), FileType::Directory, "..".into())];
        let id = match value {
            TreeValue::Tree(id)=>id,
            // Gitlinks are directories exactly as an uninitialized Git submodule.
            // The external commit ID is stored in the native tree; never fetch or invent its contents.
            TreeValue::GitSubmodule(_)=>return Ok(entries),
            _=>return Err(invalid("not a directory")),
        };
        let tree = futures::executor::block_on(self.view.store.get_tree(node.path.clone(), &id)).map_err(io::Error::other)?;
        for e in tree.entries_non_recursive() {
            let name = e.name().to_fs_name().map_err(io::Error::other)?;
            let child = Node { root: node.root.clone(), path: node.path.join(e.name()) };
            entries.push((self.inode(&child), kind(e.value())?, name.to_owned()));
        }
        Ok(entries)
    }
}
impl Filesystem for Fs {
    fn lookup(&self, _: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let result = (|| { let node = self.child(&self.node(parent)?, name)?;
            let ino = self.inode(&node); self.attr(&node, ino) })();
        match result { Ok(attr) => reply.entry(&TTL, &attr, Generation(0)), Err(e) => reply.error(eno(e)) }
    }
    fn getattr(&self, _: &Request, ino: INodeNo, _: Option<FileHandle>, reply: ReplyAttr) {
        match self.node(ino).and_then(|node| self.attr(&node, ino)) {
            Ok(attr) => reply.attr(&TTL, &attr), Err(e) => reply.error(eno(e))
        }
    }
    fn open(&self, _: &Request, ino: INodeNo, flags: OpenFlags, _: bool, reply: ReplyOpen) {
        if flags.acc_mode() != OpenAccMode::O_RDONLY { reply.error(Errno::EROFS); return; }
        match self.node(ino).and_then(|n| self.value(&n)) {
            Ok(TreeValue::File { .. }) => reply.opened(FileHandle(ino.0), FopenFlags::FOPEN_DIRECT_IO),
            Ok(_) => reply.error(Errno::EISDIR), Err(e) => reply.error(eno(e))
        }
    }
    fn read(&self, _: &Request, ino: INodeNo, fh: FileHandle, offset: u64, size: u32, _: OpenFlags, _: Option<LockOwner>, reply: ReplyData) {
        if fh.0 != ino.0 { reply.error(Errno::EBADF); return; }
        match self.read_file(ino, offset, size) { Ok(bytes) => reply.data(&bytes), Err(e) => reply.error(eno(e)) }
    }
    fn readlink(&self, _: &Request, ino: INodeNo, reply: ReplyData) {
        let result = (|| { let node = self.node(ino)?;
            let TreeValue::Symlink(id) = self.value(&node)? else { return Err(invalid("not a symlink")); };
            futures::executor::block_on(self.view.store.read_symlink(&node.path, &id)).map_err(io::Error::other)
        })();
        match result { Ok(s) => reply.data(s.as_bytes()), Err(e) => reply.error(eno(e)) }
    }
    fn opendir(&self, _: &Request, ino: INodeNo, _: OpenFlags, reply: ReplyOpen) {
        let result = (|| { let node = self.node(ino)?;
            if !matches!(self.value(&node)?, TreeValue::Tree(_) | TreeValue::GitSubmodule(_)) { return Err(invalid("not a directory")); }
            let mut i = self.index.lock().unwrap();
            i.next_dir += 1;
            let fh = i.next_dir;
            i.dirs.insert(fh, node);
            Ok(fh)
        })();
        match result { Ok(fh) => reply.opened(FileHandle(fh), FopenFlags::empty()), Err(e) => reply.error(eno(e)) }
    }
    fn readdir(&self, _: &Request, _: INodeNo, fh: FileHandle, offset: u64, mut reply: ReplyDirectory) {
        let node = self.index.lock().unwrap().dirs.get(&fh.0).cloned();
        match node.ok_or_else(missing).and_then(|n| self.list(&n)) {
            Ok(entries) => {
                for (index, (ino, kind, name)) in entries.into_iter().enumerate().skip(offset as usize) {
                    if reply.add(ino, index as u64 + 1, kind, name) { break; }
                }
                reply.ok();
            },
            Err(e) => reply.error(eno(e)),
        }
    }
    fn releasedir(&self, _: &Request, _: INodeNo, fh: FileHandle, _: OpenFlags, reply: ReplyEmpty) {
        self.index.lock().unwrap().dirs.remove(&fh.0);
        reply.ok();
    }
}
pub fn mount(view: Projection, directory: &Path) -> io::Result<()> {
    let meta = std::fs::metadata(directory)?;
    if !meta.is_dir() || std::fs::read_dir(directory)?.next().is_some() { return Err(invalid("mountpoint must be an empty directory")); }
    let fs = Fs { view, index: Mutex::new(Index::default()), uid: meta.uid(), gid: meta.gid() };
    let mut config = fuser::Config::default();
    config.mount_options = vec![fuser::MountOption::RO, fuser::MountOption::NoDev, fuser::MountOption::NoSuid,
        fuser::MountOption::DefaultPermissions, fuser::MountOption::FSName("slicevcs-projection".into())];
    // FUSE callbacks run outside the CLI async executor.
    fuser::mount(fs, directory, &config)
}
