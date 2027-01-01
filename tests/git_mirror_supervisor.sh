#!/usr/bin/env bash
# Actual foreground supervisor qualification on disposable local receiver.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}" "${SUPERVISOR:?exact supervisor}"
python3 - "$BIN" "$WORKROOT" "$SUPERVISOR" <<'PY'
import fcntl, json, os, pathlib, shutil, signal, subprocess, sys, tempfile, threading, time
binary,workroot,supervisor=sys.argv[1:]
root=pathlib.Path(tempfile.mkdtemp(prefix="git-mirror-supervisor-",dir=workroot)).resolve()
repo=root/"native";repo.mkdir();mirror=root/"mirror.git";receiver=root/"receiver.git"
env=os.environ.copy();env.update(JJ_USER="Supervisor fixture",JJ_EMAIL="fixture@example.invalid",JJ_CONFIG_DIR=str(root/"config"),GIT_CONFIG_NOSYSTEM="1",GIT_CONFIG_GLOBAL="/dev/null")
pathlib.Path(env["JJ_CONFIG_DIR"]).mkdir()
realgit=shutil.which("git");assert realgit
shim=root/"shim";shim.mkdir();script=shim/"git"
script.write_text("""#!/usr/bin/env python3
import os,pathlib,sys,time
args=sys.argv[1:]
r=pathlib.Path(os.environ['STALL_ROOT'])
if 'push' in args and (r/'stall').exists():
    (r/'stalled-pid').write_text(str(os.getpid()))
    while True:time.sleep(.1)
os.execv(os.environ['REAL_GIT'],[os.environ['REAL_GIT'],*args])
""");script.chmod(0o700)
super_env=env.copy();super_env.update(PATH=str(shim)+os.pathsep+env["PATH"],REAL_GIT=realgit,STALL_ROOT=str(root))
def call(*a,check=True):
    q=subprocess.run([binary,*map(str,a)],cwd=repo,env=env,capture_output=True,timeout=20)
    if check:assert q.returncode==0,(a,q.returncode,q.stdout,q.stderr)
    return q
def remote(*a):return call("mirror","remote",*a)
def git(dest,*a,check=True):
    return subprocess.run([realgit,"--git-dir",str(dest),*map(str,a)],env=env,capture_output=True,check=check,timeout=15)
def oid(dest,ref="refs/heads/main"):
    q=git(dest,"rev-parse","--verify",ref,check=False)
    return q.stdout.decode().strip() if q.returncode==0 else None
def wait_for(pred,desc,timeout=30):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        value=pred()
        if value:return value
        time.sleep(.1)
    raise AssertionError(desc)
def publish(i,first=False):
    (repo/"main.c").write_text(f"int main(void){{return {i};}}\n")
    call("commit","-m",f"native {i}")
    n=call("log","-r","@-","--no-graph","-T","commit_id").stdout.decode()
    call("bookmark","create" if first else "set","main","-r",n)
def current_local():
    if not mirror.exists():return None
    return oid(mirror)
def delivered(i):
    q=git(receiver,"show","refs/heads/mirrored:main.c",check=False)
    if q.returncode==0 and q.stdout==f"int main(void){{return {i};}}\n".encode():
        return oid(receiver,"refs/heads/mirrored")
    return None
def local_version(i):
    if not mirror.exists():return None
    q=git(mirror,"show","refs/heads/main:main.c",check=False)
    return current_local() if q.returncode==0 and q.stdout==f"int main(void){{return {i};}}\n".encode() else None
def start(tag):
    out=root/(tag+".out");err=root/(tag+".err")
    with out.open("wb") as o,err.open("wb") as e:
        p=subprocess.Popen([sys.executable,supervisor,"--repo",str(repo),"--binary",binary,"--interval-ms","100","--timeout-secs","30"],env=super_env,stdout=o,stderr=e,start_new_session=True)
    return p,err
def events(err):
    rows=[]
    for line in err.read_text().splitlines():
        try:rows.append(json.loads(line))
        except (ValueError,TypeError):pass
    return rows
def starts(err,worker):
    return [x["pid"] for x in events(err) if x.get("event")=="started" and x.get("worker")==worker]
