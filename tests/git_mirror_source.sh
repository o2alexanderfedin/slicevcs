#!/usr/bin/env bash
# Real CLI Git-ignore projection vs independent real Git index oracle.
# Synthetic data only; no external remote, native history remains whole.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
case "$(stat -f -c %t "$WORKROOT")" in
  ef53|58465342|9123683e|2fc12fc1|f2f52010|1021994) base="$WORKROOT/git-mirror-ignore-${PACKED_TREES:-0}" ;;
  *) base=$(mktemp -d /dev/shm/slicevcs-ignore-fixture-XXXXXXXX); trap 'rm -rf -- "$base"' EXIT ;;
esac
mkdir -p "$base/config"
export JJ_USER=SliceVCS-Test JJ_EMAIL=test@example.invalid JJ_CONFIG_DIR="$base/config"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME=Original GIT_AUTHOR_EMAIL=original@example.invalid GIT_COMMITTER_NAME=Original GIT_COMMITTER_EMAIL=original@example.invalid
mode=()
if [[ "${PACKED_TREES:-0}" == 1 ]];then mode+=(--packed-trees);fi
for pooled in 0 1;do
  root="$base/$pooled";mkdir -p "$root/native";flags=()
  if [[ "$pooled" == 1 ]];then "$BIN" pool-init "$root/pool";flags=(--pool "$root/pool");fi
  cd "$root/native";"$BIN" init-slice "${mode[@]}" "${flags[@]}"
  python3 - "$BIN" "$root" "$pooled" <<'PY'
import json,os,pathlib,shutil,signal,subprocess,sys,time
bin,root,pooled=sys.argv[1:];root=pathlib.Path(root);native=pathlib.Path.cwd()
mirror=root/"ignored.git";full=root/"full.git";oracle=root/"oracle";same=root/"same.git";fresh=root/"fresh.git"
oracle.mkdir();policy=native/".jj/repo/git-mirror-policy-v1.json"
realgit=shutil.which("git")
def call(*args,check=True):
    r=subprocess.run([bin,*map(str,args)],capture_output=True,timeout=60)
    if check and r.returncode:raise AssertionError((args,r.returncode,r.stderr.decode(),r.stdout.decode()))
    return r
def git(repo,*args,check=True,input=None):
    return subprocess.run([realgit,"-C",str(repo),*map(str,args)],capture_output=True,check=check,input=input,timeout=60)
def bare(repo,*args,check=True):
    return subprocess.run([realgit,"--git-dir",str(repo),*map(str,args)],capture_output=True,check=check,timeout=60)
def put(path,data):
    p=pathlib.Path(path);p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(data)
def oid(data):
    return subprocess.run([realgit,"hash-object","--stdin"],input=data,check=True,capture_output=True).stdout.decode().strip()
def absent(dest,blob):
    assert bare(dest,"cat-file","-e",blob,check=False).returncode!=0
    assert blob not in bare(dest,"cat-file","--batch-all-objects","--batch-check=%(objectname)").stdout.decode().splitlines()
def mirror_map(dest):return json.loads((dest/"SLICEVCS_MIRROR_MAP_V1.json").read_text())
def tree(dest,head):return bare(dest,"rev-parse",head+"^{tree}").stdout.decode().strip()
def tip(dest):return bare(dest,"rev-parse","refs/heads/main").stdout.decode().strip()
def worker():
    r=json.loads(call("mirror","worker","--once").stdout)
    assert r["state"]=="synced",r
    return r
def commit(message,first=False):
    call("commit","-m",message)
    commit_id=call("log","-r","@-","--no-graph","-T","commit_id").stdout.decode().strip()
    call("bookmark","create" if first else "set","main","-r",commit_id)
    return commit_id
