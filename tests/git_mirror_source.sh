#!/usr/bin/env bash
# Filtered reachable-history worker, explicit path authority and isolated
# policy-specific Git destinations. No transport, user files or real remote.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
case "$(stat -f -c %t "$WORKROOT")" in
  ef53|58465342|9123683e|2fc12fc1|f2f52010|1021994) base="$WORKROOT/git-mirror-source-${PACKED_TREES:-0}" ;;
  *) base=$(mktemp -d /dev/shm/slicevcs-source-fixture-XXXXXXXX); trap 'rm -rf -- "$base"' EXIT ;;
esac
mkdir -p "$base/config"
export JJ_USER=SliceVCS-Test JJ_EMAIL=test@example.invalid JJ_CONFIG_DIR="$base/config"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME=Original GIT_AUTHOR_EMAIL=original@example.invalid GIT_COMMITTER_NAME=Original GIT_COMMITTER_EMAIL=original@example.invalid
mode=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then mode+=(--packed-trees); fi
for pooled in 0 1; do
  root="$base/$pooled";mkdir -p "$root/native";flags=()
  if [[ "$pooled" == 1 ]];then "$BIN" pool-init "$root/pool";flags=(--pool "$root/pool");fi
  cd "$root/native"
  "$BIN" init-slice "${mode[@]}" "${flags[@]}"
  python3 - "$BIN" "$root" "$pooled" <<'PY'
import json,os,pathlib,shutil,signal,subprocess,sys,time
binary,root,pooled=sys.argv[1:];root=pathlib.Path(root);realgit=shutil.which("git");assert realgit
full=root/"full.git";source=root/"source.git";same=root/"same.git";different=root/"different.git"
def call(*args,check=True,env=None):
    return subprocess.run([binary,*args],check=check,capture_output=True,timeout=30,env=env)
def worker(**kw):return json.loads(call("mirror","worker","--once",**kw).stdout)
def native_commit(message):
    call("commit","-m",message)
    return call("log","-r","@-","--no-graph","-T","commit_id").stdout.decode()
def git(path,*args,check=True,input=None):
    return subprocess.run([realgit,"--git-dir",str(path),*args],check=check,capture_output=True,timeout=20,input=input)
def oid(payload):
    return subprocess.run([realgit,"hash-object","--stdin"],input=payload,check=True,capture_output=True).stdout.decode().strip()
def ref(path):return git(path,"rev-parse","main").stdout.decode().strip()
def mmap(path):return json.loads((path/"SLICEVCS_MIRROR_MAP_V1.json").read_text())
def inv(path):
    files=[str(p.relative_to(path)) for p in (path/"objects").glob("*/*") if p.is_file()]
    return ref(path),(path/"SLICEVCS_MIRROR_MAP_V1.json").read_bytes(),sorted(files)
def paths(path,commit):return set(git(path,"ls-tree","-r","--name-only",commit).stdout.decode().splitlines())
def assert_absent(path,blobs):
    all_objects=set(git(path,"cat-file","--batch-all-objects","--batch-check=%(objectname)").stdout.decode().splitlines())
    for blob in blobs:
        assert blob not in all_objects and git(path,"cat-file","-e",blob,check=False).returncode!=0,(blob,path)
def put(path,content):
    p=pathlib.Path(path);p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(content)
def config(dest,options):
    return json.loads(call("mirror","configure",str(dest),"--bookmark","main","--mode","source",*options).stdout)
