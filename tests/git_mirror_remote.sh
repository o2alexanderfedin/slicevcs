#!/usr/bin/env bash
# Scoped Git transport qualification against independent disposable LOCAL
# bare receivers only. HTTPS/SSH URL config tested without contacting them.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
case "$(stat -f -c %t "$WORKROOT")" in
  ef53|58465342|9123683e|2fc12fc1|f2f52010|1021994) base="$WORKROOT/git-mirror-remote-${PACKED_TREES:-0}" ;;
  *) base=$(mktemp -d /dev/shm/slicevcs-remote-fixture-XXXXXXXX);trap 'rm -rf -- "$base"' EXIT ;;
esac
mkdir -p "$base/config"
export JJ_USER=SliceVCS-Test JJ_EMAIL=test@example.invalid JJ_CONFIG_DIR="$base/config"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.invalid GIT_COMMITTER_NAME=Fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
mode=()
if [[ "${PACKED_TREES:-0}" == 1 ]];then mode+=(--packed-trees);fi
for pooled in 0 1;do
  root="$base/$pooled";mkdir -p "$root/native";flags=()
  if [[ "$pooled" == 1 ]];then "$BIN" pool-init "$root/pool";flags=(--pool "$root/pool");fi
  cd "$root/native";"$BIN" init-slice "${mode[@]}" "${flags[@]}"
  python3 - "$BIN" "$root" "$pooled" <<'PY'
import json,os,pathlib,select,shutil,signal,subprocess,sys,time
binary,root,pooled=sys.argv[1:];root=pathlib.Path(root);realgit=shutil.which("git");assert realgit
mirror=root/"mirror.git";receiver=root/"receiver.git";second=root/"second.git";source=root/"source.git";source_receiver=root/"source-receiver.git"
refname="refs/heads/mirrored";untouched="refs/heads/untouched"
remote_policy=pathlib.Path(".jj/repo/git-mirror-remote-policy-v1.json")
journal=pathlib.Path(".jj/repo/git-mirror-remote-journal-v1.json")
scratch=pathlib.Path(".jj/repo/git-mirror-remote-worker-v1")
shim=root/"shim";shim.mkdir();script=shim/"git";audit=root/"audit.jsonl"
script.write_text("""#!/usr/bin/env python3
import json,os,pathlib,subprocess,sys,time
real=os.environ["REAL_GIT"];args=sys.argv[1:];mode=os.environ.get("SHIM_MODE","normal")
audit=pathlib.Path(os.environ["AUDIT"])
def record(value):
    with audit.open("a") as f:f.write(json.dumps(value)+"\\n")
if "ls-remote" in args:
    record({"kind":"probe","url":args[-2],"ref":args[-1]})
if "push" in args:
    assert "--mirror" not in args and not any(a.startswith("--force") or a=="-f" for a in args)
    assert "--no-follow-tags" in args and "--no-signed" in args and "--recurse-submodules=no" in args
    tail=args[args.index("--")+1:];assert len(tail)==2 and not tail[1].startswith("+")
    target,reference=tail[1].split(":",1);assert len(target)==40 and reference.startswith("refs/heads/")
    hook=pathlib.Path(next(a.split("=",1)[1] for a in args if a.startswith("core.hooksPath=")))
    assert hook.name=="trusted-hooks" and (hook/"pre-push").is_file()
    url=tail[0];record({"kind":"push_start","url":url,"ref":reference,"target":target,"mode":mode})
    if mode=="size":
        print("GH001 Large files detected DO_NOT_LOG_TEST_TOKEN",file=sys.stderr);sys.exit(77)
    if mode=="auth":
        print("Authentication failed DO_NOT_LOG_TEST_TOKEN",file=sys.stderr);sys.exit(76)
    if mode=="transient":
        print("temporary connection refused DO_NOT_LOG_TEST_TOKEN",file=sys.stderr);sys.exit(78)
    if mode=="bypass":
        # A fake successful exit with no normal hook invocation/effect must
        # be refused. Never actually use --no-verify or force.
        sys.exit(0)
    if mode=="race":
        subprocess.run([real,"--git-dir",os.environ["RACE_RECEIVER"],"update-ref",reference,os.environ["RACE_NEW"],os.environ["RACE_OLD"]],check=True)
    if mode=="before":
        pathlib.Path(os.environ["READY"]).write_text("before-send")
        until=time.monotonic()+45
        while not pathlib.Path(os.environ["RELEASE"]).exists():
            if time.monotonic()>until:sys.exit(89)
            time.sleep(.02)
    result=subprocess.run([real,*args])
    record({"kind":"push_end","url":url,"ref":reference,"target":target,"approved":(hook/"approved").read_text().strip() if (hook/"approved").exists() else None,"rejected":(hook/"rejected").exists(),"code":result.returncode})
    if mode=="after" and result.returncode==0:
        pathlib.Path(os.environ["READY"]).write_text("accepted")
        until=time.monotonic()+45
        while not pathlib.Path(os.environ["RELEASE"]).exists():
            if time.monotonic()>until:sys.exit(89)
            time.sleep(.02)
    sys.exit(result.returncode)
os.execv(real,[real,*args])
""")
script.chmod(0o700)
def env_for(mode="normal",tag="normal"):
    env=os.environ.copy();env.update(PATH=str(shim)+os.pathsep+env["PATH"],REAL_GIT=realgit,AUDIT=str(audit),SHIM_MODE=mode,READY=str(root/(tag+".ready")),RELEASE=str(root/(tag+".release")))
    return env
