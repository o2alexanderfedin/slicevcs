---
last_mapped_commit: b8811db42b13066a831991f71a5695b61939aec9
last_mapped_at: 2027-01-01
---
# Testing Patterns

**Analysis Date:** 2027-01-01

## Test Framework

**Runner:**
- Rust built-in test harness (`#[test]`), run through Cargo. Toolchain pinned to `1.100.0` in `rust-toolchain.toml`.
- Edition 2024 (`crates/slicevcs-cli/Cargo.toml`).
- Shell-based integration fixtures under `tests/*.sh`, run with `bash`.
- No Rust test framework beyond the standard harness is declared (no `proptest`, `rstest`, `insta` in `crates/slicevcs-cli/Cargo.toml`; verified).
- Config: none for tests. No `.cargo/config.toml` was found in the tracked file list.
- Temporary directories: `tempfile = "3"` is a regular dependency in `crates/slicevcs-cli/Cargo.toml`, used both by product code (`crates/slicevcs-cli/src/store_format.rs`) and tests.

**Assertion Library:**
- Standard `assert!`, `assert_eq!`, `assert_ne!`, and `.is_err()` / `.unwrap()`. No third-party assertion crate.

**Run Commands:**
```bash
# Preferred (documented in scripts/bootstrap.sh and docs/build.md)
./scripts/bootstrap.sh --test        # prepares pinned siblings, runs cargo test --locked
cargo test --locked -p slicevcs      # direct equivalent once siblings exist
cargo build --locked -p slicevcs     # build only (no tests)

# Shell fixtures (require BIN and WORKROOT; see "Shell fixtures" below)
BIN="$PWD/target/debug/slicevcs" WORKROOT="$RUNNER_TEMP/x" bash tests/smoke.sh
bash tests/bootstrap.sh              # blocks network, uses local Git only
```
- Watch mode: Not configured.
- Coverage: no coverage tool is configured in the repository (no `tarpaulin`, `llvm-cov` step in the CI files read).

**Important constraint (AGENTS.md, docs/build.md):** Heavy builds and test runs are reserved for an approved isolated runner. Do not run `cargo test` on a shared developer machine under load. The `native-git-mirror.yml` workflow runs the shell fixtures on `ubuntu-24.04` with `CARGO_BUILD_JOBS: '2'` and `CARGO_PROFILE_TEST_DEBUG: '0'`.

## Test File Organization

**Location:**
- Rust unit tests are co-located in the same file as the code, inside a trailing `#[cfg(test)] mod tests { use super::*; ... }` block. Verified in 24 files under `crates/slicevcs-cli/src/`, e.g. `crates/slicevcs-cli/src/ref_publication.rs` (line ~352) and `crates/slicevcs-cli/src/pool.rs` (line ~245).
- Rust integration tests in a separate `crates/slicevcs-cli/tests/` directory: Not detected (no such directory in the tracked files).
- Shell integration fixtures live in top-level `tests/` (about 33 `.sh` files).
- `experiments/jj-backend/` has its own `projection_smoke.sh` and `smoke.sh`; it is excluded from the workspace and not part of the CI-run fixture list (verified in the workflow file).

**Naming:**
- Rust: test functions are descriptive `snake_case` sentences without a `test_` prefix: `rejects_bad_protocol_names`, `request_id_validation` (`crates/slicevcs-cli/src/ref_publication.rs`).
- Shell: `tests/<area>_<scenario>.sh`, e.g. `tests/git_mirror_pin.sh`, `tests/writable_projection.sh`, `tests/format_guard.sh`, `tests/product_tranche3.sh`.

**Structure:**
```
crates/slicevcs-cli/src/<module>.rs
  ...production code...
  #[cfg(test)]
  mod tests {
      use super::*;
      fn helper(...) -> ... { ... }   // local helpers live inside the mod
      #[test]
      fn <descriptive_name>() { ... }
  }

tests/<area>_<scenario>.sh            # one scenario per script
tests/bootstrap.sh                    # shared preparation; referenced by others
```

## Test Structure

**Unit test suite organization (Rust):**
```rust
// crates/slicevcs-cli/src/ref_publication.rs (excerpt pattern)
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_protocol_names() {
        for name in [/* invalid inputs */] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
        assert!(check_name(&"x".repeat(256)).is_err());
    }

    #[test]
    fn request_id_validation() {
        for id in ["", "a/b", "a\n", "a b"] { assert!(check_request_id(id).is_err()); }
        assert!(check_request_id(&"x".repeat(129)).is_err());
        check_request_id("client-1.retry_2").unwrap();
    }
}
```
- Pattern: table-style loops over bad inputs, then boundary checks (`"x".repeat(256)` / `129`), then one positive case with `.unwrap()`.
- Assertion messages use `"{name:?}"` formatting to identify the failing input.