def native_track(*paths):call("file","track","--include-ignored",*paths)
def force(commit_id,*paths,check=True):return call("mirror","add","-f","--commit",commit_id,"--",*paths,check=check)
def oracle_snapshot(force_paths=()):
    # Keep Git's real index across revisions; copy only the native committed
    # fixture's working tree bytes (never native metadata) to independent Git.
    for p in oracle.iterdir():
        if p.name==".git":continue
        if p.is_dir() and not p.is_symlink():shutil.rmtree(p)
        else:p.unlink()
    for p in native.iterdir():
        if p.name==".jj":continue
        if p.is_symlink():(oracle/p.name).symlink_to(os.readlink(p))
        elif p.is_dir():shutil.copytree(p,oracle/p.name,symlinks=True)
        elif p.name=="large.bin":
            with open(oracle/p.name,"wb") as stream:stream.truncate(p.stat().st_size)
        else:shutil.copy2(p,oracle/p.name)
    git(oracle,"add","-A")
    if force_paths:git(oracle,"add","-f","--",*force_paths)
    result=git(oracle,"write-tree").stdout.decode().strip()
    git(oracle,"commit","--allow-empty","-qm","oracle revision")
    return result
def validate(dest,native_id,expected):
    r=worker();head=tip(dest);assert r["git_head"]==head and r["native_head"]==native_id,r
    assert tree(dest,head)==expected,(head,native_id,expected,tree(dest,head))
    bare(dest,"fsck","--full","--strict","--no-dangling")
    return head

git(oracle,"init","-q","--object-format=sha1","-b","main")
private=b"unique deliberately ignored historical blob\x00\xff"
arbitrary=b"chosen arbitrary binary\x00\xff"
put(".gitignore",b"ignored.bin\n*.tmp\n!important.tmp\nblocked/\n!blocked/keep.bin\n:magic\n")
put("nested/.gitignore",b"*.dat\n!keep.dat\n")
put("ignored.bin",private);put("normal.bin",arbitrary)
put(".env",b"synthetic, not a credential\n")
put("key.pem",b"-----BEGIN OPENSSH PRIVATE KEY-----\nnot a real key\n")
put("tracked.bin",b"initial primary\x00")
put("force-a.tmp",b"chosen force addition\x00")
put("no.tmp",b"ignore this untracked file")
put("important.tmp",b"negation")
put("blocked/keep.bin",b"cannot unignore inside excluded parent")
put("nested/x.dat",b"nested negative")
put("nested/keep.dat",b"nested negation")
put(":magic",b"literal leading colon ignored")
put("odd\nname",b"valid newline name")
put("script",b"#!/bin/sh\nexit 0\n");pathlib.Path("script").chmod(0o755)
os.symlink("ignored.bin","chosen-link")
# Beyond the retired default/max source limits. Sparse/zero-filled but exact
# logical bytes; no size/content-based omission.
with open("large.bin","wb") as stream:stream.truncate(65*1024*1024)
native_track(".")
A=commit("first committed native snapshot",True)
assert call("file","show","-r",A,"ignored.bin").stdout==private
cfg=json.loads(call("mirror","configure",mirror,"--bookmark","main").stdout)
assert cfg["projection"]["mode"]=="gitignore",cfg
call("mirror","disable")
assert force(A,"absent",check=False).returncode!=0
assert force(A,"../tracked.bin",check=False).returncode!=0
assert force(A,"blocked",check=False).returncode!=0
assert force(A,"force-a.tmp").returncode==0
call("mirror","enable")
GA=validate(mirror,A,oracle_snapshot(["force-a.tmp"]))
assert bare(mirror,"show",GA+":normal.bin").stdout==arbitrary
assert bare(mirror,"show",GA+":.env").stdout==b"synthetic, not a credential\n"
assert bare(mirror,"cat-file","-s",GA+":large.bin").stdout.strip()==str(65*1024*1024).encode()
absent(mirror,oid(private))
assert force(A,"no.tmp",check=False).returncode!=0
assert force(A,"force-a.tmp").returncode==0 # idempotent, not a rewrite

