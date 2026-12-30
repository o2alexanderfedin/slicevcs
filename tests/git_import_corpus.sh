#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?exact binary path}" "${WORKROOT:?fresh scratch}" "${BASELINE:?frozen Git baseline directory}"
export JJ_USER=SliceVCS-Benchmark JJ_EMAIL=slicevcs-benchmark@example.invalid JJ_CONFIG_DIR="$WORKROOT/config"
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]];then extra+=(--packed-trees);fi
mkdir -p "$WORKROOT/logs" "$JJ_CONFIG_DIR"
cd "$WORKROOT"
# The baseline is a complete Git mirror archive, not a checkout or import result.
python3 - "$BASELINE" <<'PY'
from pathlib import Path
import hashlib,json,sys,tarfile
p=Path(sys.argv[1]); archive=p/"slicefs-full-repo.tar"
expected="6bc82fec727d0d8d62ea7aa908df8a62f19d570987d3ee3c0976d91a7df500ab"
with archive.open("rb") as f: assert hashlib.file_digest(f,"sha256").hexdigest()==expected
s=json.loads((p/"summary.json").read_text())
assert s["default_commit"]=="d16bac137258a06c3061d5f57f6c6a02377b2dc8"
assert s["reachable_commits"]==5508 and s["captured_refs"]==677 and s["reachable_objects"]==45598
with tarfile.open(archive) as t:
    assert all(m.name=="slicefs.git" or m.name.startswith("slicefs.git/") for m in t.getmembers())
    t.extractall(path=".",filter="data")
assert Path("slicefs.git").is_dir()
PY
GIT=("$WORKROOT/slicefs.git")
git --git-dir="${GIT[0]}" rev-parse HEAD | grep -x d16bac137258a06c3061d5f57f6c6a02377b2dc8
git --git-dir="${GIT[0]}" for-each-ref --format='%(objectname)%09%(refname)' | sort > "$WORKROOT/refs.tsv"
cmp "$WORKROOT/refs.tsv" "$BASELINE/refs-captured.tsv"
git --git-dir="${GIT[0]}" fsck --full --no-dangling
du -sB1 slicefs.git; du -sb slicefs.git
python3 - "$WORKROOT/slicefs.git" <<'PACKSTATS' | tee logs/git-pack-summary.json
import collections,json,subprocess,sys
from pathlib import Path
root=Path(sys.argv[1]); counts=collections.Counter(); packed=collections.Counter(); logical=collections.Counter(); depths=collections.Counter()
for idx in sorted((root/"objects/pack").glob("*.idx")):
    output=subprocess.check_output(["git","verify-pack","-v",str(idx)],text=True)
    for line in output.splitlines():
        fields=line.split()
        if len(fields)<5 or len(fields[0])!=40 or fields[1] not in ("blob","tree","commit","tag"):continue
        oid,typ,size,disk,offset,*delta=fields
        counts[typ]+=1;packed[typ]+=int(disk);logical[typ]+=int(size)
        depths[f"{typ}:{int(delta[0]) if delta else 0}"]+=1
assert sum(counts.values())>0
print(json.dumps(dict(objects_by_type=dict(counts),packed_record_bytes_by_type=dict(packed),verify_pack_reported_object_bytes_by_type=dict(logical),delta_depth_histogram=dict(depths)),sort_keys=True))
PACKSTATS
/usr/bin/time -f 'CORPUS_IMPORT_WALL=%e CORPUS_IMPORT_PEAK_RSS_KB=%M' -o logs/import-time.txt \
  "$BIN" import-git "${extra[@]}" slicefs.git native 2>&1 | tee logs/import.log
grep -q '^IMPORT_COMPLETE:' logs/import.log
test ! -e native/.git
if [[ "${PACKED_TREES:-0}" == 1 ]];then
  grep -qx "version=4" native/.jj/repo/store/slicevcs-format
  test -s native/.jj/repo/store/packed-tree-index
  test -s native/.jj/repo/store/packed-tree-data
  test "$(find native/.jj/repo/store/trees -type f | wc -l)" -eq 1
fi
test ! -e native/.jj/repo/store/git-import-v1/INCOMPLETE
(cd native; /usr/bin/time -f 'CORPUS_REOPEN_VERIFY_WALL=%e CORPUS_VERIFY_PEAK_RSS_KB=%M' -o "$WORKROOT/logs/verify-time.txt" \
  "$BIN" verify-git-import ../slicefs.git) 2>&1 | tee logs/verify.log
grep -q '^VERIFY_PASS:.*commits=5508 refs=677 ' logs/verify.log
python3 - "$BASELINE" <<'PY' | tee logs/corpus-summary.json
from pathlib import Path
import json,subprocess,sys,collections
base=json.loads((Path(sys.argv[1])/"summary.json").read_text())
native=Path("native")
meta=native/".jj/repo/store/git-import-v1/manifest.json"
m=json.loads(meta.read_text())
assert len(m["objects"])==45598 and len(m["refs"])==677 and len(m["parent_first"])==5508
count=collections.Counter(x["kind"] for x in m["objects"].values())
assert count=={"blob":16067,"tree":24008,"commit":5508,"tag":15}
def du(p,mode):
    return int(subprocess.check_output(["du",mode,p],text=True).split()[0])
store=native/".jj/repo/store"
components={}
for p in sorted(store.iterdir()):
    components[p.name]={"allocated":du(p,"-sB1"),"apparent":du(p,"-sb")}
chunk_components={}
for p in sorted((store/"slice-chunks").iterdir()):
    chunk_components[p.name]={"allocated":du(p,"-sB1"),"apparent":du(p,"-sb")}
