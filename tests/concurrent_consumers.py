#!/usr/bin/env python3
"""Single-host read-only consumer test. Separate preparation, readiness and useful work."""
import concurrent.futures as cf
import fcntl, hashlib, json, os, pathlib as P, random, shutil, stat, struct, subprocess as sp, sys, threading, time
BIN=os.environ["BIN"]; root=P.Path(os.environ["WORKROOT"]).resolve()/"consumer-fanout"
root.mkdir(parents=True,exist_ok=False)
env=os.environ.copy();env.update(JJ_USER="SliceVCS-Test",JJ_EMAIL="fixture@example.invalid",JJ_CONFIG_DIR=str(root/"config"))
(root/"config").mkdir()
def log(**row): print(json.dumps(row,sort_keys=True),flush=True)
def run(args,cwd=None,**kw): return sp.run([str(x) for x in args],cwd=cwd,env=env,check=True,text=True,**kw)
def output(args,cwd=None): return run(args,cwd,stdout=sp.PIPE).stdout.strip()
def timed(fn):
 t=time.monotonic_ns(); result=fn();return result,(time.monotonic_ns()-t)/1e9
def digest(p): 
 with p.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()
def manifest(path,projection=False):
 rows=[]
 for p in sorted(path.rglob("*")):
  n=p.relative_to(path).as_posix()
  if n.split("/")[0] in (".git",".jj"):continue
  s=p.lstat();mode=stat.S_IMODE(s.st_mode)
  if stat.S_ISLNK(s.st_mode): rows.append((n,"link",os.readlink(p)))
  elif stat.S_ISDIR(s.st_mode):rows.append((n,"dir"))
  elif stat.S_ISREG(s.st_mode):
   if projection:mode&=~0o222
   rows.append((n,"file",mode,s.st_size,digest(p)))
  else:raise RuntimeError(n)
 return rows
def state(path):
 return [(p.relative_to(path).as_posix(),digest(p)) for base in (path/".jj/repo/op_heads",path/".jj/repo/store/commits") for p in sorted(base.rglob("*")) if p.is_file()]
fixture=root/"fixture";fixture.mkdir()
for name in ("src","inputs","build","bin","headers"):(fixture/name).mkdir()
(fixture/"inputs/config").write_text("42\n")
(fixture/"src/app.c").write_text(r'''#include <stdio.h>
#include <stdint.h>
#include <inttypes.h>
int main(void) {
 FILE *f=fopen("inputs/config","r"); int v=0;
 if(!f||fscanf(f,"%d",&v)!=1||v!=42)return 1;
 fclose(f); f=fopen("build/generated.bin","rb"); if(!f)return 2;
 uint64_t h=UINT64_C(14695981039346656037);
 uint64_t n=0; unsigned char b[65536]; size_t k;
 while((k=fread(b,1,sizeof(b),f))!=0){n+=k;for(size_t i=0;i<k;i++){h^=b[i];h*=UINT64_C(1099511628211);}}
 if(ferror(f)||n!=8388608)return 3; fclose(f);
 printf("verified=%d bytes=%" PRIu64 " fnv=%" PRIu64 "\n",v,n,h);
 return 0;
}
''')
(fixture/"build.sh").write_text('#!/bin/sh\nset -eu\ncc -O2 -static -o bin/app src/app.c\n')
(fixture/"build.sh").chmod(0o755)
(fixture/".gitignore").write_text("bin/\nbuild/\n")
(fixture/"current").symlink_to("src/app.c")
(fixture/"build/generated.bin").write_bytes(random.Random(2764).randbytes(8*1024*1024))
shutil.copyfile(fixture/"build/generated.bin",fixture/"build/duplicate.bin")
for i in range(4096):(fixture/"headers"/f"h{i:05d}.h").write_text(f"#define H{i} {i}\n")
run(["./build.sh"],fixture);assert "statically linked" in output(["file",fixture/"bin/app"])
expected=manifest(fixture);expected_ro=manifest(fixture,True)
def useful(path):
 return output(["unshare","-n","--","env","-i","PATH=/nonexistent","./bin/app"],path)
expected_result=useful(fixture)
native=root/"native";git=root/"git"
shutil.copytree(fixture,native,symlinks=True);shutil.copytree(fixture,git,symlinks=True)
def init_native():
 run([BIN,"init-slice"],native)
 run([BIN,"file","track","--include-ignored","bin/app","build/generated.bin","build/duplicate.bin"],native)
 run([BIN,"commit","-m","fixture"],native)
 return output([BIN,"log","-r","@-","--no-graph","-T","commit_id"],native)
