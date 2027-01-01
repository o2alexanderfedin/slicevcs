#!/usr/bin/env python3
"""Tests for the license notice check used by release packaging."""
import json
import pathlib
import re
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "scripts" / "release"))
import notices

REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


class CollectTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name).resolve()
        self.slicefs = self.tmp / "slicefs"
        self.slicefs.mkdir()
        for name in ("LICENSE-MIT", "LICENSE-APACHE"):
            (self.slicefs / name).write_text("slicefs license\n")
        self.texts = self.tmp / "texts"
        self.texts.mkdir()
        self.sources({})
        self.out = self.tmp / "out"
        self.out.mkdir()

    def sources(self, value):
        (self.texts / "SOURCES.json").write_text(json.dumps(value))

    def crate(self, name="demo", version="1.0.0", files=None, base=None, **extra):
        base = base or self.tmp / "registry" / f"{name}-{version}"
        base.mkdir(parents=True)
        for file, text in (files or {}).items():
            (base / file).write_text(text)
        return dict(dict(name=name, version=version, id=name, license="MIT",
                         source=REGISTRY, manifest_path=str(base / "Cargo.toml")), **extra)

    def collect(self, *packages):
        return notices.collect(packages, self.out, self.texts, self.slicefs)

    def refuse(self, pattern, *packages):
        with self.assertRaisesRegex(notices.NoticeError, pattern):
            self.collect(*packages)

    def override(self, text="upstream text\n", version="1.0.0", sha256=None):
        (self.texts / "LICENSE").write_text(text)
        self.sources({f"demo {version}": dict(
            file="LICENSE", repository="https://example.invalid/demo", commit="0" * 40,
            path="LICENSE", sha256=sha256 or notices.digest(self.texts / "LICENSE"))})

    def test_copies_the_crate_license(self):
        [entry] = self.collect(self.crate(files={"LICENSE-MIT": "text\n", "NOTICE": "n\n"}))
        self.assertEqual(entry["notices"], ["LICENSE-MIT", "NOTICE"])
        self.assertEqual((self.out / "demo-1.0.0" / "LICENSE-MIT").read_text(), "text\n")

    def test_refuses_a_crate_without_notices(self):
        self.refuse("demo 1.0.0", self.crate())

    def test_refuses_an_empty_license(self):
        self.refuse("demo 1.0.0", self.crate(files={"LICENSE": " \n"}))

    def test_a_notice_alone_is_not_a_license(self):
        self.refuse("demo 1.0.0", self.crate(files={"NOTICE": "n\n", "COPYRIGHT": "c\n"}))

    def test_accepts_a_declared_license_file(self):
        [entry] = self.collect(self.crate(files={"TERMS": "text\n"}, license_file="TERMS"))
        self.assertEqual(entry["notices"], ["TERMS"])

    def test_accepts_a_declared_license_outside_the_crate(self):
        base = self.tmp / "work" / "crates" / "demo"
        package = self.crate(base=base, source=None, license_file="../../LICENSE")
        self.refuse("demo 1.0.0", package)
        (self.out / "demo-1.0.0").rmdir()
        (self.tmp / "work" / "LICENSE").write_text("text\n")
        [entry] = self.collect(package)
        self.assertEqual(entry["notices"], ["LICENSE"])

    def test_reports_every_gap_at_once(self):
        self.refuse("(?s)one 1.0.0.*two 1.0.0", self.crate("one"), self.crate("two"))

    def test_uses_the_recorded_upstream_text(self):
        self.override()
        [entry] = self.collect(self.crate())
        self.assertEqual(entry["notices"], ["LICENSE"])
        self.assertEqual(entry["notice_origin"]["commit"], "0" * 40)
        self.assertEqual((self.out / "demo-1.0.0" / "LICENSE").read_text(), "upstream text\n")

    def test_recorded_text_is_bound_to_the_version(self):
        self.override(version="1.0.1")
        self.refuse("demo 1.0.0", self.crate())

    def test_recorded_text_is_only_for_registry_crates(self):
        self.override()
        self.refuse("demo 1.0.0", self.crate(source=None))

    def test_refuses_a_changed_recorded_text(self):
        self.override(sha256="0" * 64)
        self.refuse("SHA-256", self.crate())

    def test_slicefs_crates_use_the_project_license(self):
        base = self.slicefs / "crates" / "storage"
        [entry] = self.collect(self.crate("storage", base=base, source=None))
        self.assertEqual((entry["notices"], entry["covered_by"]), ([], "slicefs"))

    def test_slicefs_group_is_explicit(self):
        base = self.slicefs / "crates" / "new-crate"
        self.refuse("new-crate", self.crate("new-crate", base=base, source=None))

    def test_slicefs_name_from_another_place_is_refused(self):
        self.refuse("storage", self.crate("storage"))
        self.refuse("storage", self.crate("storage", version="2.0.0", source=None))

    def test_slicefs_group_needs_the_project_license(self):
        (self.slicefs / "LICENSE-APACHE").write_text("")
        base = self.slicefs / "crates" / "storage"
        self.refuse("storage", self.crate("storage", base=base, source=None))


class RepositoryTest(unittest.TestCase):
    """Check the texts kept in this repository against Cargo.lock."""

    def test_recorded_texts_match_the_lock_file(self):
        texts = ROOT / "third-party-licenses"
        recorded = json.loads((texts / "SOURCES.json").read_text())
        locked = {f"{n} {v}" for n, v in re.findall(
            r'^name = "([^"]+)"\nversion = "([^"]+)"', (ROOT / "Cargo.lock").read_text(), re.M)}
        self.assertEqual(set(recorded) - locked, set(), "update third-party-licenses")
        for item in recorded.values():
            self.assertEqual(notices.digest(texts / item["file"]), item["sha256"])
            self.assertRegex(item["commit"], r"^[0-9a-f]{40}$")
        kept = {str(p.relative_to(texts)) for p in texts.glob("*/*")}
        self.assertEqual(kept, {item["file"] for item in recorded.values()})


if __name__ == "__main__":
    unittest.main()
