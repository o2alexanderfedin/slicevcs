#!/usr/bin/env python3
"""Package a qualified Linux build; record exact dependencies and license notices."""
import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile

sys.dont_write_bytecode = True  # keep the release checkout clean
import notices

p = argparse.ArgumentParser()
p.add_argument("--version", required=True)
p.add_argument("--commit", required=True)
p.add_argument("--binary", required=True, type=pathlib.Path)
p.add_argument("--output", required=True, type=pathlib.Path)
p.add_argument("--metadata", required=True, type=pathlib.Path)
p.add_argument("--test-log", required=True, type=pathlib.Path)
p.add_argument("--release-gate-log", required=True, type=pathlib.Path)
a = p.parse_args()
if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", a.version):
    raise SystemExit("invalid version")
if not re.fullmatch(r"[0-9a-f]{40}", a.commit):
    raise SystemExit("invalid source commit")
if subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() != a.commit:
    raise SystemExit("source commit mismatch")
if not a.binary.is_file() or not os.access(a.binary, os.X_OK):
    raise SystemExit("missing executable")
if "FUSE_PASS:" not in a.test_log.read_text():
    raise SystemExit("real FUSE projection qualification missing")
gate_text = a.release_gate_log.read_text()
if "RELEASE_PACKAGE_RUNTIME_PASS" not in gate_text:
    raise SystemExit("mounted release runtime qualification missing")
if tuple(map(int, a.version.split("-")[0].split("."))) >= (0, 3, 0):
    if "RELEASE_MIRROR_CLI_PASS" not in gate_text.splitlines():
        raise SystemExit("release-binary mirror CLI qualification missing")
if tuple(map(int, a.version.split("-")[0].split("."))) >= (0, 3, 2):
    lines = gate_text.splitlines()
    if lines.count("NATIVE_IGNORE_HOSTED_MOUNTED_BOTH_MODES_PASS") != 1:
        raise SystemExit("native mounted both-layout qualification missing")
    for packed in (0, 1):
        if lines.count(f"NATIVE_IGNORE_WRITABLE_FUSE_PASS packed={packed}") != 1:
            raise SystemExit(f"native writable FUSE qualification missing for layout {packed}")
    if lines.count("NATIVE_IGNORE_HOSTED_OPTIMIZED_MIRROR_PASS") != 2:
        raise SystemExit("optimized mirror qualification missing for one or both layouts")
    if any(line.startswith("NATIVE_IGNORE_WRITABLE_FUSE_NOT_RUN ") for line in lines):
        raise SystemExit("native writable fixture was not run")
if not pathlib.Path("Cargo.lock").is_file():
    raise SystemExit("locked dependencies required")
def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

output = a.output.resolve()
output.mkdir(parents=True, exist_ok=False)
name = f"slicevcs-v{a.version}-linux-x86_64-gnu"
root = output / name
root.mkdir()
shutil.copy2(a.binary, root / "slicevcs")
for path in ("README.md", "LICENSE-MIT", "LICENSE-APACHE"):
    shutil.copyfile(path, root / path)
# The foreground worker supervisor is a runtime entry point, not a build dependency.
(root / "scripts").mkdir()
shutil.copy2("scripts/mirror-supervise.py", root / "scripts/mirror-supervise.py")
release_notes = pathlib.Path("docs/releases") / ("v" + a.version + ".md")
if not release_notes.is_file():
    raise SystemExit("versioned release notes missing")
shutil.copyfile(release_notes, root / "RELEASE-NOTES.md")
licenses = root / "third-party"
licenses.mkdir()
meta = json.loads(a.metadata.read_text())
packages = []
for pkg in sorted(meta["packages"], key=lambda v: (v["name"], v["version"], v["id"])):
    if pkg["name"] == "slicevcs" and pathlib.Path(pkg["manifest_path"]).resolve() == pathlib.Path("crates/slicevcs-cli/Cargo.toml").resolve():
        if pkg["version"] != a.version or pkg["license"] != "MIT OR Apache-2.0":
            raise SystemExit("package version/license mismatch")
        continue
    packages.append(pkg)
try:
    inventory = notices.collect(packages, licenses, "third-party-licenses", "../slicefs")
except notices.NoticeError as error:
    raise SystemExit(str(error))
(licenses / "DEPENDENCIES.json").write_text(json.dumps(inventory, indent=2, sort_keys=True)+"\n")
# Explicit upstream project licenses, because workspace-inherited declarations
# may refer to the root rather than individual packages.
for label, files in (("jujutsu", ["../jj/LICENSE"]),
                     ("slicefs", ["../slicefs/LICENSE-MIT", "../slicefs/LICENSE-APACHE"])):
    dest = licenses / label
    dest.mkdir()
    for f in files:
        src = pathlib.Path(f)
        shutil.copyfile(src, dest / src.name)
info = dict(version=a.version, commit=a.commit,
            source_tree=subprocess.check_output(["git", "rev-parse", "HEAD^{tree}"], text=True).strip(),
            runtime_qualification_sha256=digest(a.release_gate_log),
            cargo_lock_sha256=digest(pathlib.Path("Cargo.lock")),
            binary_sha256=digest(root / "slicevcs"),
            jujutsu_revision=subprocess.check_output(["git","-C","../jj","rev-parse","HEAD"],text=True).strip(),
            slicefs_revision=subprocess.check_output(["git","-C","../slicefs","rev-parse","HEAD"],text=True).strip(),
            rustc=subprocess.check_output(["rustc","--version"],text=True).strip(),
            cargo=subprocess.check_output(["cargo","--version"],text=True).strip(),
            platform="linux-x86_64-gnu", test="RELEASE_PACKAGE_RUNTIME_PASS")
(root / "BUILD-INFO.json").write_text(json.dumps(info, indent=2, sort_keys=True)+"\n")
archive = output / (name + ".tar.gz")
with tarfile.open(archive, "w:gz") as tar:
    tar.add(root, arcname=name)
with tarfile.open(archive, "r:gz") as tar:
    included = tar.extractfile(name+"/slicevcs")
    assert included is not None and hashlib.file_digest(included, "sha256").hexdigest() == info["binary_sha256"]
    assert tar.getmember(name+"/slicevcs").mode & 0o111
(output / "SHA256SUMS").write_text(f"{digest(archive)}  {archive.name}\n")
(output / "BUILD-INFO.json").write_text(json.dumps(info, indent=2, sort_keys=True)+"\n")
print("PACKAGE_PASS", archive.name, digest(archive))
