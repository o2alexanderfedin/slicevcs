//! Opt-in bounded regular-file staging over the immutable projection. No eager checkout.
use std::{collections::HashMap, ffi::OsStr, io::{self, Seek, SeekFrom, Write}, os::unix::fs::MetadataExt, path::Path,
    sync::Mutex, time::{Duration, SystemTime, UNIX_EPOCH}};
use fuser::{Filesystem, Request, ReplyEntry, ReplyAttr, ReplyData, ReplyOpen, ReplyDirectory,
    ReplyEmpty, ReplyWrite, ReplyCreate, RenameFlags, BsdFileFlags, TimeOrNow, Owner, WriteFlags, Errno, FopenFlags, Generation, INodeNo, FileHandle, FileAttr, FileType, OpenFlags, OpenAccMode, LockOwner};
use jj_lib::{backend::{TreeId, TreeValue}, repo_path::{RepoPath, RepoPathBuf, RepoPathComponent}};
use crate::projection::{Projection, FileEdit};

// Each successful callback publishes one full-file edit; deliberately cap the
// touched file size (not the workspace), avoiding unbounded temporary data.
const MAX_EDIT: u64 = 64 * 1024 * 1024;
const MAX_REQUEST: usize = 8 * 1024 * 1024;

const ROOT: INodeNo = INodeNo(1);
const TTL: Duration = Duration::ZERO;
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Node { root: TreeId, path: RepoPathBuf }
#[derive(Clone)]
struct OpenFile { ino: INodeNo, node: Node, mode: OpenAccMode, append: bool, operation: String }
#[derive(Default)]
struct Index {
    // Proof-only: inode numbers never reused during a mount, preserving open
    // handles over root switches. Reclaiming forgotten nodes is future work.
    nodes: Vec<Node>,
    numbers: HashMap<Node, u64>,
    dirs: HashMap<u64, Node>,
    next_dir: u64,
    files: HashMap<u64, OpenFile>,
    next_file: u64,
}
struct Fs { view: Projection, index: Mutex<Index>, uid: u32, gid: u32, writable: bool, mutations: Mutex<()> }

