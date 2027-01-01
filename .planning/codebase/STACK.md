---
last_mapped_commit: b8811db42b13066a831991f71a5695b61939aec9
last_mapped_at: 2027-01-01
---
# Technology Stack

**Analysis Date:** 2027-01-01

## Languages

**Primary:**
- Rust, edition 2024 - all product code in `crates/slicevcs-cli/src/` (about 9,240 lines across `crates/slicevcs-cli/src/*.rs` and `crates/slicevcs-cli/src/*/*.rs`)
- Rust, edition 2024 - spike crate in `experiments/jj-backend/src/` (excluded from the workspace, see `Cargo.toml`)

**Secondary:**
- Bash - build bootstrap and test harness: `scripts/bootstrap.sh`, `scripts/init-gitflow.sh`, `scripts/release/verify-mounted.sh`, `tests/*.sh` (35 tracked shell scripts, 30 of them in `tests/`)
- Python 3 - mirror supervisor and release packaging: `scripts/mirror-supervise.py`, `scripts/release/package.py`

## Runtime

**Environment:**
- Target platform: Linux x86-64 GNU. Development and qualification are documented as Linux-only (`docs/build.md`, `README.md`).
- Mounted FUSE behavior requires a real `/dev/fuse`, FUSE3 and `fusermount3` (`docs/build.md`).
- Rust toolchain pinned to `1.100.0` with `rustfmt` and `clippy` components in `rust-toolchain.toml`.
- Git is invoked as a subprocess (`crates/slicevcs-cli/src/git_source.rs`, `crates/slicevcs-cli/src/native_git/remote.rs`).
- OpenSSH `ssh-keygen` is invoked as a subprocess for signing and verification (`crates/slicevcs-cli/src/signed_refs.rs`, `crates/slicevcs-cli/src/guarded_refs.rs`; default path `/usr/bin/ssh-keygen`).

**Package Manager:**
- Cargo (via Rustup-managed toolchain)
- Workspace manifest: `Cargo.toml` (members: `crates/slicevcs-cli`; `experiments/jj-backend` excluded)
- Lockfile: `Cargo.lock` present and tracked; contains 403 `[[package]]` entries. Bootstrap and CI use `--locked`.

## Frameworks

**Core:**
- Jujutsu (`jj-lib`, `jj-cli`, `jj-core`, `jj-simple-stores`) - version-control engine; consumed as local path dependencies from a sibling checkout (`crates/slicevcs-cli/Cargo.toml`). Pinned commit `7c41378fabc3603d72c4b77fc3ab77cc0aab1412` per `docs/build.md`.
- SliceFS (`slicefs`, `slicefs-traits`, `chunk-store`) - content-addressed storage and filesystem projection; local path dependencies from a sibling checkout. Pinned commit `b09850e4621a3a94cf9fba5961dbd458a0e74359` per `docs/build.md`.
- `fuser` - FUSE filesystem binding, vendored through a `[patch.crates-io]` path override in `Cargo.toml` (`../slicefs/vendor/fuser`). Unix-only dependency in `crates/slicevcs-cli/Cargo.toml`. Used in `crates/slicevcs-cli/src/projection_fuse.rs`.
- `clap` 4.6.1 (derive feature) - CLI parsing in `crates/slicevcs-cli/src/main.rs`.

**Testing:**
- Rust built-in test harness (`#[test]` modules inside source files such as `crates/slicevcs-cli/src/guarded_refs.rs`, `crates/slicevcs-cli/src/signed_refs.rs`).
- `tempfile` 3 (dev/runtime use in the crate).
- Shell integration suites in `tests/*.sh`, run via `scripts/bootstrap.sh --test` and the CI workflow.

**Build/Dev:**
- Cargo with `resolver = "3"` (`Cargo.toml`)
- `scripts/bootstrap.sh` - one-command checkout of pinned sibling repos, locked build and test (`--release`, `--test`, `--prepare-only` flags per `docs/build.md`)
- GitHub Actions workflows: `.github/workflows/gitflow.yml`, `.github/workflows/native-git-mirror.yml`

