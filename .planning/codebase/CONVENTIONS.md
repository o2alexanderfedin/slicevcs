---
last_mapped_commit: b8811db42b13066a831991f71a5695b61939aec9
last_mapped_at: 2027-01-01
---
# Coding Conventions

**Analysis Date:** 2027-01-01

## Naming Patterns

**Files:**
- Rust modules use `snake_case.rs` under `crates/slicevcs-cli/src/`, e.g. `crates/slicevcs-cli/src/ref_publication.rs`, `crates/slicevcs-cli/src/native_git/projection_policy.rs`.
- A module with submodules uses both a file and a directory of the same name: `crates/slicevcs-cli/src/native_git.rs` declares `native_git/worker.rs`, `native_git/remote.rs`, `native_git/gitignore.rs`, `native_git/projection_policy.rs`; `crates/slicevcs-cli/src/guarded_refs.rs` declares `guarded_refs/durable.rs`.
- Shell test fixtures are `snake_case.sh` or `kebab-case` prefixed by feature: `tests/git_mirror_worker.sh`, `tests/git_export_roundtrip.sh`, `tests/writable_fuse_rename.sh` (note: the `tests/` directory mixes `_` and `-` only in the mirror-supervisor script: `scripts/mirror-supervise.py` uses `-`).
- Python helper scripts use `kebab-case.py` (`scripts/mirror-supervise.py`) or `snake_case.py` (`scripts/release/package.py`). Both forms are present; no single rule is enforced.
- Docs use `kebab-case.md` under `docs/` and `docs/design/` (e.g. `docs/design/local-mirror-worker.md`).

**Functions:**
- `snake_case` for all Rust functions, e.g. `check_name`, `check_request_id`, `load_single`, `publish_overlay` in `crates/slicevcs-cli/src/ref_publication.rs`.
- Validation helpers are named `check_*` and return `io::Result<()>`.
- Constructors/lookup helpers are named by what they return: `target_of`, `commit_id`, `operation_id`.
- Shell functions are `snake_case` or `lower_case` (e.g. `cleanup` in `tests/git_import_corpus.sh`).

**Variables:**
- Rust locals are `snake_case`. Short abbreviations are common in the codebase (`req`, `repo`, `loader`, `tmp`, `p`, `f`).
- Shell environment inputs are `UPPER_CASE` and validated at the top of scripts with `: "${VAR:?message}"`, e.g. `: "${BIN:?exact binary path}" "${WORKROOT:?isolated scratch}"` in `tests/smoke.sh` and `tests/format_guard.sh`.
- Python uses `snake_case` variables and `UPPER_CASE` module constants where applicable.

**Types:**
- `PascalCase` for structs/enums: `Request`, `State`, `Receipt` in `crates/slicevcs-cli/src/ref_publication.rs`.
- Wire-format types derive `Serialize`/`Deserialize` with `serde`. Request structs use `#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]`.
- Constants are `SCREAMING_SNAKE_CASE`: `RECEIPT_ATTRIBUTE` in `crates/slicevcs-cli/src/ref_publication.rs`, `CHUNKS` in `crates/slicevcs-cli/src/pool.rs`.
- Attribute/protocol identifiers are dotted, versioned strings: `slicevcs.ref-publication.v1`, `slicevcs-content-v1`, `.slicevcs-mirror-pack-pin-v1`. New on-disk or protocol identifiers follow the `-vN` / `.vN` suffix pattern.

## Code Style

**Formatting:**
- No `rustfmt.toml` or `.rustfmt.toml` exists at the repository root (verified by listing).
- `rust-toolchain.toml` pins `channel = "1.100.0"` with `components = ["rustfmt", "clippy"]`, so both tools are installed for the pinned toolchain.
- Observed source in `crates/slicevcs-cli/src/` is NOT uniformly rustfmt-formatted. Examples: `crates/slicevcs-cli/src/ref_publication.rs` contains compact forms such as `pub(crate) async fn publish_overlay(...)->io::Result<Receipt>{` and multiple `use` items on one line; `crates/slicevcs-cli/src/pool.rs` test helpers use `fn store(root:&Path,name:&str)->PathBuf {` with no spaces after colons.
- Two styles coexist: a compact hand-written style (no spaces around `:`/`->`, braces on the signature line) and a more conventional rustfmt-like style. When editing a file, match the surrounding file rather than reformatting it wholesale.
- Do not introduce a repo-wide reformat in a feature PR; the codebase has no enforced formatter gate (see CONCERNS.md).
- Indentation: Rust and shell files do not use one consistent width (`tests/format_guard.sh` uses 4 spaces in `if` blocks; `tests/git_mirror_worker.sh` mixes 2 and 4). Match the surrounding file.