def init_git():
 run(["git","init","-q","-b","main"],git);run(["git","config","user.name","Fixture"],git)
 run(["git","config","user.email","fixture@example.invalid"],git);run(["git","add","-f","."],git)
 run(["git","commit","-qm","fixture"],git);run(["git","gc","--quiet"],git)
 return output(["git","rev-parse","HEAD"],git)
nid,nt=timed(init_native);gid,gt=timed(init_git)
assert len(nid)==128 and len(gid)==40
native_before=state(native);assert native_before
log(phase="prepare",native_seconds=nt,git_seconds=gt,native_store_allocated=int(output(["du","-s","-B1",native/".jj"]).split()[0]),git_store_allocated=int(output(["du","-s","-B1",git/".git"]).split()[0]),fixture_paths=len(expected))
# FIEMAP physical extents are optional. Fail closed on unreported/delalloc
# extents; sum union on each device, not per-copy du when sharing.
FIEMAP=0xC020660B; SHARED=0x2000; LAST=1
def extents(p):
 count=4096; buf=bytearray(32+56*count)
 struct.pack_into("=QQIIII",buf,0,0,0xffffffffffffffff,1,0,count,0)
 with p.open("rb") as f:fcntl.ioctl(f,FIEMAP,buf,True)
 mapped=struct.unpack_from("=I",buf,20)[0]
 if mapped>count:raise ValueError("extent count")
 rows=[]
 for i in range(mapped):
  _,physical,length,_,_,flags,*_=struct.unpack_from("=QQQQQIIII",buf,32+56*i)
  if flags&(0x2|0x4|0x8|0x80|0x100|0x200|0x800) or not physical or not length:raise ValueError("unknown extent")
  rows.append((physical,physical+length,flags))
 if rows and not rows[-1][2]&LAST:raise ValueError("truncated extents")
 return rows
def extent_account(paths):
 bydev={}; seen=set()
 for base in paths:
  for p in base.rglob("*"):
   st=p.lstat()
   if not stat.S_ISREG(st.st_mode) or (st.st_dev,st.st_ino) in seen:continue
   seen.add((st.st_dev,st.st_ino))
   bydev.setdefault(st.st_dev,[]).extend((a,b) for a,b,_ in extents(p))
 total=0
 for spans in bydev.values():
  end=0
  for a,b in sorted(spans):
   total+=max(0,b-max(a,end));end=max(end,b)
 return total
def charged(paths):
 return sum(int(output(["du","-s","-B1",p]).split()[0]) for p in paths)
def used(path):
 s=os.statvfs(path);return (s.f_blocks-s.f_bfree)*s.f_frsize
probe=root/"cow-probe";probe.mkdir()
(probe/"a").write_bytes(random.Random(1).randbytes(1024*1024))
cow=False;seed=root/"prepared-git-tree"
try:
 run(["cp","--reflink=always",probe/"a",probe/"b"],stdout=sp.PIPE,stderr=sp.PIPE)
 a,b=extents(probe/"a"),extents(probe/"b")
 assert a and b and any(flags&SHARED for _,_,flags in a) and [(x,y) for x,y,_ in a]==[(x,y) for x,y,_ in b]
 test=extent_account([probe]);assert test<2*1024*1024
 # One ordinary Git checkout as prepared immutable seed. Do not count this
 # as a per-consumer clone, and report creation + storage separately.
 _,seedtime=timed(lambda:run(["git","-C",git,"worktree","add","--detach",seed,gid],stdout=sp.PIPE,stderr=sp.PIPE))
 assert manifest(seed)==expected
 log(phase="cow_prepare",seconds=seedtime,charged_bytes=charged([seed]),unique_file_extent_bytes=extent_account([seed]))
 cow=True
except (sp.CalledProcessError,OSError,ValueError,AssertionError) as exc:
 log(phase="cow_control_unavailable",reason=type(exc).__name__)
finally:shutil.rmtree(probe)
if not cow and seed.exists():run(["git","-C",git,"worktree","remove","--force",seed])
def daemon_mem(pid):
 p=P.Path(f"/proc/{pid}/smaps_rollup")
 if not p.exists():return None
 try:
  vals={l.split(":")[0]:int(l.split()[1]) for l in p.read_text().splitlines() if l.startswith(("Rss:","Pss:"))}
  return vals
 except (OSError,ValueError):return None
