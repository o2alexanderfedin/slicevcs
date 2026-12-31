#!/usr/bin/env bash
# Local worker: real pinned native history, disposable Git destinations,
# deterministic staging stall, policy fencing and uncertain CAS replay.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
case "$(stat -f -c %t "$WORKROOT")" in
  ef53|58465342|9123683e|2fc12fc1|f2f52010|1021994) base="$WORKROOT/git-mirror-worker-${PACKED_TREES:-0}" ;;
  *) base=$(mktemp -d /dev/shm/slicevcs-worker-fixture-XXXXXXXX); trap 'rm -rf -- "$base"' EXIT ;;
esac
mkdir -p "$base/config"
export JJ_USER=SliceVCS-Test JJ_EMAIL=test@example.invalid JJ_CONFIG_DIR="$base/config"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME=Original GIT_AUTHOR_EMAIL=original@example.invalid GIT_COMMITTER_NAME=Original GIT_COMMITTER_EMAIL=original@example.invalid
mode=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then mode+=(--packed-trees); fi
for pooled in 0 1; do
  root="$base/$pooled"
  mkdir -p "$root/native"
  flags=()
  if [[ "$pooled" == 1 ]]; then
    "$BIN" pool-init "$root/pool"
    flags=(--pool "$root/pool")
  fi
  cd "$root/native"
  "$BIN" init-slice "${mode[@]}" "${flags[@]}"
  python3 - "$BIN" "$root" "$pooled" <<'PY'
import json,os,pathlib,shutil,signal,subprocess,sys,time
binary,root,pooled=sys.argv[1:]
root=pathlib.Path(root)
dest=root/"mirror"
next_dest=root/"next-mirror"
budget_dest=root/"budget-mirror"
scratch=pathlib.Path(".jj/repo/git-mirror-worker-v1")
pin_active=(root/"pool" if pooled=="1" else pathlib.Path(".jj/repo/store"))/".slicevcs-mirror-pack-pin-v1/active"
outbox=pathlib.Path(".jj/repo/git-mirror-outbox-v1.json")
realgit=shutil.which("git")
assert realgit
shim=root/"shim";shim.mkdir()
script=shim/"git"
script.write_text("""#!/usr/bin/env python3
import os,pathlib,subprocess,sys,time
args=sys.argv[1:]
mode=os.environ.get("SHIM_MODE","")
real=os.environ["REAL_GIT"]
if mode=="stall" and "hash-object" in args and any("stage.git" in a for a in args):
    ready=pathlib.Path(os.environ["SHIM_READY"])
    if not ready.exists():
        ready.write_text("staging")
        release=pathlib.Path(os.environ["SHIM_RELEASE"])
        until=time.monotonic()+45
        while not release.exists():
            if time.monotonic()>until:sys.exit(88)
            time.sleep(.02)
if mode=="uncertain" and "update-ref" in args and os.environ["SHIM_DEST"] in args:
    result=subprocess.run([real,*args])
    sys.exit(73 if result.returncode==0 else result.returncode)
os.execv(real,[real,*args])
""")
script.chmod(0o700)
def call(*args,env=None):
    return subprocess.run([binary,*args],check=True,capture_output=True,timeout=30,env=env).stdout
def worker(*args,env=None):
    return json.loads(call("mirror","worker","--once",*args,env=env))
def git(path,*args):
    return subprocess.run([realgit,"--git-dir",str(path),*args],check=True,capture_output=True,timeout=15).stdout
def mirror_ref(path):
    return git(path,"rev-parse","refs/heads/main").decode().strip()
def data(v):
    return bytes([(n+v)%256 for n in range(256)])*8192
def publish(v,first=False):
    payload=data(v);pathlib.Path("payload").write_bytes(payload)
    call("file","track","--include-ignored","payload")
    call("commit","-m",f"native {v}")
    nid=call("log","-r","@-","--no-graph","-T","commit_id").decode()
    assert call("file","show","-r",nid,"payload")==payload
    call("bookmark","create" if first else "set","main","-r",nid)
    return nid
def current(path,v):
    assert git(path,"show","refs/heads/main:payload")==data(v)
    git(path,"fsck","--full","--strict","--no-dangling")
    return mirror_ref(path)
def inventory(path):
    files=[str(p.relative_to(path)) for p in (path/"objects").glob("*/*") if p.is_file()]
    return (mirror_ref(path),(path/"SLICEVCS_MIRROR_MAP_V1.json").read_bytes(),sorted(files))
def env_for(mode,tag):
    env=os.environ.copy();env.update(PATH=str(shim)+os.pathsep+env["PATH"],REAL_GIT=realgit,SHIM_MODE=mode,
        SHIM_READY=str(root/(tag+".ready")),SHIM_RELEASE=str(root/(tag+".release")),SHIM_DEST=str(next_dest))
    return env