summary={"git_pack_summary":json.loads(Path("logs/git-pack-summary.json").read_text()),"chunk_store_components":chunk_components,"storage_mode":"tree-arena-binary-v1" if (store/"packed-tree-index").is_file() else "legacy-simple", "git_baseline":base,"git_reextracted_allocated_bytes":du("slicefs.git","-sB1"),
    "git_reextracted_apparent_bytes":du("slicefs.git","-sb"),
    "native_total_allocated_bytes":du(native,"-sB1"),"native_total_apparent_bytes":du(native,"-sb"),
    "native_store_allocated_bytes":du(store,"-sB1"),"native_store_apparent_bytes":du(store,"-sb"),
    "store_components":components,"objects":dict(count),"refs":len(m["refs"]),
    "import_time":Path("logs/import-time.txt").read_text().strip(),
    "verify_time":Path("logs/verify-time.txt").read_text().strip()}
print(json.dumps(summary,sort_keys=True))
PY
# Explicitly verify representative versions via real POSIX mount, not a CLI export.
(cd native; "$BIN" project-add ../projection)
cd projection
head=$(git --git-dir="${GIT[0]}" rev-parse HEAD)
old=$(git --git-dir="${GIT[0]}" rev-parse 'refs/tags/v2.8.0^{commit}')
root=$(git --git-dir="${GIT[0]}" rev-list --max-parents=0 HEAD | head -1)
export ROOT_OID="$root" HEAD_OID="$head" OLD_OID="$old"
native_id(){
    python3 - "$1" <<'PY'
import json,sys
m=json.load(open("../native/.jj/repo/store/git-import-v1/manifest.json"))
print(m["objects"][sys.argv[1]]["native"])
PY
}
"$BIN" new "$(native_id "$root")"
mkdir "$WORKROOT/mount"
"$BIN" project-mount "$WORKROOT/mount" > "$WORKROOT/logs/corpus-mount.log" 2>&1 &
pid=$!
cleanup(){ if mountpoint -q "$WORKROOT/mount";then fusermount3 -u "$WORKROOT/mount";fi; kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true;}
trap cleanup EXIT
for _ in $(seq 1 150);do
  mountpoint -q "$WORKROOT/mount" && break
  kill -0 "$pid" 2>/dev/null || { cat "$WORKROOT/logs/corpus-mount.log"; exit 1; }
  sleep .2
done
mountpoint -q "$WORKROOT/mount"
findmnt --mountpoint "$WORKROOT/mount" -n -o FSTYPE | grep -E '^fuse(\.|$)'
for oid in "$root" "$old" "$head" "$root";do
  "$BIN" new "$(native_id "$oid")"
  python3 - "$oid" "$WORKROOT/slicefs.git" "$WORKROOT/mount" <<'PY' | tee -a "$WORKROOT/logs/corpus-fuse.jsonl"
import hashlib,json,os,stat,subprocess,sys,time
from pathlib import Path
oid,mirror,mount=sys.argv[1:]
start=time.monotonic(); root=Path(mount)
raw=subprocess.check_output(["git",f"--git-dir={mirror}","ls-tree","-r","-z",oid])
expected={}; dirs=set(); gitlinks={}
for ent in raw.split(b"\0"):
 if not ent:continue
 header,name=ent.split(b"\t",1)
 mode,typ,hashid=header.decode().split()
 path=name.decode("utf-8")
 if mode=="160000" and typ=="commit":
  gitlinks[path]=hashid; dirs.add(path)
 else:
  assert typ=="blob",f"unsupported projected type {path}: {typ}"
  expected[path]=(mode,hashid)
 for p in Path(path).parents:
  if str(p)!=".":dirs.add(p.as_posix())
actual=set(); actual_dirs=set(); total=0
for directory,subdirs,files in os.walk(root,followlinks=False):
 p=Path(directory)
 for name in list(subdirs):
  q=p/name
  if q.is_symlink():actual.add(q.relative_to(root).as_posix());subdirs.remove(name)
  else:actual_dirs.add(q.relative_to(root).as_posix())
 for name in files:actual.add((p/name).relative_to(root).as_posix())
assert actual==set(expected),(len(actual),len(expected),list(actual^set(expected))[:5])
assert actual_dirs==dirs
for path in gitlinks:
 q=root/path
 assert q.is_dir() and not q.is_symlink() and not any(q.iterdir()),path
for path,(mode,hashid) in expected.items():
 q=root/path;st=q.lstat()
 if mode=="120000":
  assert stat.S_ISLNK(st.st_mode); data=os.fsencode(os.readlink(q)); size=len(data)
  h=hashlib.sha1(f"blob {size}\0".encode());h.update(data)
 else:
  assert mode in ("100644","100755") and stat.S_ISREG(st.st_mode)
  assert bool(st.st_mode & 0o111)==(mode=="100755")
  size=st.st_size;h=hashlib.sha1(f"blob {size}\0".encode())
  with q.open("rb") as f:
   for data in iter(lambda:f.read(1024*1024),b""):h.update(data)
 assert h.hexdigest()==hashid,path
 total+=size
print(json.dumps(dict(commit=oid,files=len(expected),directories=len(dirs),gitlinks=len(gitlinks),logical_bytes=total,seconds=time.monotonic()-start,verification="PASS")))
PY
done
echo 'CORPUS_FUSE_PASS: historical root, prior release and head exact file bytes/modes/symlinks and empty uninitialized Gitlink directories through actual FUSE'
echo 'CORPUS_PASS: all frozen Git history imported and independently verified'
