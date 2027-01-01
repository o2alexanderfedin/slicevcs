"""Collect third-party license notices and refuse a package with a gap."""
import hashlib
import json
import pathlib
import re
import shutil

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
MAX_SIZE = 2 * 1024 * 1024
# These crates have no license file of their own. Their project licenses ship
# once in third-party/slicefs. Add a name only after checking its license.
SLICEFS_CRATES = frozenset((
    "chunk-store", "metadata", "object-core", "pools", "prolly", "slicefs",
    "slicefs-traits", "storage", "storage-engine"))
SLICEFS_LICENSES = ("LICENSE-MIT", "LICENSE-APACHE")


class NoticeError(Exception):
    pass


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def has_text(path):
    return path.is_file() and bool(path.read_bytes().strip())


def copy_own(pkg, base, package_dir):
    """Copy the notices in the crate itself; also say if one is a license."""
    declared = pkg.get("license_file")
    candidates = {f for f in base.iterdir()
                  if f.name.upper().startswith(("LICENSE", "COPYING", "NOTICE", "COPYRIGHT"))}
    if declared:
        candidates.add(base / declared)
    copied, licensed = [], False
    for f in sorted(candidates):
        if not f.is_file() or f.is_symlink() or f.stat().st_size > MAX_SIZE:
            continue
        # A workspace license can be outside the crate. Accept only the
        # explicitly declared file there.
        if f.resolve().parent != base and f != base / (declared or "."):
            continue
        target = package_dir / f.name
        if target.exists():
            if digest(target) != digest(f):
                raise NoticeError(f"duplicate notice filename: {package_dir.name}/{f.name}")
            continue
        shutil.copyfile(f, target)
        copied.append(f.name)
        is_license = f.name.upper().startswith(("LICENSE", "COPYING")) or (
            declared and f == base / declared)
        licensed = licensed or (is_license and has_text(target))
    return copied, licensed


def collect(packages, dest, texts, slicefs):
    """Copy notices for all packages to dest and return the inventory."""
    texts, slicefs = pathlib.Path(texts), pathlib.Path(slicefs).resolve()
    recorded = json.loads((texts / "SOURCES.json").read_text())
    slicefs_licensed = all(has_text(slicefs / name) for name in SLICEFS_LICENSES)
    inventory, missing = [], []
    for pkg in packages:
        key = f"{pkg['name']} {pkg['version']}"
        base = pathlib.Path(pkg["manifest_path"]).resolve().parent
        package_dir = dest / re.sub(r"[^A-Za-z0-9_.-]", "_", key.replace(" ", "-"))
        package_dir.mkdir()
        copied, licensed = copy_own(pkg, base, package_dir)
        entry = dict(name=pkg["name"], version=pkg["version"], license=pkg.get("license"),
                     source=pkg.get("source"), notices=copied)
        inventory.append(entry)
        if licensed:
            continue
        if pkg.get("source") == CRATES_IO and key in recorded:
            origin = recorded[key]
            text = texts / origin["file"]
            if not has_text(text) or digest(text) != origin["sha256"]:
                raise NoticeError(f"recorded license text does not match its SHA-256: {key}")
            shutil.copyfile(text, package_dir / text.name)
            entry["notices"] = sorted(set(copied) | {text.name})
            entry["notice_origin"] = {k: origin[k] for k in ("repository", "commit", "path")}
        elif (pkg.get("source") is None and pkg["name"] in SLICEFS_CRATES
              and slicefs in base.parents and slicefs_licensed):
            entry["covered_by"] = "slicefs"
        else:
            missing.append(key)
    if missing:
        raise NoticeError("no license text for: " + ", ".join(missing)
                          + " (see third-party-licenses/README.md)")
    return inventory