def call(*args,check=True,env=None):return subprocess.run([binary,*args],check=check,capture_output=True,timeout=35,env=env)
def remote(*args,check=True,env=None):return call("mirror","remote",*args,check=check,env=env)
def send(*args,mode="normal",env=None):
    q=remote("worker","--once",*args,env=env or env_for(mode))
    assert b"DO_NOT_LOG_TEST_TOKEN" not in q.stdout+q.stderr
    return json.loads(q.stdout)
def git(path,*args,check=True):return subprocess.run([realgit,"--git-dir",str(path),*args],check=check,capture_output=True,timeout=20)
def remote_oid(path,ref=refname):return git(path,"rev-parse",ref).stdout.decode().strip()
def refs(path):return set(git(path,"for-each-ref","--format=%(refname)").stdout.decode().splitlines())
def records():return [json.loads(l) for l in audit.read_text().splitlines()] if audit.exists() else []
def pushes():return [r for r in records() if r["kind"]=="push_start"]
def last_approval():return [r for r in records() if r["kind"]=="push_end"][-1]
def receipt():return json.loads(remote("outbox").stdout)["journal"]["active"]
def publish(i,first=False):
    pathlib.Path("src").mkdir(exist_ok=True);pathlib.Path("src/main.c").write_text(f"int main(void){{return {i};}}\n")
    if first:
        pathlib.Path(".gitignore").write_text("private.bin\n")
        pathlib.Path("private.bin").write_bytes(b"private unique remote-fixture payload\0")
        call("file","track","--include-ignored","private.bin")
    call("commit","-m",f"native {i}")
    n=call("log","-r","@-","--no-graph","-T","commit_id").stdout.decode()
    call("bookmark","create" if first else "set","main","-r",n)
    return n
def local_sync(dest=mirror):
    r=json.loads(call("mirror","worker","--once").stdout);assert r["state"] in ("synced","unchanged"),r
    return remote_oid(dest,"refs/heads/main")
def local_config(path,ref=refname):
    return json.loads(remote("configure","--local-path",str(path),"--ref",ref).stdout)
def init_receiver(p):
    subprocess.run([realgit,"init","--bare","--object-format=sha1","--template=",str(p)],check=True,capture_output=True)