**Setup/teardown:**
- Fixtures are built by small helpers inside the test module (e.g. `fn store(root:&Path,name:&str)->PathBuf` in `crates/slicevcs-cli/src/pool.rs`). They create directories under a temp root (`tempfile::tempdir()`, used in `crates/slicevcs-cli/src/store_format.rs` test module).
- Drop-based cleanup: tests call `drop(handle)` explicitly before checking on-disk state (observed in `crates/slicevcs-cli/src/pool.rs`: `drop(first);` before asserting the second attach succeeds).
- Shell teardown: `trap ... EXIT` removes scratch directories.

**Assertion pattern (Rust):**
- Filesystem postconditions are asserted directly: `assert!(!a.join(CHUNKS).exists() && !b.join(CHUNKS).exists());` in `crates/slicevcs-cli/src/pool.rs`.
- Identity/pool invariants use `assert_ne!`/`assert_eq!` on IDs (`assert_ne!(left.repo_id,right.repo_id);assert_eq!(left.pool_id,right.pool_id);`).

## Mocking

**Framework:** none. No mocking crate is declared.

**Patterns (observed):**
- Fault injection is done with real executables, not mocks. `tests/git_mirror_worker.sh` writes a `git` shim (`shim/git`, a Python script) into a temp directory and puts it first on `PATH`. The shim honours `SHIM_MODE=stall` to pause `git hash-object` during staging, and `REAL_GIT` to delegate to the real binary.
- Deterministic stalls use ready/release files: the shim writes `SHIM_READY` and waits for `SHIM_RELEASE` (with a 45-second upper bound).
- Filesystem-level fault setup is done by moving or corrupting files (`tests/format_guard.sh` moves `slicevcs-format` aside, writes `future-format`, then restores it).

**What to Mock:**
- External process boundaries that the fixture must control deterministically (git network/stall behavior) — use a shim executable as shown in `tests/git_mirror_worker.sh`.
- Network: `tests/bootstrap.sh` blocks network connections for the fixture run; do not add tests that require outbound access.

**What NOT to Mock:**
- The jj store and SimpleBackend: fixtures exercise the real backend via the built `slicevcs` binary (`tests/smoke.sh` runs `"$BIN" init-slice`, `commit`, `file show`, `edit`).
- Git history: fixtures create real Git repositories and run real `git` commands (`tests/git_export_roundtrip.sh`, `tests/git_import_fixture.sh`).
- On-disk store markers: `tests/format_guard.sh` exercises the real marker file.

## Fixtures and Factories

**Test Data:**
- Deterministic random binary data in Python: `random.Random(1838).randbytes(4*1024*1024)` in `tests/smoke.sh`. Use a fixed seed for any new generated fixture.
- Duplicated content is created deliberately (`copy.bin` equals `sample.bin`) to check deduplication (`tests/smoke.sh`).
- Targeted edits are made at fixed offsets (e.g. `data[250000:250008]=b"modified"`) to produce a second version.

**Location:**
- Fixtures are generated inside the per-run scratch directory `$WORKROOT` at test time. No checked-in binary fixture was found beyond `docs/assets/` (images, not test data).
- Benchmark outputs are stored as JSON under `docs/benchmarks/` (e.g. `docs/benchmarks/whole-workspace-replay-2026-12-29.json`); these are records, not test inputs.

**Identities and paths:**
- Use `example.invalid` addresses and `SliceVCS-Test` / `Original` author names (`tests/smoke.sh`, `tests/git_mirror_worker.sh`). Do not place personal or employer identities in fixtures.

## Shell Fixture Conventions

**Required environment (checked at top of script):**
- `BIN`: exact path to the built `slicevcs` binary. Usually `$PWD/target/debug/slicevcs`.
- `WORKROOT`: an isolated scratch directory. CI creates it under `$RUNNER_TEMP`.
- Optional: `PACKED_TREES=0|1` toggles packed-tree mode (`.github/workflows/native-git-mirror.yml` runs each fixture twice). `SUPERVISOR` points at `scripts/mirror-supervise.py` for `tests/git_mirror_supervisor.sh`.

**Isolation rules observed:**
- Per-run config: `JJ_CONFIG_DIR` pointed under the scratch directory.
- Git isolation: `GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null`.
- Filesystem type probing: `tests/git_mirror_worker.sh` uses `stat -f -c %t` to decide whether `$WORKROOT` is on a filesystem type it supports, otherwise falls back to a `mktemp -d /dev/shm/...` directory with an EXIT trap. Note this is Linux-oriented `stat` syntax (verified in the file); on macOS `stat -f` has different semantics, so run these fixtures on Linux only.

**Assertion style:**
- `test "$A" != "$B"` for inequality; `cmp file1 file2` for byte equality; `grep -q` for expected log text; `test ! -e path` for absence.
- The final line prints a `PASS:` summary that names what was proven (e.g. `echo "PASS: independent invocations read both versions; no Git object database; no SimpleBackend file copies. ..."`).

