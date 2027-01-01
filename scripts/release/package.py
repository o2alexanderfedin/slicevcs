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
import tarfile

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
    base = pathlib.Path(pkg["manifest_path"]).resolve().parent
    safe = re.sub(r"[^A-Za-z0-9_.-]", "_", pkg["name"]+"-"+pkg["version"])
    package_dir = licenses / safe
    package_dir.mkdir(exist_ok=False)
    candidates = {f for f in base.iterdir() if f.name.upper().startswith(("LICENSE", "COPYING", "NOTICE", "COPYRIGHT"))}
    if pkg.get("license_file"):
        candidates.add(base / pkg["license_file"])
    # Workspace-inherited licenses can be relative to the enclosing public
    # upstream checkout; preserve the explicitly declared license file only.
    copied = []
    for f in sorted(candidates):
        if not f.is_file() or f.is_symlink() or f.stat().st_size > 2 * 1024 * 1024:
            continue
        if f.resolve().parent != base and f != base / (pkg.get("license_file") or "."):
            continue
        target = package_dir / f.name
        if target.exists():
            if digest(target) != digest(f):
                raise SystemExit(f"duplicate notice filename: {safe}/{f.name}")
            continue
        shutil.copyfile(f, target)
        copied.append(f.name)
    packages.append(dict(name=pkg["name"], version=pkg["version"],
                         license=pkg.get("license"), source=pkg.get("source"),
                         notices=copied))
(licenses / "DEPENDENCIES.json").write_text(json.dumps(packages, indent=2, sort_keys=True)+"\n")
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