**Linting:**
- No `clippy.toml` or `.clippy.toml` exists.
- Neither `.github/workflows/gitflow.yml` nor `.github/workflows/native-git-mirror.yml` runs `cargo fmt --check` or `cargo clippy` (verified by reading both files).
- `#[allow(...)]` attributes: zero occurrences under `crates/slicevcs-cli/src` (verified by grep). Do not add lint suppressions without a reason recorded in the code.
- `todo!()` / `unimplemented!()`: zero occurrences. `TODO`/`FIXME` markers: zero occurrences in `crates/slicevcs-cli/src`.

**Shell scripts:**
- Every script in `tests/` and `scripts/` starts with `#!/usr/bin/env bash` and `set -euo pipefail` (verified in `tests/smoke.sh`, `tests/format_guard.sh`, `tests/git_mirror_worker.sh`, `tests/bootstrap.sh`).
- Required inputs are asserted up front with `: "${BIN:?...}"` and `: "${WORKROOT:?...}"`.
- Cleanup uses `trap ... EXIT` (e.g. `trap 'rm -rf -- "$work"' EXIT` in `tests/bootstrap.sh`; `trap cleanup EXIT` in `tests/git_import_corpus.sh`).
- Success is reported with a `PASS:` or `<NAME>_PASS:` line on stdout; failures exit non-zero via `set -e`, or explicitly with `echo "...accepted"; exit 1` (`tests/format_guard.sh`).
- Embedded Python is passed as a heredoc: `python3 - <<'PY' ... PY` (used in `tests/smoke.sh`, `.github/workflows/gitflow.yml`).
- Isolation is explicit: scripts set `JJ_CONFIG_DIR`, `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null` to avoid host configuration (`tests/git_mirror_worker.sh`).
- Test identities use the non-personal placeholder domain `example.invalid` (`JJ_EMAIL=slicevcs-test@example.invalid` in `tests/smoke.sh`). Keep this convention; never use real addresses.

**Python scripts:**
- Standard-library only in the files observed (`scripts/mirror-supervise.py` imports `argparse`, `ctypes`, `json`, `os`, `pathlib`, `shutil`, `signal`, `subprocess`). Do not add third-party dependencies to `scripts/`.
- Module docstring at the top describes purpose (e.g. `"""Linux foreground supervisor for the two existing SliceVCS mirror workers.`).

## Import Organization

**Rust order (observed in `crates/slicevcs-cli/src/ref_publication.rs`):**
1. Crate-local imports (`use crate::backend::SliceBackend;`)
2. External workspace crates (`jj_core`, `jj_lib`)
3. `serde`
4. `std`

**Rust crate root:** `crates/slicevcs-cli/src/lib.rs` re-exports public modules with `pub mod <name>;` (e.g. `pub mod authorization;`, `pub mod signed_refs;`, `pub mod guarded_refs;`). Modules used only internally are declared in `main.rs` or in their parent module.

**Path Aliases:**
- None configured. Rust uses `crate::` paths; there are no `[patch]`-level aliases other than the `fuser` patch in the root `Cargo.toml`.
- Root `Cargo.toml` declares `[workspace] members = ["crates/slicevcs-cli"]` and excludes `experiments/jj-backend`. Dependencies reference sibling checkouts by relative path (`../../../jj/lib`, `../../../slicefs/...`), so imports of those crates depend on the pinned sibling layout prepared by `scripts/bootstrap.sh`.

## Error Handling