## Key Dependencies

**Direct (from `crates/slicevcs-cli/Cargo.toml`):**
- `async-trait` =0.1.89 - async trait support for backend traits
- `futures` =0.3.32 - async utilities
- `serde` 1 (derive) and `serde_json` 1 - metadata and policy serialization (e.g. `git-mirror-remote-policy-v1.json` and journal files in `crates/slicevcs-cli/src/native_git/remote.rs`)
- `tempfile` 3 - temporary directories
- `libc` 0.2 (Unix only) - `geteuid` and file-mode checks in `crates/slicevcs-cli/src/native_git/remote.rs`
- `clap` 4.6.1 - command-line interface

**Transitive, notable (verified present in `Cargo.lock` only; not declared directly):**
- `tokio` - async runtime, pulled in via the jj/slicefs dependency graph
- `gix-*` crates (`gix-glob`, `gix-ignore`, `gix-path`, etc.) - Git-ignore and path handling, pulled in via the jj graph
- `prost` - protobuf, pulled in via the jj graph
- `zstd`, `sha2`, `blake2` - compression and hashing, pulled in via the jj/slicefs graph

**Infrastructure:**
- No database client, ORM or embedded database crate detected in any `Cargo.toml` or `Cargo.lock` entry reviewed. Metadata persistence uses JSON files and Jujutsu SimpleBackend (`README.md`).

## Configuration

**Environment:**
- No `.env` file is present at the repository root. No `.env*` files were read.
- Runtime environment variables read by code (verified via `std::env::var` / `env::var_os` calls):
  - `SLICESVC_DURABLE_TEST_ROOT`, `SLICESVC_DURABLE_TEST_MODE`, `SLICESVC_DURABLE_TEST_EPOCH`, `SLICESVC_DURABLE_TEST_WIRE` (spelled `SLICESVC`, not `SLICEVCS`, in the source; durable-guard test harness, `crates/slicevcs-cli/src/guarded_refs/durable.rs`)
  - `SLICEVCS_ARENA_TEST_ROOT`, `SLICEVCS_ARENA_TEST_START` (arena test harness)
  - `GIT_SSH_VARIANT` is set on Git child processes in `crates/slicevcs-cli/src/native_git/remote.rs` (around line 440)
- Shell scripts reference `WORKROOT`, `TESTS`, `CARGO_LOG`, `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`, `SUPERVISOR`, `BIN`, `PACKED_TREES` (`tests/*.sh`, `.github/workflows/native-git-mirror.yml`).
- Build configuration: `Cargo.toml`, `rust-toolchain.toml`, `Cargo.lock`. No `.cargo/config.toml` was detected in tracked files.

**Build:**
- `Cargo.toml` - workspace and `[patch.crates-io]` fuser override
- `crates/slicevcs-cli/Cargo.toml` - crate manifest, license `MIT OR Apache-2.0`, version `0.2.0`, `publish = false`
- `experiments/jj-backend/Cargo.toml` - standalone spike manifest with its own `[workspace]`
- `rust-toolchain.toml` - toolchain pin

## Platform Requirements

**Development:**
- Linux x86-64 (qualification platform). FUSE3 development and runtime packages; `pkg-config`, `clang`, `make`, `openssh-server`, `openssl` per CI (`.github/workflows/native-git-mirror.yml`).
- Git, Bash, GNU coreutils, Rustup/Cargo.
- Sibling checkouts of `jj` and `slicefs` in the parent directory (required by path dependencies; see `docs/build.md`).
- Python 3 (for mirror supervisor and release scripts).

**Production:**
- Pre-alpha. Distribution is a Linux x86-64 GNU binary produced by `scripts/release/package.py` (`slicevcs-v{version}-linux-x86_64-gnu`). Release notes: `docs/releases/v0.2.0.md`.
- Not a hosted service. No deployment target, container image or cloud runtime configuration was detected in tracked files.

---

*Stack analysis: 2027-01-01*