def arm(round,mode,n):
 d=root/f"r{round}-{mode}-{n}";d.mkdir();paths=[d/f"view-{i}" for i in range(n)]
 procs={}; lock=threading.Lock();start=time.monotonic_ns();before=used(root)
 def prepare(i):
  p=paths[i]
  if mode=="native":
   p.mkdir()
   # Direct process, no wrapper shell; all mounts hold the same immutable commit.
   out=(d/f"mount-{i}.log").open("w")
   proc=sp.Popen([BIN,"mount-revision",nid,str(p)],cwd=native,env=env,stdout=out,stderr=sp.STDOUT)
   out.close()
   with lock:procs[i]=proc
   for _ in range(300):
    if sp.run(["mountpoint","-q",p]).returncode==0:break
    if proc.poll() is not None:raise RuntimeError("mount process exited")
    time.sleep(.05)
   else:raise RuntimeError("mount timeout")
   assert output(["findmnt","-n","-o","FSTYPE","--mountpoint",p]).startswith("fuse")
   assert "ro" in output(["findmnt","-n","-o","OPTIONS","--mountpoint",p]).split(",")
  elif mode=="git":
   run(["git","-C",git,"worktree","add","--detach",p,gid],stdout=sp.PIPE,stderr=sp.PIPE)
  else:
   p.mkdir();run(["cp","-a","--reflink=always",str(seed)+"/.",p])
   (p/".git").unlink()
  return (time.monotonic_ns()-start)/1e9
 try:
  with cf.ThreadPoolExecutor(max_workers=n) as ex: readiness=list(ex.map(prepare,range(n)))
  allready=(time.monotonic_ns()-start)/1e9
  # Charge only real local backing paths, not virtual mounted file sizes.
  base=[native/".jj"] if mode=="native" else [git/".git"]+([seed] if mode=="cow" else [])
  materialized=[] if mode=="native" else paths
  charged_now=charged(base+materialized)
  try:union=extent_account(base+materialized)
  except (OSError,ValueError):union=None
  delta=used(root)-before # includes unrelated mount/log/storage traffic; diagnostic only.
  mem_before=[daemon_mem(p.pid) for p in procs.values()]
  barrier=threading.Barrier(n);t0=time.monotonic_ns()
  def consume(i):
   scratch=d/f"scratch-{i}";scratch.mkdir();barrier.wait(timeout=30);ts=time.monotonic_ns()
   got=useful(paths[i]);elapsed=(time.monotonic_ns()-ts)/1e9
   assert got==expected_result
   (scratch/"result").write_text(got+"\n")
   return elapsed
  with cf.ThreadPoolExecutor(max_workers=n) as ex: work=list(ex.map(consume,range(n)))
  duration=(time.monotonic_ns()-t0)/1e9
  mem_after=[daemon_mem(p.pid) for p in procs.values()]
  # Validate all views after timed first use, while all remain mounted.
  with cf.ThreadPoolExecutor(max_workers=min(4,n)) as ex:
   for m in ex.map(manifest,paths):assert m==(expected_ro if mode=="native" else expected)
  log(phase="fanout",round=round,mode=mode,consumers=n,readiness_s=readiness,all_ready_s=allready,useful_each_s=work,all_useful_s=duration,charged_bytes=charged_now,unique_file_extent_bytes=union,volume_used_delta_bytes=delta,daemon_memory_before_kib=mem_before,daemon_memory_after_kib=mem_after,verified_paths=len(expected),verified_result=expected_result)
 finally:
  for i,p in enumerate(paths):
   if mode=="native":
    if sp.run(["mountpoint","-q",p]).returncode==0:run(["fusermount3","-u",p])
    if i in procs:
     proc=procs[i]
     if proc.poll() is None:proc.terminate()
     proc.wait(timeout=30)
    assert sp.run(["mountpoint","-q",p]).returncode!=0
   elif mode=="git" and p.exists():run(["git","-C",git,"worktree","remove","--force",p])
   elif p.exists():shutil.rmtree(p)
 assert state(native)==native_before and output(["git","rev-parse","HEAD"],git)==gid
modes=["native","git"]+(["cow"] if cow else [])
for r,order in enumerate((modes,list(reversed(modes)))):
 for n in ((1,8) if r==0 else (8,1)):
  for mode in order:arm(r,mode,n)
if cow:run(["git","-C",git,"worktree","remove","--force",seed])
assert manifest(fixture)==expected
print("CONCURRENT_CONSUMERS_PASS",flush=True)
