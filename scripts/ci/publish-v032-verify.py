#!/usr/bin/env python3
"""Pure verification of the qualified package and release asset receipt."""
import hashlib
import io
import json
import pathlib
import tarfile
import zipfile
import sys

EXPECTED_ZIP = "2b6e2c68e379fd671da291079ad19a8c80d2d33b3a2bc602e4aabed5739e25ef"
EXPECTED_ARCHIVE = "79de2bcb4332a75f70db950c2686c7c1a789aff247b470176fe8a3dc693d7ed6"
EXPECTED_BINARY = "68c21aeaaf5bc40f96b9d6fe13c13e6aacd685f9679901266770a69866e07dba"
EXPECTED_TREE = "0523bf91fd7089531bfe7d7e7913f7b2846bb0d3"
EXPECTED_BUILD = "3ac2f98c653cd202fd92843f409c55da953ba14a"
EXPECTED_GATE = "4a2188fc2ce56e26e74e2128069e752f7e3ce6af8a92e31d1b6a019fe61554f5"
NAME = "slicevcs-v0.3.2-linux-x86_64-gnu"
ASSET_NAMES = [NAME + ".tar.gz", "SHA256SUMS", "BUILD-INFO.json"]

def digest(data):
    return hashlib.sha256(data).hexdigest()

def require(condition, message):
    if not condition:
        raise ValueError(message)

def verify_package(raw):
    require(digest(raw) == EXPECTED_ZIP, "artifact ZIP digest mismatch")
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        files = {}
        for name in ASSET_NAMES + ["release-gate.log"]:
            matches = [p for p in z.namelist() if pathlib.PurePosixPath(p).name == name and not p.endswith("/")]
            require(len(matches) == 1, "missing or duplicate artifact entry " + name)
            files[name] = z.read(matches[0])
    require(digest(files[ASSET_NAMES[0]]) == EXPECTED_ARCHIVE, "archive digest mismatch")
    require(files["SHA256SUMS"].decode().strip() == EXPECTED_ARCHIVE + "  " + ASSET_NAMES[0], "checksum mismatch")
    info = json.loads(files["BUILD-INFO.json"])
    for key, expected in {
        "version":"0.3.2","commit":EXPECTED_BUILD,"source_tree":EXPECTED_TREE,
        "binary_sha256":EXPECTED_BINARY,"runtime_qualification_sha256":EXPECTED_GATE,
        "cargo_lock_sha256":"95419078fc0e1583fcde2011289e8b61ff530f46dc655e3d9f1bcc199e4a992b",
        "jujutsu_revision":"68d933c3a5c0ebaa6472ac73f23831ad6964f27b",
        "slicefs_revision":"b09850e4621a3a94cf9fba5961dbd458a0e74359",
        "platform":"linux-x86_64-gnu"
    }.items():
        require(info.get(key) == expected, "build metadata mismatch: " + key)
    require(digest(files["release-gate.log"]) == EXPECTED_GATE, "runtime receipt digest mismatch")
    lines=files["release-gate.log"].decode().splitlines()
    for marker,n in [
      ("RELEASE_PACKAGE_RUNTIME_PASS",1),("RELEASE_MIRROR_CLI_PASS",1),
      ("NATIVE_IGNORE_HOSTED_MOUNTED_BOTH_MODES_PASS",1),
      ("NATIVE_IGNORE_HOSTED_OPTIMIZED_MIRROR_PASS",2),
      ("NATIVE_IGNORE_WRITABLE_FUSE_PASS packed=0",1),
      ("NATIVE_IGNORE_WRITABLE_FUSE_PASS packed=1",1)
    ]:
        require(lines.count(marker)==n,"qualification marker mismatch: "+marker)
    require(not any(x.startswith("NATIVE_IGNORE_WRITABLE_FUSE_NOT_RUN") for x in lines),"mounted test not run")
    with tarfile.open(fileobj=io.BytesIO(files[ASSET_NAMES[0]]), mode="r:gz") as t:
        def read(p):
            m=t.getmember(NAME+"/"+p)
            require(m.isfile(),"expected regular file "+p)
            return t.extractfile(m).read()
        require(digest(read("slicevcs"))==EXPECTED_BINARY,"archive executable mismatch")
        require(t.getmember(NAME+"/slicevcs").mode & 0o111 != 0,"not executable")
        require(read("BUILD-INFO.json")==files["BUILD-INFO.json"],"inner metadata mismatch")
        require(bool(read("RELEASE-NOTES.md").strip()),"empty release notes")
        require(bool(read("scripts/mirror-supervise.py").strip()),"missing supervisor")
        packages=json.loads(read("third-party/DEPENDENCIES.json"))
        require(len(packages)==359,"license inventory count mismatch")
        for p in packages:
            if p.get("covered_by"):
                prefix=NAME+"/third-party/"+p["covered_by"]+"/"
                paths=[m for m in t.getmembers() if m.isfile() and m.name.startswith(prefix)]
                require(paths and all(t.extractfile(m).read().strip() for m in paths),"missing covered notice")
            else:
                paths=[f"third-party/{p['name']}-{p['version']}".replace("+","_")+"/"+n for n in p["notices"]]
                require(paths and all(read(q).strip() for q in paths),"missing notice")
    return {n:files[n] for n in ASSET_NAMES}

def verify_assets(metadata, root):
    require(metadata["tag_name"]=="v0.3.2" and metadata["draft"] and metadata["prerelease"],"wrong release state")
    require(metadata["target_commitish"]=="b90feb1618f3e3a78e7aa60d99f260faaddfdfff","wrong release target")
    assets=metadata["assets"]
    require(sorted(a["name"] for a in assets)==sorted(ASSET_NAMES),"wrong draft asset roster")
    for a in assets:
        data=(root/a["name"]).read_bytes()
        require(a["state"]=="uploaded" and a["size"]==len(data),"asset incomplete")
        require(a.get("digest")=="sha256:"+digest(data),"draft asset hash mismatch "+a["name"])

if __name__ == "__main__":
    mode=sys.argv[1]
    if mode=="package":
        out=pathlib.Path(sys.argv[3]);out.mkdir(exist_ok=False)
        for name,data in verify_package(pathlib.Path(sys.argv[2]).read_bytes()).items():
            (out/name).write_bytes(data)
            print(name,digest(data))
        print("QUALIFIED_PACKAGE_VERIFIED")
    elif mode=="assets":
        verify_assets(json.loads(pathlib.Path(sys.argv[2]).read_text()),pathlib.Path(sys.argv[3]))
        print("QUALIFIED_DRAFT_ASSETS_VERIFIED")
    else:
        raise ValueError("unknown mode")