def stop(p,err):
    p.send_signal(signal.SIGTERM)
    assert p.wait(timeout=15)==0,err.read_text()
    assert any(x.get("worker")=="supervisor" and x.get("event")=="stopped" for x in events(err))
def dead(pid):
    return not pathlib.Path(f"/proc/{pid}").exists()
call("init-slice")
subprocess.run([realgit,"init","--bare","--object-format=sha1","--template=",str(receiver)],check=True,capture_output=True)
publish(1,True)
p,err=start("first")
try:
    local_pid=wait_for(lambda:starts(err,"local"),"local child unavailable")[0]
    remote_pid=wait_for(lambda:starts(err,"remote"),"remote child unavailable")[0]
    time.sleep(.5)
    assert not mirror.exists() and oid(receiver,"refs/heads/mirrored") is None
    assert json.loads(call("mirror","status").stdout)["state"]=="unconfigured"
    assert json.loads(remote("status").stdout)["state"]=="unconfigured"
    call("mirror","configure",mirror,"--bookmark","main","--mode","full")
    wait_for(lambda:local_version(1),"local config did not activate")
    remote("configure","--local-path",receiver,"--ref","refs/heads/mirrored")
    old=wait_for(lambda:delivered(1),"remote config did not activate")
    # Kill only the local child: independent restart, remote child remains.
    os.kill(local_pid,signal.SIGKILL)
    wait_for(lambda:len(starts(err,"local"))>=2,"local child was not restarted")
    assert starts(err,"remote")==[remote_pid]
    assert any(x.get("worker")=="local" and x.get("event")=="exited" and x.get("restart_seconds")==1.0 for x in events(err))
    publish(2)
    old=wait_for(lambda:delivered(2),"native publication after child restart not delivered")
    # Remote opt-out leaves local worker active. Re-enable restores delivery.
    remote("disable");publish(3)
    wait_for(lambda:local_version(3),"local projection stopped with remote opt-out")
    time.sleep(.5);assert oid(receiver,"refs/heads/mirrored")==old
    remote("enable")
    old=wait_for(lambda:delivered(3),"remote re-enable failed")
    # Root opt-out blocks both local and remote without changing native commit.
    # Deterministic short policy-lock contention must not make an explicit
    # disable fail merely because a supervised worker was using the lock.
    with (repo/".jj/repo/git-mirror-policy-v1.lock").open("r+b") as lockfile:
        def acquire():
            try:fcntl.flock(lockfile,fcntl.LOCK_EX|fcntl.LOCK_NB);return True
            except BlockingIOError:return False
        wait_for(acquire,"could not obtain disposable policy lock",timeout=5)
        release=threading.Timer(.3,lambda:fcntl.flock(lockfile,fcntl.LOCK_UN));release.start()
        begin=time.monotonic()
        try:assert json.loads(call("mirror","disable").stdout)["state"]=="disabled"
        finally:release.join()
        assert time.monotonic()-begin>=.2
    publish(4);time.sleep(.5)
    assert local_version(3) and oid(receiver,"refs/heads/mirrored")==old
    call("mirror","enable")
    old=wait_for(lambda:delivered(4),"root re-enable failed")
    # Stall the actual nested process group before Git can send. Orderly
    # supervisor exit must kill/reap it and leave prior remote unchanged.
    (root/"stall").touch();publish(5)
    wait_for(lambda:(root/"stalled-pid").exists(),"nested remote process did not stall")
    nested=int((root/"stalled-pid").read_text())
    assert oid(receiver,"refs/heads/mirrored")==old
    stop(p,err)
    assert dead(nested) and all(dead(pid) for pid in starts(err,"local")+starts(err,"remote"))
    assert oid(receiver,"refs/heads/mirrored")==old
    (root/"stall").unlink()
    p,err=start("second")
    new=wait_for(lambda:delivered(5),"pending receipt did not recover after restart")
    assert new!=old
    stop(p,err)
    assert all(dead(pid) for pid in starts(err,"local")+starts(err,"remote"))
    print("GIT_MIRROR_SUPERVISOR_PASS")
finally:
    if p.poll() is None:
        p.send_signal(signal.SIGTERM)
        p.wait(timeout=15)
PY