**CI wiring:**
- `.github/workflows/native-git-mirror.yml` runs on pull requests to `develop` that touch listed paths (native_git, pack_pin, backend, pool, git_import, main, the mirror fixtures, `scripts/mirror-supervise.py`, `Cargo.lock`, `scripts/bootstrap.sh`).
- Steps: checkout pinned SHA, install `libfuse3-dev pkg-config clang make openssh-server openssl`, `bash scripts/bootstrap.sh --test`, `cargo build --locked -p slicevcs`, then run the fixture list in order, each with `PACKED_TREES` 0 and 1 where applicable.
- Fixtures that are NOT listed in that workflow (e.g. `tests/smoke.sh`, `tests/format_guard.sh`, `tests/multi_root_pool.sh`, `tests/writable_*.sh`, `tests/product_*.sh`, `tests/ref_publication.sh`, `tests/retention_inventory.sh`, `tests/metadata_diff.sh`, `tests/pooled_*.sh`, `tests/whole_workspace_replay.sh`, `tests/fixed_revision_mount.sh`, `tests/projection_smoke.sh`) are not executed by either workflow file read. Whether they are run on another runner is Not detected in the repository; `docs/build.md` and `docs/release.md` describe a mounted qualification path that is out of scope for CI.

## Test Types

**Unit Tests (Rust):**
- Scope: validation functions, protocol name/ID rules, pool and store invariants, signed-ref and authorization logic. Located in trailing `mod tests` blocks in 19 source files.
- Approach: pure function checks plus tempdir-backed filesystem checks.

**Integration / Fixture Tests (shell):**
- Scope: end-to-end behavior of the built `slicevcs` binary against real jj stores and real Git repositories. Includes FUSE/projection checks (`tests/writable_fuse_callbacks.sh`, `tests/fixed_revision_mount.sh`) that require FUSE permissions.
- Approach: run the binary as a subprocess, then verify results with `cmp`, `grep`, `sha256sum`, `du`, and `find`.

**Python helper tests:** `scripts/mirror-supervise.py` is exercised by `tests/git_mirror_supervisor.sh`, which CI runs with `SUPERVISOR` set. No test was found for `scripts/release/package.py`. Neither script has Python unit tests.

**E2E Tests:** Not used as a separate framework. The shell fixtures serve this role.

**Verification gates (docs/release.md, AGENTS.md):** Product verification gates must pass before merge, and GitFlow route checks are advisory. Do not bypass either.

## Common Patterns

**Negative assertion (Rust):**
```rust
for id in ["", "a/b", "a\n", "a b"] {
    assert!(check_request_id(id).is_err());
}
```

**Boundary assertion (Rust):**
```rust
assert!(check_name(&"x".repeat(256)).is_err());   // one over the limit
check_request_id("client-1.retry_2").unwrap();     // valid positive case
```

**Negative assertion (shell):**
```bash
if "$BIN" log --ignore-working-copy >"$WORKROOT/logs/format-unknown.log" 2>&1; then
    echo "unknown marker accepted"; exit 1
fi
grep -q "unsupported SliceVCS store format" "$WORKROOT/logs/format-unknown.log"
```

**Byte-level round trip (shell):**
```bash
"$BIN" file show -r "$A" sample.bin > "$WORKROOT/recovered-a.bin"
cmp "$WORKROOT/version-a.bin" "$WORKROOT/recovered-a.bin"
```

**Async testing (Rust):** Async functions in `crates/slicevcs-cli/src/ref_publication.rs` (`publish`, `state`) use `async fn` and `async-trait`; there is no `#[tokio::test]`. Unit tests drive async backend calls with `futures::executor::block_on` (`crates/slicevcs-cli/src/backend.rs:238`-`:253`).

**Error testing (Rust):** Use `assert!(f(...).is_err())` for expected failures. Use `.unwrap()` in tests only; the unit tests do not assert on error kinds or messages.

## Coverage

**Requirements:** None enforced. No coverage threshold and no coverage job in the CI workflows read.

**Observed test density:**
- `#[test]` functions per file range from 1 to 8 (e.g. `crates/slicevcs-cli/src/authorization.rs` has 8). Most modules have 1 to 2.
- Files with no `#[test]` function: `pooled_revision.rs`, `projection_fuse.rs`, `metadata_diff.rs`, `lib.rs`, `main.rs`, `native_git/gitignore.rs`, `native_git/worker.rs`. Most are covered only by shell fixtures; the FUSE and pooling fixtures do not run in CI.

**View Coverage:** Not configured.

## Guidance for New Tests

- Add Rust unit tests in the trailing `#[cfg(test)] mod tests` of the module you change. Use `tempfile` for disk state.
- Add a shell fixture under `tests/<area>_<scenario>.sh` following the header/`set -euo pipefail`/`:?` pattern above, print a `PASS:` line, and clean up with `trap ... EXIT`.
- If the fixture touches native Git mirror paths, add it to `.github/workflows/native-git-mirror.yml` in the run list and its path filter, or state why it is excluded.
- Run nothing heavy locally; hand execution to the isolated runner per AGENTS.md.

---

*Testing analysis: 2027-01-01*