**Rust:**
- Functions that can fail return `std::io::Result<T>` (dominant pattern across `crates/slicevcs-cli/src/`; roughly 58 functions declare `Result<` and `io::Result` is used for protocol validation).
- Ad-hoc errors use a local helper: `fn error(message: impl Into<String>) -> io::Error { io::Error::other(message.into()) }` in `crates/slicevcs-cli/src/ref_publication.rs`. Prefer this over introducing a new error crate.
- `anyhow` and `thiserror` are not used in `crates/slicevcs-cli/src` (verified by grep: zero files).
- `Box<dyn Error>` is not used in the crate (verified by grep).
- `.unwrap()` appears about 335 times in `crates/slicevcs-cli/src`, predominantly inside `#[cfg(test)]` modules. `.expect(` appears 6 times. In non-test code, propagate with `?` and return `io::Result`.
- Validation happens at the boundary: protocol inputs are checked by small functions before use, e.g. `check_name` rejects names over 255 bytes and `check_request_id` rejects empty IDs, IDs containing `/`, newline or space, and IDs over 128 bytes; the accepted character set beyond these cases was not read in full (verify in `crates/slicevcs-cli/src/ref_publication.rs`).
- Atomic file writes use `tempfile::NamedTempFile::new_in(path)?` followed by a rename (`crates/slicevcs-cli/src/store_format.rs`). Write durable state this way.

**Shell:**
- Fail fast with `set -euo pipefail`. Assert required environment variables with `:?`.
- Assert expected output with `grep -q` and `cmp` (e.g. `grep -q "missing SliceVCS format marker" "$WORKROOT/logs/format-missing.log"`).
- Negative checks are written as `if CMD; then echo "... accepted"; exit 1; fi`.

## Logging

**Framework:** none. No `log`, `tracing`, or `env_logger` crate is in `crates/slicevcs-cli/Cargo.toml` (verified).

**Patterns:**
- CLI output goes through `println!` (7 occurrences) and a single `eprintln!` (1 occurrence) in `crates/slicevcs-cli/src`. Use `println!` for command results.
- Shell scripts use `echo` for progress and a final `PASS:` line; diagnostic output is redirected to files under `$WORKROOT/logs/`.

## Comments

**When to Comment:**
- Module-level `//!` doc comments state the design contract and its limits. Example from `crates/slicevcs-cli/src/ref_publication.rs`: "This is not a distributed CAS or security boundary. We only support the concrete upstream SimpleOpHeadsStore on an exclusive trusted local disk." Write limits and threat-model statements this way.
- Inline `//` comments explain non-obvious invariants (e.g. "Permit the intentionally large binary fixture in this isolated repository only." in `tests/smoke.sh`).
- Shell fixtures open with a `#` comment line describing what they prove (`tests/git_mirror_worker.sh`: "Local worker: real pinned native history, disposable Git destinations, deterministic staging stall, policy fencing and uncertain CAS replay.").

**Rust doc comments:**
- Public items in the design-heavy modules carry `///` docs. Not every private function is documented; do not add doc comments to trivial helpers.

## Function Design

**Size:** Large functions are common in the publication and pool modules (e.g. `publish` and `publish_overlay` in `crates/slicevcs-cli/src/ref_publication.rs`). New code should extract helpers rather than grow these further.

**Parameters:** Pass `&ReadonlyRepo` / `&RepoLoader` references into helpers; pass owned `String` only for stored values. Use `impl Into<String>` for error-message helpers.

**Return Values:** `io::Result<T>` for fallible operations; `Option<T>` for lookups that may legitimately be absent (`target_of` returns `io::Result<Option<String>>`).

## Module Design

**Exports:** `pub` on items used by the binary crate or tests; `pub(crate)` for crate-internal entry points (`pub(crate) async fn publish_overlay`, `pub(crate) fn check_name`).

**Barrel Files:** Not used. `lib.rs` lists modules directly.

**Serialization:** Protocol and on-disk records use `serde` derives and JSON (`serde_json`). Keep field names `snake_case` in Rust with serde defaults.

## Project Workflow Conventions (from AGENTS.md and CONTRIBUTING.md)

- GitFlow. Branch from `develop` using one of `feature/`, `bugfix/`, `fix/`, `docs/`, `chore/`, `test/`, `perf/`, `refactor/`, `experiment/`, `product/`. Open PRs to `develop`.
- `release/*` branches from `develop` target `main` and are backmerged to `develop`. `hotfix/*` branches start from `main` and also reach `develop`.
- No direct commits to `main` or `develop`. No force pushes or deletion of protected branches.
- Route checks are enforced by `.github/workflows/gitflow.yml` (job "Validate GitFlow"), which reads only pull-request metadata and holds read-only permissions.
- Initialize a local clone with `bash scripts/init-gitflow.sh`.
- Do not commit credentials, internal infrastructure logs, or employer data. Use test identities under `example.invalid`.
- Heavy builds and tests belong on an approved isolated runner (AGENTS.md).

---

*Convention analysis: 2027-01-01*