# Newly ignored tracked paths remain tracked; newly ignored paths do not.
# Remove historical ignored data from native tip, never materialize its blob.
pathlib.Path("ignored.bin").unlink()
pathlib.Path(".gitignore").write_bytes(pathlib.Path(".gitignore").read_bytes()+b"tracked.bin\nnew.bin\n")
put("tracked.bin",b"edited even though a new ignore rule matches\x00")
put("new.bin",b"new path ignored")
put("force-b.tmp",b"force now")
native_track("new.bin","force-b.tmp")
B=commit("ignore rules change and existing tracked path changes")
force(B,"force-b.tmp")
GB=validate(mirror,B,oracle_snapshot(["force-b.tmp"]))
assert bare(mirror,"rev-parse",GB+"^").stdout.decode().strip()==GA
assert bare(mirror,"show",GB+":tracked.bin").stdout==pathlib.Path("tracked.bin").read_bytes()
absent(mirror,oid(private))
# A removed tracked path becomes untracked; later ignored re-add does not
# appear unless explicitly forced again, just as Git's index operates.
pathlib.Path("tracked.bin").unlink()
C=commit("delete tracked ignored file")
GC=validate(mirror,C,oracle_snapshot())
put("tracked.bin",b"newly recreated while ignored")
native_track("tracked.bin")
D=commit("recreate deleted ignored file")
GD=validate(mirror,D,oracle_snapshot())
assert bare(mirror,"show",GD+":tracked.bin",check=False).returncode!=0
assert mirror_map(mirror)["forced_used"][A]==["force-a.tmp"]
assert mirror_map(mirror)["forced_used"][B]==["force-b.tmp"]