def stall(mode,tag,env=None):
    env=env or env_for(mode,tag)
    proc=subprocess.Popen([binary,"mirror","remote","worker","--once"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True)
    end=time.monotonic()+30
    while not pathlib.Path(env["READY"]).exists():
        assert proc.poll() is None,(proc.returncode,proc.stderr.read().decode())
        assert time.monotonic()<end,"transport barrier not reached"
        time.sleep(.02)
    return proc,env
def kill(proc):
    if proc.poll() is None:os.killpg(proc.pid,signal.SIGKILL);proc.wait(timeout=10)
def finish(proc):
    out,err=proc.communicate(timeout=30);assert proc.returncode==0,(proc.returncode,err,out)
    assert b"DO_NOT_LOG_TEST_TOKEN" not in out+err
    return json.loads(out)
# Local mirror independently works; remote unconfigured is strictly inert.
A=publish(1,True);call("mirror","configure",str(mirror),"--bookmark","main","--mode","full")
GA=local_sync()
assert send()["state"]=="unconfigured" and not remote_policy.exists() and not journal.exists() and not scratch.exists() and not audit.exists()
# URL configuration canonicalizes explicit safe network URLs, never connects.
helper=root/"credential-helper";helper.write_text("#!/bin/sh\nexit 0\n");helper.chmod(0o777)
assert remote("configure","--url","https://github.com/o/r.git","--ref",refname,"--credential-helper",str(helper),check=False).returncode!=0
helper.chmod(0o700)
for bad in ["https://user:DO_NOT_LOG_TEST_TOKEN@host/a.git","http://host/a.git","ext::evil","ssh://git:password@host/repo","https://host/a?token=secret","https://host/a/../repo","file:///tmp/guess"]:
    q=remote("configure","--url",bad,"--ref",refname,check=False)
    assert q.returncode!=0 and b"DO_NOT_LOG_TEST_TOKEN" not in q.stderr
assert not remote_policy.exists()
p=json.loads(remote("configure","--url","https://GitHub.COM:443/o/r.git","--ref",refname,"--credential-helper",str(helper)).stdout)
assert p["config"]["endpoint"]["url"]=="https://github.com/o/r.git" and not audit.exists()
helper.rename(root/"old-helper");helper.write_text("#!/bin/sh\nexit 0\n");helper.chmod(0o700)
assert json.loads(remote("status").stdout)["state"]=="needs_reconfigure"
assert send()["state"]=="needs_reconfigure" and not audit.exists()
p2=json.loads(remote("configure","--url","https://github.com/o/r.git","--ref",refname,"--credential-helper",str(helper)).stdout)
assert p2["generation"]>p["generation"] and not audit.exists()
p=json.loads(remote("configure","--url","ssh://git@EXAMPLE.org:22/o/r.git","--ref",refname).stdout)
assert p["config"]["endpoint"]["url"]=="ssh://git@example.org/o/r.git" and not audit.exists()
assert remote("configure","--url","https://host/o/r.git","--ref","refs/tags/all",check=False).returncode!=0
init_receiver(receiver);init_receiver(second);init_receiver(source_receiver)
wrong=root/"wrong.git";init_receiver(wrong)
assert remote("configure","--local-path",str(mirror),"--ref",refname,check=False).returncode!=0
# Receiver unrelated ref setup in separate disposable local Git repo.
work=root/"unrelated";work.mkdir()
subprocess.run([realgit,"init","-q","--object-format=sha1",str(work)],check=True)
(work/"sentinel").write_text("unrelated")
subprocess.run([realgit,"-C",str(work),"add","sentinel"],check=True)
subprocess.run([realgit,"-C",str(work),"commit","-qm","sentinel"],check=True)
subprocess.run([realgit,"-C",str(work),"push","-q",str(receiver),"HEAD:"+untouched],check=True)
unrelated=remote_oid(receiver,untouched)
# Untrusted URL rewrites in the local owned mirror's Git config cannot
# redirect the private transport stage. Receiver-side unsafe config refuses.
git(wrong,"config","url.file://"+str(receiver)+".insteadOf","file://"+str(wrong))
assert remote("configure","--local-path",str(wrong),"--ref",refname,check=False).returncode!=0
git(wrong,"config","--unset-all","url.file://"+str(receiver)+".insteadOf")
git(mirror,"config","url.file://"+str(wrong)+".insteadOf","file://"+str(receiver))
git(mirror,"config","url.file://"+str(wrong)+".pushInsteadOf","file://"+str(receiver))
p=local_config(receiver);assert p["state"]=="configured"
r=send();assert r["state"]=="delivered" and r["target"]==GA and r["expected"] is None and r["hook_verified"],r
assert last_approval()["approved"]==f"{GA} {refname} "+("0"*40)
assert remote_oid(receiver)==GA and refs(receiver)=={refname,untouched} and remote_oid(receiver,untouched)==unrelated
assert receipt()["state"]=="delivered" and receipt()["hook_verified"] and not refs(wrong)
# Copying a remote policy is not authorization of a different native root.
copied=root/"copied-native";copied.mkdir()
def other(*args):
    return subprocess.run([binary,*args],cwd=copied,check=True,capture_output=True,timeout=30,env=env_for()).stdout
other("init-slice")
other("mirror","configure",str(root/"copied-local.git"),"--bookmark","main","--mode","full")
shutil.copyfile(remote_policy,copied/".jj/repo/git-mirror-remote-policy-v1.json")
nrecords=len(records())
assert json.loads(other("mirror","remote","status"))["state"]=="needs_reconfigure"
assert json.loads(other("mirror","remote","worker","--once"))["state"]=="needs_reconfigure"
assert len(records())==nrecords and remote_oid(receiver)==GA
# Continuous supervisor sends newly synchronized local commit without another
# remote job/manual push. Local worker and remote worker are separate effects.
daemon=subprocess.Popen([binary,"mirror","remote","worker","--interval-ms","100"],env=env_for(),stdout=subprocess.PIPE,stderr=subprocess.PIPE,bufsize=0,start_new_session=True)
def wait_delivered(target):
    end=time.monotonic()+30
    while time.monotonic()<end:
        ready,_,_=select.select([daemon.stdout],[],[],max(0,end-time.monotonic()))
        if not ready:break
        line=daemon.stdout.readline();assert line
        r=json.loads(line)
        if r["state"]=="delivered" and r["target"]==target:return r
    raise AssertionError("remote supervisor did not deliver current local tip")
try:
    wait_delivered(GA)
    B=publish(2);GB=local_sync()
    wait_delivered(GB)
finally:kill(daemon)
assert remote_oid(receiver)==GB
# Permanent remote size rejection, never leak raw server/helper-style output.
C=publish(3);GC=local_sync()
r=send(mode="size");assert r["state"]=="permanent" and r["reason"]=="remote_size_limit",r
count=len(records());assert send()["state"]=="permanent" and len(records())==count
assert remote_oid(receiver)==GB and "DO_NOT_LOG_TEST_TOKEN" not in journal.read_text()
assert send("--retry")["state"]=="delivered";assert remote_oid(receiver)==GC
# Transient pre-hook failure respects persistent backoff and later retry.
D=publish(4);GD=local_sync()
r=send(mode="transient");assert r["state"]=="retry" and r["retry_at_ms"],r
assert remote_oid(receiver)==GC
retry_at=r["retry_at_ms"]
while int(time.time()*1000)<retry_at:time.sleep(.05)
assert send()["state"]=="delivered";assert remote_oid(receiver)==GD
# Authentication policy stays blocked; a bounded transport timeout before
# hook/acceptance is retryable once actual prior remote SHA is verified.
DA=publish(44);GDA=local_sync()
r=send(mode="auth");assert r["state"]=="permanent" and r["reason"]=="remote_auth_or_host_policy",r
assert remote_oid(receiver)==GD and "DO_NOT_LOG_TEST_TOKEN" not in journal.read_text()
assert send("--retry")["state"]=="delivered";GD=GDA
DT=publish(45);GDT=local_sync()
r=send("--timeout-secs","1",env=env_for("before","timeout"))
assert r["state"]=="retry" and remote_oid(receiver)==GD,r
while int(time.time()*1000)<r["retry_at_ms"]:time.sleep(.05)
assert send()["state"]=="delivered";GD=GDT
# Race prior remote ref to a different ancestor BEFORE real push negotiation.
# Without our exact-old guard ordinary fast-forward could wrongly advance.
E=publish(5);GE=local_sync()
F=publish(6);GF=local_sync()
git(receiver,"fetch",str(mirror),"refs/heads/main")
e=env_for("race","race");e.update(RACE_RECEIVER=str(receiver),RACE_NEW=GE,RACE_OLD=GD)
r=send(env=e);assert r["state"]=="permanent" and r["reason"]=="remote_previous_ref_changed",r
assert last_approval()["rejected"] and last_approval()["approved"] is None
assert remote_oid(receiver)==GE
assert send("--retry")["state"]=="delivered" and remote_oid(receiver)==GF
# Fake command success without actual trusted hook invocation/effect refused.
G=publish(7);GG=local_sync()
r=send(mode="bypass");assert r["state"]=="permanent" and r["reason"]=="remote_pre_push_guard_not_verified",r
assert remote_oid(receiver)==GF
assert send("--retry")["state"]=="delivered" and remote_oid(receiver)==GG
# Crash AFTER actual remote accepted normal CAS, BEFORE process can report.
H=publish(8);GH=local_sync()
proc,env=stall("after","crash")
assert remote_oid(receiver)==GH and receipt()["state"]=="pending" and receipt()["expected"]==GG
kill(proc)
pcount=len(pushes())
r=send();assert r["state"]=="delivered" and r["target"]==GH and r["expected"]==GG and len(pushes())==pcount,r
assert receipt()["expected"]==GG
# Opt out after real acceptance but before worker verification: no old
# endpoint query after disable. Re-enable same explicit endpoint reconciles.
I=publish(9);GI=local_sync()
proc,env=stall("after","optout")
assert remote_oid(receiver)==GI
before=len(records())
assert json.loads(remote("disable").stdout)["state"]=="disabled"
r=finish(proc);assert r["state"]=="uncertain",r
assert len(records())==before and remote_oid(receiver)==GI
assert send()["state"]=="disabled" and len(records())==before
assert json.loads(remote("enable").stdout)["state"]=="configured"
r=send("--retry");assert r["state"]=="delivered" and r["target"]==GI and r["expected"]==GH,r
assert receipt()["reconciled_from"] and remote_oid(receiver)==GI
# Pause transport BEFORE real Git push, publish native new tip independently,
# change endpoint under explicit opt-out/reconfiguration, no old ref update.
J=publish(10);GJ=local_sync()
proc,env=stall("before","reconfigure")
assert remote_oid(receiver)==GI
K=publish(11);GK=local_sync()
remote("disable");local_config(second);remote("enable")
r=finish(proc);assert r["state"]=="uncertain",r
assert remote_oid(receiver)==GI and not refs(second)
old_queries=len([x for x in records() if x["kind"]=="probe" and x["url"]=="file://"+str(receiver)])
r=send();assert r["state"]=="delivered" and r["target"]==GK,r
assert remote_oid(second)==GK and remote_oid(receiver)==GI and remote_oid(receiver,untouched)==unrelated
assert len([x for x in records() if x["kind"]=="probe" and x["url"]=="file://"+str(receiver)])==old_queries
retired=json.loads(remote("outbox").stdout)["journal"]["retired_uncertain"]
assert retired and retired[-1]["state"]=="superseded_uncertain"
# A source-filter local mirror needs an explicitly rebound remote. Receiver
# must include only selected projected ref; never send old full binary.
# Explicitly selected benign non-source build input is part of build closure.
# Remove the binary now; old history must not leak it to the new projection.
pathlib.Path("build-inputs").mkdir();pathlib.Path("build-inputs/version.txt").write_text("intended-v1\n")
pathlib.Path("src/verify.c").write_text('#ifndef BUILD_MARKER\n#error required build input is missing\n#endif\n#include <stdio.h>\nint main(void){puts(BUILD_MARKER);return 0;}\n')
pathlib.Path("private.bin").unlink()
publish(11)
call("mirror","configure",str(source),"--bookmark","main","--mode","gitignore")
GS=local_sync(source)
assert send()["state"]=="needs_reconfigure" and remote_oid(second)==GK
local_config(source_receiver,"refs/heads/source")
r=send();assert r["state"]=="delivered" and r["target"]==GS
assert refs(source_receiver)=={"refs/heads/source"}
assert git(source_receiver,"show","refs/heads/source:src/main.c").stdout==b"int main(void){return 11;}\n"
blob=subprocess.run([realgit,"hash-object","--stdin"],input=b"private unique remote-fixture payload\0",check=True,capture_output=True).stdout.decode().strip()
assert git(receiver,"cat-file","-e",blob).returncode==0
assert git(source_receiver,"cat-file","-e",blob,check=False).returncode!=0
git(source_receiver,"fsck","--full","--strict","--no-dangling")
# Endpoint identity replacement at same path is not automatic authorization,
# even when the previous receipt was already delivered.
prior_gen=json.loads(remote("status").stdout)["generation"]
old_receiver=root/"old-source-receiver.git";source_receiver.rename(old_receiver);init_receiver(source_receiver)
nrecords=len(records())
assert json.loads(remote("status").stdout)["state"]=="needs_reconfigure"
assert send()["state"]=="needs_reconfigure" and not refs(source_receiver) and len(records())==nrecords
assert local_config(source_receiver,"refs/heads/source")["generation"]>prior_gen
assert send()["state"]=="delivered"
assert remote_oid(old_receiver,"refs/heads/source")==GS and remote_oid(source_receiver,"refs/heads/source")==GS
assert not refs(wrong)
# Record immutable intended SHA; move the remote branch BEFORE CI checkout.
# A fresh transported clone must build at that exact SHA, not the newer tip.
intended=GS
pathlib.Path("build-inputs/version.txt").write_text("new-tip-v2\n")
publish(12);advanced=local_sync(source)
assert advanced!=intended and send()["state"]=="delivered"
assert remote_oid(source_receiver,"refs/heads/source")==advanced
clean=root/"clean-ci-checkout"
subprocess.run([realgit,"clone","--no-local","--no-checkout","--single-branch","--branch","source",str(source_receiver),str(clean)],check=True,capture_output=True,timeout=20)
def ci_git(*args,check=True):
    return subprocess.run([realgit,"-C",str(clean),*args],check=check,capture_output=True,timeout=20)
assert ci_git("rev-parse","origin/source").stdout.decode().strip()==advanced
ci_git("checkout","--detach",intended)
assert ci_git("rev-parse","HEAD").stdout.decode().strip()==intended
assert not (clean/"private.bin").exists() and ci_git("cat-file","-e",blob,check=False).returncode!=0
assert ci_git("rev-parse","--is-shallow-repository").stdout.strip()==b"false"
artifact=root/"ci-build"
marker=(clean/"build-inputs/version.txt").read_text().strip();assert marker=="intended-v1"
subprocess.run(["cc","-std=c11","-Wall","-Werror",'-DBUILD_MARKER="'+marker+'"',str(clean/"src/verify.c"),"-o",str(artifact)],check=True,capture_output=True,timeout=20)
assert subprocess.run([str(artifact)],check=True,capture_output=True,timeout=10).stdout==b"intended-v1\n"
assert ci_git("rev-parse","HEAD").stdout.decode().strip()==intended
print("GIT_MIRROR_CI_EXACT_SHA_PASS pooled="+pooled)
assert "DO_NOT_LOG_TEST_TOKEN" not in journal.read_text()
print("GIT_MIRROR_REMOTE_TRANSPORT_PASS pooled="+pooled)
PY
done