# Independently observe actual private-stage Git hash-object input; never
# publish the audit shim outside this synthetic fixture. It forwards the
# exact bytes to real Git and audits the private alternate file, if any.
audit_shim=root/"audit-shim";audit_shim.mkdir()
audit_script=audit_shim/"git"
audit_script.write_text("""#!/usr/bin/env python3
import json,os,pathlib,subprocess,sys
args=sys.argv[1:];real=os.environ["REAL_GIT"]
if "hash-object" in args and "--git-dir" in args:
    stage=pathlib.Path(args[args.index("--git-dir")+1])
    if stage.name=="stage.git":
        raw=sys.stdin.buffer.read();kind=args[args.index("-t")+1]
        oid=subprocess.run([real,"hash-object","-t",kind,"--stdin"],input=raw,check=True,capture_output=True).stdout.decode().strip()
        alt=stage/"objects/info/alternates"
        with open(os.environ["AUDIT_FILE"],"a") as f:
            f.write(json.dumps({"oid":oid,"alternate":alt.read_text().strip() if alt.exists() else None})+"\\n")
        sys.exit(subprocess.run([real,*args],input=raw).returncode)
os.execv(real,[real,*args])
""");audit_script.chmod(0o700)
audit_path=root/"stage-audit.jsonl"
audit_env=os.environ.copy();audit_env.update(PATH=str(audit_shim)+os.pathsep+audit_env["PATH"],REAL_GIT=realgit,AUDIT_FILE=str(audit_path))
def audit_rows():return [json.loads(line) for line in audit_path.read_text().splitlines()]
rules=["--include","src","--include","tools","--include","build","--include","Makefile","--exclude","tools/shared/skip.txt","--exclude","tools/excluded","--max-file-bytes","128"]
assert call("mirror","configure",str(source),"--bookmark","main","--mode","source",check=False).returncode!=0
assert call("mirror","configure",str(source),"--bookmark","main","--mode","source","--include","src/*",check=False).returncode!=0
assert call("mirror","configure",str(source),"--bookmark","main","--include","src",check=False).returncode!=0
assert not source.exists()
private=b"private uniquely excluded history blob\0"
binary_blob=b"binary in allowed directory\0\xff"
env=b"test_secret_value=synthetic-only"
marker=b"-----BEGIN OPENSSH PRIVATE KEY-----\nsynthetic-fixture-marker"
large=b"large source fixture "+b"x"*600
other=b"excluded path uniquely text"
symlink_target=b"../private/data.bin"
skip=b"same subtree context-specific source\n"
put("src/main.c",b"int main(void){return 0;}\n")
put("Makefile",b"all:\n\ttrue\n")
put("build/build.sh",b"#!/bin/sh\ntrue\n");pathlib.Path("build/build.sh").chmod(0o755)
for prefix in ["src/shared","tools/shared"]:
    put(prefix+"/same.txt",b"shared content\n");put(prefix+"/skip.txt",skip)
put("private/data.bin",private);put("src/binary.bin",binary_blob)
put("src/.env",env);put("src/key-as-source.txt",marker);put("src/large.txt",large)
put("tools/excluded/secret.txt",other)
os.symlink(symlink_target.decode(),"src/link")
call("file","track","--include-ignored","src","tools","private","build","Makefile")
A=native_commit("SECRET_MESSAGE_SHOULD_NOT_LEAK")
call("bookmark","create","main","-r",A)
pathlib.Path("private/data.bin").unlink()
put("src/main.c",b"int main(void){return 1;}\n")
B=native_commit("delete disallowed binary")
call("bookmark","set","main","-r",B)
call("new",A)
put("tools/side.c",b"int side(void){return 2;}\n")
C=native_commit("side")
call("new",B,C)
M=native_commit("ordered merge")
call("bookmark","set","main","-r",M)
# Full default preserves actual disallowed binary history (user explicitly
# chose full local destination), never reuse this object DB as source mode.
call("mirror","configure",str(full),"--bookmark","main")
r=worker();assert r["state"]=="synced",r
GF=ref(full)
assert git(full,"cat-file","-e",oid(private)).returncode==0
assert call("mirror","configure",str(full),"--bookmark","main","--mode","source",*rules,check=False).returncode!=0
full_snapshot=inv(full)
cfg=config(source,rules);assert cfg["projection"]["mode"]=="source";pid=cfg["projection_id"]
r=worker(env=audit_env);assert r["state"]=="synced" and r["native_head"]==M,r
GS=ref(source);assert GS!=GF
mp=mmap(source);ids=mp["commits"];assert mp["projection"]["mode"]=="source" and mp["projection_id"]==pid
expected={"src/main.c","Makefile","build/build.sh","src/shared/same.txt","src/shared/skip.txt","tools/shared/same.txt"}
assert paths(source,ids[A])==expected
assert paths(source,ids[B])==expected
assert paths(source,ids[C])==expected|{"tools/side.c"}
assert paths(source,ids[M])==expected|{"tools/side.c"}
assert git(source,"show","-s","--format=%P",ids[M]).stdout.decode().strip()==ids[B]+" "+ids[C]
assert git(source,"show",ids[A]+":src/main.c").stdout==b"int main(void){return 0;}\n"
assert git(source,"show",ids[M]+":src/main.c").stdout==b"int main(void){return 1;}\n"
assert git(source,"ls-tree",ids[M],"build/build.sh").stdout.startswith(b"100755 ")
log=git(source,"log","--format=%B","--all").stdout
assert b"SECRET_MESSAGE_SHOULD_NOT_LEAK" not in log and b"SliceVCS source projection" in log
assert b"slicevcs-source-policy "+pid.encode() in git(source,"cat-file","commit",GS).stdout
# Same native subtree used at two included paths, but path exclusion makes
# projected tree OIDs differ; native ID alone is not a safe cache key.
group={}
for k,v in mp["trees"].items():
    n,context=k.split(":");group.setdefault(n,set()).add(v)