def start_stall(tag):
    env=env_for("stall",tag)
    proc=subprocess.Popen([binary,"mirror","worker","--once"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True)
    until=time.monotonic()+30
    while not pathlib.Path(env["SHIM_READY"]).exists():
        assert proc.poll() is None,(proc.returncode,proc.stderr.read().decode())
        assert time.monotonic()<until,"staging barrier not reached"
        time.sleep(.02)
    assert (scratch/"active").is_dir() and pin_active.is_dir()
    return proc,env
def finish(prop,env):
    pathlib.Path(env["SHIM_RELEASE"]).touch()
    out,err=prop.communicate(timeout=30)
    assert prop.returncode==0,(prop.returncode,err,out)
    return json.loads(out)
def kill(prop):
    if prop.poll() is None:os.killpg(prop.pid,signal.SIGKILL);prop.wait(timeout=10)
# Default-on but inert with no configured destination or scratch.
r=worker();assert r["state"]=="unconfigured" and not scratch.exists() and not dest.exists(),r
A=publish(1,True)
call("mirror","configure",str(dest),"--bookmark","main")
r=worker();assert r["state"]=="synced" and r["native_head"]==A,r
GA=current(dest,1)
assert worker()["state"]=="synced"
baseline=inventory(dest)
B=publish(2)
prop,env=start_stall("superseded")
try:
    # Private staging is stalled before hash-object writes, no native/policy
    # admission is held. Actual independent commit/ref and opt-out/reconfigure.
    assert inventory(dest)==baseline and prop.poll() is None
    C=publish(3)
    call("mirror","disable")
    call("mirror","configure",str(next_dest),"--bookmark","main")
    call("mirror","enable")
    assert prop.poll() is None and not next_dest.exists()
    r=finish(prop,env);assert r["state"]=="superseded",r
finally:kill(prop)
assert inventory(dest)==baseline and not next_dest.exists(),"stale generation wrote to destination"
assert not (scratch/"active").exists() and not pin_active.exists()
r=worker();assert r["state"]=="synced" and r["native_head"]==C,r
GC=current(next_dest,3)
assert git(next_dest,"rev-parse","refs/heads/main~2").decode().strip()==GA
# Actual crash in private staging before destination object installation.
D=publish(4)
before=inventory(next_dest)
prop,env=start_stall("crash")
kill(prop)
assert (scratch/"active").exists() and pin_active.exists()
assert inventory(next_dest)==before
r=worker();assert r["state"]=="synced" and r["native_head"]==D,r
GD=current(next_dest,4)
assert not (scratch/"active").exists() and not pin_active.exists()
assert r["counts"]["files_written"]==1 and r["counts"]["cache_hits"]>0,r
# Lost-success acknowledgement after real local Git CAS (not a fabricated ref).
E=publish(5)
r=worker(env=env_for("uncertain","cas"));assert r["state"]=="retry" and r["failure"]["kind"]=="transient",r
actual=current(next_dest,5)
m=json.loads((next_dest/"SLICEVCS_MIRROR_MAP_V1.json").read_text())
assert m["published"]==GD and m["pending"]==actual
r=worker("--retry");assert r["state"]=="unchanged" and r["native_head"]==E and r["git_head"]==actual,r
m=json.loads((next_dest/"SLICEVCS_MIRROR_MAP_V1.json").read_text())
assert m["published"]==actual and m["pending"] is None
assert json.loads(outbox.read_text())["state"]=="synced"
# Diverged local mirror is permanent, never force-updated or spam retried.
git(next_dest,"update-ref","refs/heads/main",GD,actual)
F=publish(6)
r=worker();assert r["state"]=="permanent" and r["failure"]["kind"]=="permanent",r
again=worker();assert again["state"]=="permanent" and again["failure"]==r["failure"],again
assert mirror_ref(next_dest)==GD
# Private raw stage budget checked before destination installation.
call("mirror","configure",str(budget_dest),"--bookmark","main")
r=worker("--max-stage-bytes","1")
assert r["state"]=="permanent" and "budget" in r["failure"]["message"] and not budget_dest.exists(),r
r=worker("--retry");assert r["state"]=="synced" and r["native_head"]==F,r
current(budget_dest,6)
assert inventory(dest)==baseline and mirror_ref(next_dest)==GD
print("GIT_MIRROR_WORKER_PASS pooled="+pooled)
PY
done
# Check raw imported Git ancestor identity and original unreachable branch
# exclusion through the worker rather than only the manual export route.
mkdir -p "$base/original"
cd "$base/original"
git init -q --object-format=sha1 -b main
printf original > payload;git add payload;git commit -qm initial
A=$(git rev-parse HEAD)
git switch -qc side
printf secret > private-side;git add private-side;git commit -qm side
SIDE=$(git rev-parse HEAD:private-side)
git switch -q main
git clone -q --mirror . "$base/original.git"
cd "$base"
"$BIN" import-git "$base/original.git" "$base/imported" "${mode[@]}"
cd "$base/imported"
"$BIN" new main
printf native > native
"$BIN" commit -m native
N=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark set main -r "$N"
"$BIN" mirror configure "$base/imported-mirror" --bookmark main
"$BIN" mirror worker --once | python3 -c 'import json,sys;r=json.load(sys.stdin);assert r["state"]=="synced",r'
test "$(git --git-dir="$base/imported-mirror" rev-parse main^)" = "$A"
test "$(git --git-dir="$base/imported-mirror" show main:native)" = native
if git --git-dir="$base/imported-mirror" cat-file -e "$SIDE";then echo 'unselected original object exported';exit 1;fi
git --git-dir="$base/imported-mirror" fsck --full --strict --no-dangling
echo GIT_MIRROR_WORKER_IMPORTED_PASS