# Ordered merge: a path tracked only by the second Git parent must
# survive a rule from the first parent that would otherwise ignore it.
OD=git(oracle,"rev-parse","HEAD").stdout.decode().strip()
pathlib.Path(".gitignore").write_bytes(pathlib.Path(".gitignore").read_bytes()+b"branch-only.bin\n")
E=commit("main introduces ignore for side file")
GE=validate(mirror,E,oracle_snapshot())
call("new",D)
put("branch-only.bin",b"tracked in second parent")
call("commit","-m","independently tracked branch path")
F=call("log","-r","@-","--no-graph","-T","commit_id").stdout.decode().strip()
git(oracle,"checkout","-qb","side",OD)
oracle_snapshot()
git(oracle,"checkout","-q","main")
git(oracle,"merge","--no-ff","-qm","oracle merge","side")
call("new",E,F)
M=commit("ordered merge with tracked second-parent path")
GM=validate(mirror,M,git(oracle,"rev-parse","HEAD^{tree}").stdout.decode().strip())
GF=mirror_map(mirror)["commits"][F]
assert bare(mirror,"show","-s","--format=%P",GM).stdout.decode().strip()==GE+" "+GF
assert bare(mirror,"show",GM+":branch-only.bin").stdout==b"tracked in second parent"
# Pause a real local projection after its generation is captured. A deliberate
# force-add for this still-unmapped revision must fence the stale stage.
put("late.tmp",b"force-add while worker stages")
native_track("late.tmp")
L=commit("force-add during staged projection")
shim=root/"shim";shim.mkdir();ready=root/"stage-ready";release=root/"stage-release"
script=shim/"git";script.write_text("""#!/usr/bin/env python3
import os,pathlib,sys,time
args=sys.argv[1:]
if "hash-object" in args and any("stage.git" in a for a in args):
    ready=pathlib.Path(os.environ["READY"])
    if not ready.exists():
        ready.touch();end=time.monotonic()+50
        while not pathlib.Path(os.environ["RELEASE"]).exists():
            if time.monotonic()>end:sys.exit(98)
            time.sleep(.02)
os.execv(os.environ["REAL_GIT"],[os.environ["REAL_GIT"],*args])
""")
script.chmod(0o700);env=os.environ.copy();env.update(PATH=str(shim)+os.pathsep+env["PATH"],REAL_GIT=realgit,READY=str(ready),RELEASE=str(release))
proc=subprocess.Popen([bin,"mirror","worker","--once"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True)
try:
    end=time.monotonic()+40
    while not ready.exists():
        assert proc.poll() is None
        assert time.monotonic()<end
        time.sleep(.02)
    force(L,"late.tmp")
    release.touch();out,err=proc.communicate(timeout=30);assert proc.returncode==0,err
    assert json.loads(out)["state"]=="superseded",out
    assert tip(mirror)==GM
finally:
    if proc.poll() is None:os.killpg(proc.pid,signal.SIGKILL);proc.wait()
GL=validate(mirror,L,oracle_snapshot(["late.tmp"]))
# New distinct mirror from same root and its recorded force intents produces
# identical history. No changed projection may adopt old object DB.
call("mirror","configure",same,"--bookmark","main")
assert json.loads(call("mirror","sync").stdout)["git_head"]==GL
assert mirror_map(same)["commits"]==mirror_map(mirror)["commits"]
assert call("mirror","configure",mirror,"--bookmark","main","--mode","full",check=False).returncode!=0
call("mirror","configure",full,"--bookmark","main","--mode","full")
worker()
assert bare(full,"cat-file","-e",oid(private)).returncode==0
assert bare(full,"show",mirror_map(full)["commits"][D]+":tracked.bin").stdout==b"newly recreated while ignored"
# Simulate a persisted legacy Source policy; it is inert, never automatically
# widens path/content selection. Even a now-obsolete recorded ID stays inert.
old=policy.read_bytes();legacy=json.loads(old)
legacy["projection"]={"mode":"source","filter":{"includes":["src"],"excludes":[],"max_file_bytes":128,"keep_messages":False}}
legacy["projection_id"]="0"*128
policy.write_text(json.dumps(legacy))
assert json.loads(call("mirror","status").stdout)["state"]=="needs_reconfigure"
assert json.loads(call("mirror","worker","--once").stdout)["state"]=="needs_reconfigure"
assert call("mirror","configure",full,"--bookmark","main",check=False).returncode!=0
policy.write_bytes(old)
# Explicit new projection may accept a force-add for old history, but the old
# mirrored refs/cache can never be silently reinterpreted on changing back.
call("mirror","configure",fresh,"--bookmark","main")
force(A,"no.tmp")
worker()
assert tip(fresh)!=GL
assert call("mirror","configure",mirror,"--bookmark","main",check=False).returncode!=0
assert tip(mirror)==GL and tip(same)==GL
print("GIT_MIRROR_GITIGNORE_ORACLE_PASS pooled="+pooled)
PY
done
# Imported tracked history is authoritative regardless of .gitignore.
mkdir -p "$base/original";cd "$base/original";git init -q --object-format=sha1 -b main
printf 'tracked.bin\nnew.bin\n' > .gitignore
printf 'already tracked\000\377' > tracked.bin
git add .gitignore;git add -f tracked.bin
ssh-keygen -q -t ed25519 -N "" -f "$base/fixture-signing-key"
git -c gpg.format=ssh -c user.signingkey="$base/fixture-signing-key" commit -S -qm original
ORIGINAL=$(git rev-parse HEAD)
git clone -q --mirror . "$base/original.git"
cd "$base";"$BIN" import-git "$base/original.git" "$base/imported" "${mode[@]}"
cd "$base/imported";"$BIN" new main
printf 'edit preserved\000\377' > tracked.bin
printf 'new ignored binary\000\377' > new.bin
"$BIN" file track --include-ignored new.bin
"$BIN" commit -m native
N=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark set main -r "$N"
"$BIN" mirror configure "$base/imported-mirror" --bookmark main
"$BIN" mirror worker --once | python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="synced",d'
G="$base/imported-mirror"
test "$(git --git-dir="$G" rev-parse main^)" = "$ORIGINAL"
git --git-dir="$G" show main:tracked.bin | cmp - tracked.bin
if git --git-dir="$G" cat-file -e "main:new.bin";then echo 'untracked ignored import descendant leaked';exit 1;fi
git --git-dir="$G" fsck --full --strict --no-dangling
echo GIT_MIRROR_GITIGNORE_IMPORTED_PASS
