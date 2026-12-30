#!/usr/bin/env bash
# Trusted local conditional publication. Real competing CLI processes and
# independent on-disk head checks; no FUSE or network required.
set -euo pipefail
: "${BIN:?exact binary path}" "${WORKROOT:?isolated scratch}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT/ref-publication"
cd "$WORKROOT/ref-publication"
mkdir repo
cd repo
"$BIN" init-slice
for version in A B C;do
  printf '%s\n' "$version" > payload
  case "$version" in A) stamp=1700000000;; B) stamp=1700000002;; C) stamp=1700000004;; esac
  touch -m -d "@$stamp" payload
  "$BIN" commit -m "$version"
  id=$("$BIN" log -r '@-' --no-graph -T commit_id)
  [[ "$id" =~ ^[0-9a-f]{128}$ ]]
  case "$version" in A) A=$id;; B) B=$id;; C) C=$id;; esac
done
test "$A" != "$B";test "$B" != "$C"
export BIN A B C
# A dirty local workspace must not be opened for snapshotting by ref commands.
printf 'local dirt\n' > payload
python3 - <<'PY'
import concurrent.futures, json, os, pathlib, subprocess, threading
bin=os.environ["BIN"]
a,b,c=(os.environ[x] for x in "ABC")
head_dir=pathlib.Path(".jj/repo/op_heads/heads")
def actual_head():
    heads=sorted(x.name for x in head_dir.iterdir() if x.is_file() and all(ch in "0123456789abcdef" for ch in x.name))
    assert len(heads)==1,heads
    return heads[0]
def command(*args,ok=True):
    result=subprocess.run([bin,*args],capture_output=True,text=True)
    if ok: assert result.returncode==0,(args,result.returncode,result.stdout,result.stderr)
    else: assert result.returncode!=0 and not result.stdout.strip(),(args,result.stdout,result.stderr)
    return result
def state(name="release"):
    res=json.loads(command("ref-state",name).stdout)
    assert actual_head()==res["operation"],res
    return res
def arguments(name,generation,old,target,req):
    return ["publish-ref",name,"--expected-operation",generation,"--expected-head",old or "absent","--target",target,"--request-id",req]
s=state()
assert s["head"] is None
created=json.loads(command(*arguments("release",s["operation"],None,a,"create")).stdout)
assert created["status"]=="published" and created["head"]==a
assert state()=={"operation":created["operation"],"head":a}
assert pathlib.Path("payload").read_text()=="local dirt\n"
# Both independent invocations use the exact same expected generation and
# current bookmark. B and C both fast-forward A. Exactly one can publish.
barrier=threading.Barrier(2)
reqs=[arguments("release",created["operation"],a,b,"client-b"),arguments("release",created["operation"],a,c,"client-c")]
def compete(args):
    barrier.wait(timeout=10)
    return subprocess.run([bin,*args],capture_output=True,text=True)
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    results=list(pool.map(compete,reqs))
winners=[i for i,r in enumerate(results) if r.returncode==0]
assert len(winners)==1,[(r.returncode,r.stdout,r.stderr) for r in results]
win=winners[0]
assert not results[1-win].stdout.strip()
assert "stale publication" in results[1-win].stderr.lower(),results[1-win].stderr
receipt=json.loads(results[win].stdout)
assert receipt["status"]=="published" and receipt["head"]==(b if win==0 else c)
current=state()
assert current=={"operation":receipt["operation"],"head":receipt["head"]}
# Same request retry after a lost response must not write another operation.
replay=json.loads(command(*reqs[win]).stdout)
assert replay=={**receipt,"status":"already_published"},replay
assert state()==current
other=c if win==0 else b
command(*arguments("release",created["operation"],a,other,receipt["request_id"]),ok=False)
# Forced update, full-ID checks, wrong expected head and unknown targets.
for args in [
    arguments("release",current["operation"],current["head"],a,"rewind"),
    arguments("release",current["operation"][:12],current["head"],c,"short-op"),
    arguments("release",current["operation"],current["head"],c[:12],"short-commit"),
    arguments("release",current["operation"],a,c,"wrong-current"),
    arguments("release",current["operation"],current["head"],"1"*128,"missing"),
]:
    command(*args,ok=False)
    assert state()==current
# Publication of a different bookmark changes the operation generation.
# Even where release still points at the same commit, an old token cannot be
# accepted; this prevents ABA/deletion-and-recreation ambiguity.
new=json.loads(command(*arguments("independent",current["operation"],None,c,"other")).stdout)
after=state()
assert after["head"]==current["head"] and after["operation"]!=current["operation"]
assert state("independent")=={"operation":after["operation"],"head":c}
command(*arguments("release",current["operation"],current["head"],c,"stale-after-unrelated"),ok=False)
assert state()==after
# Emulate interrupted simple op-head publication: the newly added head
# survived, but old head removal did not. Check both APIs refuse to choose or
# automatically merge, and do not change anything. This is a deterministic
# crash-window *state fixture*, not an actual kill/power-loss test.
old_file=head_dir/current["operation"]
assert not old_file.exists()
old_file.write_bytes(b"")
try:
    before=sorted(x.name for x in head_dir.iterdir())
    command("ref-state","release",ok=False)
    command(*arguments("release",after["operation"],after["head"],c,"ambiguous"),ok=False)
    assert sorted(x.name for x in head_dir.iterdir())==before
finally:
    old_file.unlink() # fixture-only restoration of the deliberately added old head
assert state()==after
assert pathlib.Path("payload").read_text()=="local dirt\n"
# The unselected commit still exists and historical payload bytes match.
for name,cid in [("A",a),("B",b),("C",c)]:
    # Explicitly avoid snapshotting the working copy during this final read.
    assert command("--ignore-working-copy","file","show","-r",cid,"payload").stdout==name+"\n"
assert state()==after
print("REF_PUBLICATION_PASS: two clients; one winner; stale token, receipt retry, immutable history, fail-closed interrupted state")
PY