assert any(len(v)>1 for v in group.values()),group
disallowed=[oid(x) for x in [private,binary_blob,env,marker,large,other,symlink_target]]
for blob in disallowed:assert git(full,"cat-file","-e",blob).returncode==0,blob
assert_absent(source,disallowed)
rows=audit_rows();assert rows and all(row["alternate"] is None and row["oid"] not in disallowed for row in rows),rows
assert inv(full)==full_snapshot
git(source,"fsck","--full","--strict","--no-dangling")
clone=root/"clone";subprocess.run([realgit,"clone","-q",str(source),str(clone)],check=True)
assert (clone/"src/main.c").read_bytes()==b"int main(void){return 1;}\n" and not (clone/"src/binary.bin").exists()
# Rule ordering canonicalizes to identical projection fingerprint/generation.
rev_rules=["--include","Makefile","--include","build","--include","tools","--include","src","--exclude","tools/excluded","--exclude","tools/shared/skip.txt","--max-file-bytes","128"]
again=config(source,rev_rules);assert again["projection_id"]==pid and again["generation"]==cfg["generation"],again
assert worker()["state"]=="synced"
# Incremental selected change: no re-stream of denied or unchanged payloads.
put("src/main.c",b"int main(void){return 3;}\n")
N=native_commit("incremental")
call("bookmark","set","main","-r",N)
audit_path.unlink()
r=worker(env=audit_env);assert r["state"]=="synced" and r["counts"]["files_written"]==1 and r["counts"]["cache_hits"]>0,r
rows=audit_rows();assert rows and all(row["alternate"]==str(source/"objects") and row["oid"] not in disallowed for row in rows),rows
GN=ref(source);assert git(source,"rev-parse","main^").stdout.decode().strip()==GS
assert_absent(source,disallowed)
# Same filter in a separate new bare destination yields byte-identical commit
# mapping and Git OID even when re-materialized from native history.
cfg2=config(same,rev_rules);assert cfg2["projection_id"]==pid
r=worker();assert r["state"]=="synced" and ref(same)==GN
assert mmap(same)["commits"]==mmap(source)["commits"] and mmap(same)["trees"]==mmap(source)["trees"]
assert_absent(same,disallowed)
# Filter generation change cannot reuse prior target (would retain disallowed
# history objects). Pause old-policy private stage, change filter and new path.
new_rules=rules+["--exclude","src/shared"]
assert call("mirror","configure",str(same),"--bookmark","main","--mode","source",*new_rules,check=False).returncode!=0
before=inv(same)
put("src/main.c",b"int main(void){return 4;}\n")
P=native_commit("policy generation")
call("bookmark","set","main","-r",P)
shim=root/"shim";shim.mkdir()
script=shim/"git"
script.write_text("""#!/usr/bin/env python3
import os,pathlib,sys,time
args=sys.argv[1:]
if "hash-object" in args and any("stage.git" in a for a in args):
    ready=pathlib.Path(os.environ["READY"])
    if not ready.exists():
        ready.write_text("stage")
        end=time.monotonic()+45
        while not pathlib.Path(os.environ["RELEASE"]).exists():
            if time.monotonic()>end:sys.exit(98)
            time.sleep(.02)
os.execv(os.environ["REAL_GIT"],[os.environ["REAL_GIT"],*args])
""");script.chmod(0o700)
ready=root/"ready";release=root/"release";env=os.environ.copy();env.update(PATH=str(shim)+os.pathsep+env["PATH"],REAL_GIT=realgit,READY=str(ready),RELEASE=str(release))
proc=subprocess.Popen([binary,"mirror","worker","--once"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True)
try:
    until=time.monotonic()+30
    while not ready.exists():
        assert proc.poll() is None,(proc.returncode,proc.stderr.read().decode())
        assert time.monotonic()<until
        time.sleep(.02)
    newer=config(different,new_rules);assert newer["generation"]>cfg2["generation"] and newer["projection_id"]!=pid
    assert not different.exists() and inv(same)==before
    release.touch();out,err=proc.communicate(timeout=30);assert proc.returncode==0,err
    assert json.loads(out)["state"]=="superseded",out
finally:
    if proc.poll() is None:os.killpg(proc.pid,signal.SIGKILL);proc.wait(timeout=10)
assert not different.exists() and inv(same)==before
r=worker();assert r["state"]=="synced" and r["native_head"]==P
assert ref(different)!=GN
for commit in mmap(different)["commits"].values():
    assert not any(x.startswith("src/shared/") for x in paths(different,commit))
# skip payload only remains in src/shared in older retained history; in new
# policy both src/shared and tools/shared/skip are denied, so absent entirely.
assert_absent(different,disallowed+[oid(skip)])
assert inv(full)==full_snapshot and inv(same)==before
# Explicit message preservation is a distinct authorization and fingerprint.
messages=root/"messages.git"
kept=config(messages,new_rules+["--keep-messages"])
assert kept["projection_id"]!=newer["projection_id"]
r=worker();assert r["state"]=="synced"
assert b"SECRET_MESSAGE_SHOULD_NOT_LEAK" in git(messages,"log","--format=%B","--all").stdout
assert_absent(messages,disallowed+[oid(skip)])
messages_before=inv(messages)
# Simulate an older semantic fingerprint still persisted with same rule fields.
# It must not become eligible on upgrade, or reuse an old object database.
policy_path=pathlib.Path(".jj/repo/git-mirror-policy-v1.json")
stale=json.loads(policy_path.read_text());stale["projection_id"]="0"*128
policy_path.write_text(json.dumps(stale))
status=json.loads(call("mirror","status").stdout)
assert status["state"]=="needs_reconfigure" and status["recorded_projection_id"]=="0"*128,status
assert worker()["state"]=="needs_reconfigure"
assert inv(messages)==messages_before
assert call("mirror","configure",str(messages),"--bookmark","main","--mode","source",*new_rules,"--keep-messages",check=False).returncode!=0
fresh=root/"fresh-id.git"
rebound=config(fresh,new_rules+["--keep-messages"])
assert rebound["generation"]>kept["generation"] and rebound["projection_id"]==kept["projection_id"]
r=worker();assert r["state"]=="synced" and ref(fresh)==ref(messages)
assert_absent(fresh,disallowed+[oid(skip)])
assert inv(messages)==messages_before
# Source map itself is also projection-version bound, not just policy.
bad=mmap(fresh);bad["projection_id"]="f"*128
(fresh/"SLICEVCS_MIRROR_MAP_V1.json").write_text(json.dumps(bad))
assert call("mirror","configure",str(fresh),"--bookmark","main","--mode","source",*new_rules,"--keep-messages",check=False).returncode!=0
assert call("mirror","sync",check=False).returncode!=0
print("GIT_MIRROR_SOURCE_PASS pooled="+pooled)
PY
done
# Raw imported signed metadata is not claimed in a filtered projection;
# typed imported commit trees/parents are reprojected, including merge topology.
mkdir -p "$base/original"
cd "$base/original";git init -q --object-format=sha1 -b main
mkdir src;printf 'one\n' > src/a.c;printf 'original secret' > private.bin
ln -s ../private.bin src/link
git add .;git update-index --add --cacheinfo 160000,1111111111111111111111111111111111111111,src/external
ssh-keygen -q -t ed25519 -N '' -f "$base/fixture-signing-key"
git -c gpg.format=ssh -c user.signingkey="$base/fixture-signing-key" commit -S -qm 'ORIGINAL_SECRET_MESSAGE'
A=$(git rev-parse HEAD);PRIVATE=$(git rev-parse HEAD:private.bin)
git cat-file commit "$A" | grep '^gpgsig '
git switch -qc branch
printf 'branch\n' > src/branch.c;git add src/branch.c;git commit -qm branch
B=$(git rev-parse HEAD)
git switch -q main
printf 'main\n' > src/main.c;git add src/main.c;git commit -qm main
C=$(git rev-parse HEAD)
git merge --no-ff -qm merge branch
ORIGINAL=$(git rev-parse HEAD)
git switch -qc unrelated "$A"
printf 'unique unrelated' > excluded-side;git add excluded-side;git commit -qm unrelated
SIDE=$(git rev-parse HEAD:excluded-side)
git switch -q main
git clone -q --mirror . "$base/original.git"
cd "$base";"$BIN" import-git "$base/original.git" "$base/imported" "${mode[@]}"
cd "$base/imported";"$BIN" mirror configure "$base/imported-source" --bookmark main --mode source --include src
"$BIN" mirror worker --once | python3 -c 'import json,sys;r=json.load(sys.stdin);assert r["state"]=="synced",r'
GIT="$base/imported-source"
test "$(git --git-dir="$GIT" rev-parse main)" != "$ORIGINAL"
test "$(git --git-dir="$GIT" rev-list --count main)" = 4
test "$(git --git-dir="$GIT" ls-tree -r --name-only main | sort)" = "$(printf 'src/a.c\nsrc/branch.c\nsrc/main.c\n')"
test "$(git --git-dir="$GIT" show -s --format=%P main | wc -w)" = 2
for o in "$PRIVATE" "$SIDE" "$A" "$B" "$C" "$ORIGINAL";do
  if git --git-dir="$GIT" cat-file -e "$o";then echo 'disallowed raw imported object materialized';exit 1;fi
done
if git --git-dir="$GIT" log --format=%B --all | grep -q ORIGINAL_SECRET_MESSAGE;then exit 1;fi
for o in $(git --git-dir="$GIT" rev-list main); do
  if git --git-dir="$GIT" cat-file commit "$o" | grep -q '^gpgsig ';then echo 'projected commit falsely retains source signature';exit 1;fi
done
git --git-dir="$GIT" fsck --full --strict --no-dangling
echo GIT_MIRROR_SOURCE_IMPORTED_PASS