fn eno(e: io::Error) -> Errno {
    if e.raw_os_error()==Some(libc::EBADF){return Errno::EBADF;}
    match e.kind() {
        io::ErrorKind::NotFound => Errno::ENOENT,
        io::ErrorKind::PermissionDenied => Errno::EACCES,
        io::ErrorKind::AlreadyExists => Errno::EEXIST,
        io::ErrorKind::WouldBlock => Errno::ESTALE,
        io::ErrorKind::FileTooLarge => Errno::EFBIG,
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
            TreeValue::Tree(_) => (0, if self.writable {0o755} else {0o555}, 2, FileType::Directory),
            TreeValue::GitSubmodule(_) => (0,0o555,2,FileType::Directory),
            TreeValue::File { id, executable, .. } =>
                (self.view.file_len(&id)?, match (self.writable,executable) {(true,true)=>0o755,(true,false)=>0o644,(false,true)=>0o555,(false,false)=>0o444}, 1, FileType::RegularFile),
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
    fn read_file(&self, node: &Node, offset: u64, size: u32) -> io::Result<Vec<u8>> {
        let TreeValue::File { id, .. } = self.value(node)? else { return Err(invalid("not a regular file")); };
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
    fn handle(&self, ino: INodeNo, fh: FileHandle) -> io::Result<OpenFile> {
        self.index.lock().unwrap().files.get(&fh.0).filter(|h|h.ino==ino).cloned()
            .ok_or_else(||io::Error::from_raw_os_error(libc::EBADF))
    }
    fn allocate_handle(&self, ino: INodeNo, node: Node, flags: OpenFlags, operation: String) -> io::Result<FileHandle> {
        let mut index=self.index.lock().unwrap();
        let id=index.next_file.checked_add(1).ok_or_else(||invalid("handle overflow"))?;
        index.next_file=id;
        index.files.insert(id,OpenFile {ino,node,mode:flags.acc_mode(),append:flags.0 & libc::O_APPEND != 0,operation});
        Ok(FileHandle(id))
    }
    // Update the caller's inode after its own edit; already-open read handles
    // retain their own immutable Node. Mutations serialize in-process and CAS
    // on the persistent root for other processes.
    fn rebind(&self, ino: INodeNo, node: Node, fh: Option<FileHandle>) {
        let mut index=self.index.lock().unwrap();
        if let Some(old)=index.nodes.get_mut((ino.0-2) as usize) {
            let previous=std::mem::replace(old,node.clone());
            if index.numbers.get(&previous)==Some(&ino.0) {index.numbers.remove(&previous);}
            index.numbers.insert(node.clone(),ino.0);
        }
        if let Some(fh)=fh {
            if let Some(h)=index.files.get_mut(&fh.0){h.node=node;}
        }
    }
    fn fresh(&self,node: &Node,expected_operation: Option<&str>) -> io::Result<String> {
        let (root,op)=self.view.generation()?;
        if root != node.root || expected_operation.is_some_and(|expected|expected!=op) {return Err(io::Error::new(io::ErrorKind::WouldBlock,"stale projection generation; reopen path"));}
        Ok(op)
    }
    fn stage(&self,node: &Node,operation:&str,edit: FileEdit) -> io::Result<Node> {
        let root=futures::executor::block_on(self.view.stage_at(&node.root,operation,&node.path,edit))?;
        Ok(Node {root,path:node.path.clone()})
    }
    fn edit_regular(&self,node: &Node,truncate: Option<u64>,patch: Option<(u64,&[u8])>,append: bool,operation:&str) -> io::Result<Node> {
        self.fresh(node,Some(operation))?;
        let TreeValue::File { id, .. }=self.value(node)? else {return Err(invalid("not a regular file"));};
        let old_len=self.view.file_len(&id)?;
        let preserve=truncate.unwrap_or(old_len).min(old_len);
        let offset=patch.map(|(off,_)|if append {old_len}else{off});
        let end=match (patch,offset) { (Some((_,data)),Some(at))=>at.checked_add(data.len() as u64).ok_or_else(||invalid("offset overflow"))?, _=>0 };
        let new_len=truncate.unwrap_or(old_len).max(end);
        if preserve>MAX_EDIT || new_len>MAX_EDIT {return Err(io::Error::new(io::ErrorKind::FileTooLarge,"writable callback exceeds 64 MiB file limit"));}
        let mut source=tempfile::tempfile()?;
        let mut at=0;
        while at<preserve {
            let bytes=self.view.range(&id,at,(preserve-at).min(1024*1024) as usize)?;
            if bytes.is_empty(){return Err(io::Error::new(io::ErrorKind::UnexpectedEof,"short staged file read"));}
            source.write_all(&bytes)?;
            at+=bytes.len() as u64;
        }
        source.set_len(new_len)?;
        if let (Some((_,data)),Some(at))=(patch,offset) {
            source.seek(SeekFrom::Start(at))?;
            source.write_all(data)?;
        }
        source.seek(SeekFrom::Start(0))?;
        self.stage(node,operation,FileEdit::Put {source,replace:true,executable:false})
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
    fn init(&mut self, _: &Request, config: &mut fuser::KernelConfig) -> io::Result<()> {
        // Without ATOMIC_O_TRUNC the kernel can split open(O_TRUNC) into
        // OPEN and a separate handle-less SETATTR. The latter would advance
        // the root but leave the new writer pinned to the pre-truncate root.
        // Require atomic truncate on writable mounts rather than rebinding
        // unrelated/stale handles or silently accepting the split operation.
        if self.writable {
            config.add_capabilities(fuser::InitFlags::FUSE_ATOMIC_O_TRUNC)
                .map_err(|_| io::Error::new(io::ErrorKind::Unsupported,
                    "writable projection requires FUSE_ATOMIC_O_TRUNC"))?;
        }
        Ok(())
    }
    fn lookup(&self, _: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let result = (|| { let node = self.child(&self.node(parent)?, name)?;
            let ino = self.inode(&node); self.attr(&node, ino) })();
        match result { Ok(attr) => reply.entry(&TTL, &attr, Generation(0)), Err(e) => reply.error(eno(e)) }
    }
    fn getattr(&self, _: &Request, ino: INodeNo, fh: Option<FileHandle>, reply: ReplyAttr) {
        let node=match (self.writable,fh) {(true,Some(fh))=>self.handle(ino,fh).map(|h|h.node).or_else(|_|self.node(ino)),_=>self.node(ino)};
        match node.and_then(|node| self.attr(&node, ino)) {
            Ok(attr) => reply.attr(&TTL, &attr), Err(e) => reply.error(eno(e))
        }
    }
    fn open(&self, _: &Request, ino: INodeNo, flags: OpenFlags, _: bool, reply: ReplyOpen) {
        if !self.writable {
            if flags.acc_mode() != OpenAccMode::O_RDONLY { reply.error(Errno::EROFS); return; }
            match self.node(ino).and_then(|n| self.value(&n)) {
                Ok(TreeValue::File { .. }) => reply.opened(FileHandle(ino.0), FopenFlags::FOPEN_DIRECT_IO),
                Ok(_) => reply.error(Errno::EISDIR), Err(e) => reply.error(eno(e))
            }
            return;
        }
        // Do not silently ignore a truncating read-only descriptor.
        if flags.acc_mode()==OpenAccMode::O_RDONLY && flags.0 & libc::O_TRUNC != 0 {
            reply.error(Errno::ENOTSUP); return;
        }
        let _serial=self.mutations.lock().unwrap();
        let result=(|| {
            let mut node=self.node(ino)?;
            if !matches!(self.value(&node)?,TreeValue::File {..}) {return Err(invalid("not a regular file"));}
            let operation=if flags.acc_mode()!=OpenAccMode::O_RDONLY {
                let operation=self.fresh(&node,None)?;
                if flags.0 & libc::O_TRUNC != 0 {
                    node=self.edit_regular(&node,Some(0),None,false,&operation)?;
                    self.rebind(ino,node.clone(),None);
                }
                operation
            } else {String::new()};
            self.allocate_handle(ino,node,flags,operation)
        })();
        match result {Ok(fh)=>reply.opened(fh,FopenFlags::FOPEN_DIRECT_IO),Err(e)=>reply.error(eno(e))}
    }
    fn read(&self, _: &Request, ino: INodeNo, fh: FileHandle, offset: u64, size: u32, _: OpenFlags, _: Option<LockOwner>, reply: ReplyData) {
        let node=if self.writable {
            match self.handle(ino,fh) {
                Ok(h) if h.mode!=OpenAccMode::O_WRONLY=>Ok(h.node),
                _=>{reply.error(Errno::EBADF);return;}
            }
        } else {
            if fh.0 != ino.0 { reply.error(Errno::EBADF); return; }
            self.node(ino)
        };
        match node.and_then(|n|self.read_file(&n, offset, size)) { Ok(bytes) => reply.data(&bytes), Err(e) => reply.error(eno(e)) }
    }
    fn write(&self,_:&Request,ino:INodeNo,fh:FileHandle,offset:u64,data:&[u8],_:WriteFlags,_:OpenFlags,_:Option<LockOwner>,reply:ReplyWrite) {
        if !self.writable {reply.error(Errno::EROFS);return;}
        if data.len()>MAX_REQUEST {reply.error(Errno::EFBIG);return;}
        let _serial=self.mutations.lock().unwrap();
        let result=(||{
            let h=self.handle(ino,fh)?;
            if h.mode==OpenAccMode::O_RDONLY{return Err(io::Error::from_raw_os_error(libc::EBADF));}
            if data.is_empty(){return Ok(());}
            let next=self.edit_regular(&h.node,None,Some((offset,data)),h.append,&h.operation)?;
            self.rebind(ino,next,Some(fh));
            Ok(())
        })();
        match result {Ok(())=>reply.written(data.len() as u32),Err(e)=>reply.error(eno(e))}
    }
    fn setattr(&self,_:&Request,ino:INodeNo,mode:Option<u32>,uid:Option<u32>,gid:Option<u32>,
        size:Option<u64>,atime:Option<TimeOrNow>,_mtime:Option<TimeOrNow>,_ctime:Option<SystemTime>,
        fh:Option<FileHandle>,crtime:Option<SystemTime>,chgtime:Option<SystemTime>,bkuptime:Option<SystemTime>,
        flags:Option<BsdFileFlags>,_:bool,reply:ReplyAttr) {
        if !self.writable {reply.error(Errno::EROFS);return;}
        // Only truncate: no metadata-only changes, ownership or chmod.
        if size.is_none() || mode.is_some() || uid.is_some() || gid.is_some() || atime.is_some()
            || crtime.is_some() || chgtime.is_some() || bkuptime.is_some()
            || flags.is_some() {reply.error(Errno::ENOTSUP);return;}
        let _serial=self.mutations.lock().unwrap();
        let result=(||{
            let (node,operation)=if let Some(fh)=fh {
                let h=self.handle(ino,fh)?;
                if h.mode==OpenAccMode::O_RDONLY{return Err(io::Error::from_raw_os_error(libc::EBADF));}
                (h.node,h.operation)
            } else {let node=self.node(ino)?; let operation=self.fresh(&node,None)?;(node,operation)};
            let next=self.edit_regular(&node,size,None,false,&operation)?;
            self.rebind(ino,next.clone(),fh);
            self.attr(&next,ino)
        })();
        match result {Ok(attr)=>reply.attr(&TTL,&attr),Err(e)=>reply.error(eno(e))}
    }
    fn create(&self,_:&Request,parent:INodeNo,name:&OsStr,mode:u32,umask:u32,flags:i32,_:bool,owner:Owner,reply:ReplyCreate) {
        if !self.writable {reply.error(Errno::EROFS);return;}
        if owner.uid!=self.uid || owner.gid!=self.gid {reply.error(Errno::EACCES);return;}
        let effective=(mode & !umask)&0o7777;
        if !matches!(effective,0o644|0o755) {reply.error(Errno::ENOTSUP);return;}
        let _serial=self.mutations.lock().unwrap();
        let result=(||{
            let p=self.node(parent)?;
            let operation=self.fresh(&p,None)?;
            if !matches!(self.value(&p)?,TreeValue::Tree(_)){return Err(invalid("parent is not a projected directory"));}
            let node=self.child(&p,name)?;
            let next=self.stage(&node,&operation,FileEdit::Put {source:tempfile::tempfile()?,replace:false,executable:effective==0o755})?;
            let ino=self.inode(&next);
            let fh=self.allocate_handle(ino,next.clone(),OpenFlags(flags),operation)?;
            let attr=self.attr(&next,ino)?;
            Ok((attr,fh))
        })();
        match result {Ok((attr,fh))=>reply.created(&TTL,&attr,Generation(0),fh,FopenFlags::FOPEN_DIRECT_IO),Err(e)=>reply.error(eno(e))}
    }
    fn unlink(&self,_:&Request,parent:INodeNo,name:&OsStr,reply:ReplyEmpty) {
        if !self.writable {reply.error(Errno::EROFS);return;}
        let _serial=self.mutations.lock().unwrap();
        let result=(||{
            let p=self.node(parent)?;
            let operation=self.fresh(&p,None)?;
            let node=self.child(&p,name)?;
            self.stage(&node,&operation,FileEdit::Remove).map(|_|())
        })();
        match result {Ok(())=>reply.ok(),Err(e)=>reply.error(eno(e))}
    }
    fn rename(&self,_:&Request,parent:INodeNo,name:&OsStr,newparent:INodeNo,newname:&OsStr,
        flags:RenameFlags,owner:Option<Owner>,reply:ReplyEmpty) {
        if !self.writable {reply.error(Errno::EROFS);return;}
        // Only same-directory POSIX rename/replace, not renameat2 exchange,
        // no-replace or whiteout (including platform-specific flags).
        if !flags.is_empty() || owner.is_some() || parent!=newparent {
            reply.error(Errno::ENOTSUP);return;
        }
        let _serial=self.mutations.lock().unwrap();
        let result=(||{
            let p=self.node(parent)?;
            let operation=self.fresh(&p,None)?;
            if !matches!(self.value(&p)?,TreeValue::Tree(_)){return Err(invalid("rename parent is not a projected directory"));}
            let from=self.child(&p,name)?;
            let to=self.child(&p,newname)?;
            let source_ino=self.index.lock().unwrap().numbers.get(&from).copied().map(INodeNo);
            let root=futures::executor::block_on(self.view.rename_at(&p.root,&operation,&from.path,&to.path))?;
            if root!=p.root {
                // The kernel may move the source dentry to its new name rather
                // than lookup a fresh inode. Follow that inode for new opens;
                // every existing OpenFile retains the captured immutable Node.
                if let Some(ino)=source_ino {
                    self.rebind(ino,Node {root:root.clone(),path:to.path},None);
                }
                // An open directory stream has its own pinned Node. Refresh
                // only the parent inode for subsequent child lookups.
                if parent!=ROOT {self.rebind(parent,Node {root,path:p.path},None);}
            }
            Ok(())
        })();
        match result {Ok(())=>reply.ok(),Err(e)=>reply.error(eno(e))}
    }
    fn flush(&self,_:&Request,ino:INodeNo,fh:FileHandle,_:LockOwner,reply:ReplyEmpty) {
        // No deferred dirty data: each successful write stages and syncs before
        // replying. Repeated flush and fsync never republish a stale root.
        if !self.writable {reply.error(Errno::ENOSYS);}else if self.handle(ino,fh).is_err(){reply.error(Errno::EBADF);}else{reply.ok();}
    }
    fn fsync(&self,_:&Request,ino:INodeNo,fh:FileHandle,_:bool,reply:ReplyEmpty) {
        if self.writable && self.handle(ino,fh).is_err(){reply.error(Errno::EBADF);}else{reply.ok();}
    }
    fn release(&self,_:&Request,_:INodeNo,fh:FileHandle,_:OpenFlags,_:Option<LockOwner>,_:bool,reply:ReplyEmpty) {
        if self.writable {self.index.lock().unwrap().files.remove(&fh.0);}
        reply.ok();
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
pub fn mount(view: Projection, directory: &Path) -> io::Result<()> { mount_mode(view,directory,false) }

pub fn mount_mode(view: Projection, directory: &Path, writable: bool) -> io::Result<()> {
    if writable {view.require_writable()?;}
    let meta = std::fs::metadata(directory)?;
    if !meta.is_dir() || std::fs::read_dir(directory)?.next().is_some() { return Err(invalid("mountpoint must be an empty directory")); }
    let fs = Fs { view, index: Mutex::new(Index::default()), uid: meta.uid(), gid: meta.gid(), writable, mutations: Mutex::new(()) };
    let mut config = fuser::Config::default();
    config.mount_options = vec![if writable {fuser::MountOption::RW} else {fuser::MountOption::RO}, fuser::MountOption::NoDev, fuser::MountOption::NoSuid,
        fuser::MountOption::DefaultPermissions, fuser::MountOption::FSName("slicevcs-projection".into())];
    // FUSE callbacks run outside the CLI async executor.
    fuser::mount(fs, directory, &config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{native_ignore_tests::fixture,projection::{Factory,Projected}};
    use futures::executor::block_on;

    #[test]
    fn errors_have_the_expected_numbers() {
        use io::ErrorKind::*;
        for (kind,number) in [(NotFound,Errno::ENOENT),(PermissionDenied,Errno::EACCES),(AlreadyExists,Errno::EEXIST),
            (WouldBlock,Errno::ESTALE),(FileTooLarge,Errno::EFBIG),(InvalidInput,Errno::EINVAL),
            (Unsupported,Errno::ENOTSUP),(InvalidData,Errno::EIO)] {
            assert_eq!(eno(io::Error::new(kind,"fixture")),number,"{kind:?}");
        }
        assert_eq!(eno(io::Error::from_raw_os_error(libc::EBADF)),Errno::EBADF);
    }

    #[test]
    fn unknown_inodes_and_handles_are_refused() {
        let temp=tempfile::tempdir().unwrap();
        let (workspace,_repo)=block_on(fixture(temp.path(),&Factory {writable:true}));
        let view=workspace.working_copy().downcast_ref::<Projected>().unwrap().projection();
        let fs=Fs {view,index:Mutex::default(),uid:0,gid:0,writable:true,mutations:Mutex::default()};
        let root=fs.node(ROOT).unwrap();
        let operation=fs.fresh(&root,None).unwrap();
        let file=fs.child(&root,OsStr::new("f")).unwrap();
        let file=fs.stage(&file,&operation,FileEdit::Put {source:tempfile::tempfile().unwrap(),replace:false,executable:false}).unwrap();
        for ino in [INodeNo(0),INodeNo(2)] {
            assert_eq!(eno(fs.node(ino).unwrap_err()),Errno::ENOENT);
        }
        let ino=fs.inode(&file);
        assert_eq!(fs.node(ino).unwrap(),file);
        assert_eq!(eno(fs.list(&file).unwrap_err()),Errno::EINVAL);
        // The root node is older than the edit.
        assert_eq!(eno(fs.fresh(&root,None).unwrap_err()),Errno::ESTALE);
        // A handle belongs to one inode.
        let handle=fs.allocate_handle(ino,file.clone(),OpenFlags(libc::O_RDONLY),operation).unwrap();
        assert!(fs.handle(ino,handle).unwrap().node==file);
        for (ino,handle) in [(ROOT,handle),(ino,FileHandle(handle.0+1))] {
            assert_eq!(eno(fs.handle(ino,handle).err().unwrap()),Errno::EBADF);
        }
    }
}
