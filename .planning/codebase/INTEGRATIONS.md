---
last_mapped_commit: b8811db42b13066a831991f71a5695b61939aec9
last_mapped_at: 2027-01-01
---
# External Integrations

**Analysis Date:** 2027-01-01

## APIs & External Services

**Git remotes (optional, development-only mirror transport):**
- Scope: HTTPS and SSH Git remotes used by the native-to-Git mirror worker. Implemented in `crates/slicevcs-cli/src/native_git/remote.rs`; Git subprocess spawned from `command()` in that file.
- Accepted URL forms: `https://` and `ssh://` only, plus local `file` bindings. Credentials, query strings, fragments, percent-encoding and SCP-style URLs are rejected (`remote.rs`, URL parser around lines 50-105).
- Transport hardening applied to every Git child process (`remote.rs`, around lines 436-450): `protocol.allow=never` with per-protocol allow, `GIT_TERMINAL_PROMPT=0`, `GIT_ASKPASS=/bin/false`, `SSH_ASKPASS=/bin/false`, `credential.helper=` cleared, `http.sslVerify=true`, `http.followRedirects=false`, `core.hooksPath=/dev/null` unless a hooks path is supplied.
- Auth: no credentials stored in the repository. HTTPS may use an optional external credential helper that must be an absolute, canonical, non-group/world-writable executable with no arguments (`helper_identity` in `remote.rs`, lines 18-35). Helpers cannot be combined with SSH.
- SDK/Client: the `git` CLI as a subprocess (`crates/slicevcs-cli/src/git_source.rs` line 10 and `remote.rs`). No Rust HTTP or SSH client crate is declared.
- Tests: `tests/git_mirror_network.sh` exercises real HTTPS and SSH transport against synthetic loopback endpoints with a generated CA and generated SSH host key.

**SSH signing and verification:**
- Purpose: signed ref advertisements and transition verification.
- Implementation: spawns `ssh-keygen` (`crates/slicevcs-cli/src/signed_refs.rs`, functions `sign_ssh_advertisement` around line 353 and `verify_ssh_transition` around line 379). Both require absolute paths to the program, key file and allowed-signers file.
- Default program path in tests and trust configuration: `/usr/bin/ssh-keygen` (`crates/slicevcs-cli/src/guarded_refs.rs` lines 197 and 269).
- Library path: `jj_lib::ssh_signing::SshBackend` is imported in `crates/slicevcs-cli/src/signed_refs.rs` line 6.

**Remote Git repository (import source):**
- Git history import reads a local Git repository via `git` subprocess: `crates/slicevcs-cli/src/git_import.rs`, `crates/slicevcs-cli/src/git_source.rs`.
- Import benchmark documented against a frozen SliceFS mirror (`docs/benchmarks/full-slicefs-history.md`). This is local, not a live remote.

**Upstream source dependencies (build-time, not runtime services):**
- Jujutsu repository, pinned at commit `7c41378fabc3603d72c4b77fc3ab77cc0aab1412`, expected as sibling `../jj` (`docs/build.md`).
- SliceFS repository, pinned at commit `b09850e4621a3a94cf9fba5961dbd458a0e74359`, expected as sibling `../slicefs` (`docs/build.md`).
- Fetched by exact SHA by `scripts/bootstrap.sh` during the source bootstrap. Cargo/Rustup may download the toolchain and locked crate sources (`docs/build.md`).
- Source origin of SliceVCS itself: `https://github.com/o2alexanderfedin/slicevcs.git` (`docs/build.md`).

## Data Storage

**Databases:**
- None detected. No database client, ORM or database connection string was found in `Cargo.toml`, `Cargo.lock` direct entries, or source imports.

**Content-addressed storage:**
- SliceFS `chunk-store` crate (path dependency `crates/slicevcs-cli/Cargo.toml`) provides deduplicated content storage.
- Native store and metadata are stored on the local filesystem.

**Metadata persistence (local JSON):**
- Mirror remote policy and journal files: `git-mirror-remote-policy-v1.json`, `git-mirror-remote-journal-v1.json`, owner record `owner.json`, scratch directory `git-mirror-remote-worker-v1` (constants in `crates/slicevcs-cli/src/native_git/remote.rs`, lines 7-12).
- Prototype metadata uses Jujutsu SimpleBackend (`jj-simple-stores`, `README.md`).

**File Storage:**
- Local filesystem only. Working-copy projection through Linux FUSE (`crates/slicevcs-cli/src/projection_fuse.rs`, `fuser`).

**Caching:**
- None detected as an external service.

## Authentication & Identity

**Auth Provider:**
- None external. Repository authorization is implemented in-process: `crates/slicevcs-cli/src/authorization.rs` defines principals, scopes, rules and an access-check API (`Policy`, `check`, `with_authorized`). Design documented in `docs/design/repository-authorization.md`.
- Commit signing uses SSH keys through `ssh-keygen` and jj's SSH backend (see SSH signing above).
- Git credentials: none stored by the project. Optional external HTTPS credential helper only, as described under Git remotes.

## Monitoring & Observability

**Error Tracking:**
- None detected.

**Logs:**
- Structured JSON event lines written to stderr by the mirror supervisor (`scripts/mirror-supervise.py`, `emit()` function).
- Raw Git transport and helper output is intentionally not logged or persisted (`crates/slicevcs-cli/src/native_git/remote.rs` header comment).
- Cargo logging via `CARGO_LOG` in test scripts.

## CI/CD & Deployment

**Hosting:**
- Source: GitHub (`https://github.com/o2alexanderfedin/slicevcs`), per `README.md` and `docs/build.md`.
- Distribution: GitHub Releases. `README.md` links release tag `v0.2.0`. No publishing to crates.io (`publish = false` in `crates/slicevcs-cli/Cargo.toml`).

**CI Pipeline:**
- GitHub Actions.
  - `.github/workflows/gitflow.yml`: on pull requests to `main` and `develop`, validates the branch route (`release/` or `hotfix/` to `main`; allowed feature prefixes to `develop`). Runs `python3` inline. Uses `contents: read` permissions.
  - `.github/workflows/native-git-mirror.yml`: on pull requests to `develop` that touch mirror-related paths. Runs on `ubuntu-24.04`, uses `actions/checkout@v4` with `persist-credentials: false`, installs `libfuse3-dev pkg-config clang make openssh-server openssl` via `apt-get`, runs `scripts/bootstrap.sh --test`, `cargo build --locked -p slicevcs`, and the `tests/git_*.sh` suites.
- Release gate scripts: `scripts/release/verify-mounted.sh` and `scripts/release/package.py`. The packager requires the string `FUSE_PASS:` in the test log and `RELEASE_PACKAGE_RUNTIME_PASS` in the release gate log.

## Environment Configuration

**Required env vars (runtime):**
- None required for the core binary in the reviewed code. Test-only variables are listed in `STACK.md`.
- `GIT_SSH_VARIANT` is set internally for child Git processes; not user-supplied.

**Secrets location:**
- No secrets are stored in the repository. No `.env` file is present. The CI workflow uses the default `GITHUB_TOKEN` context only for checkout, with credentials not persisted.
- Test-only SSH keys and CA material are generated at test time, not committed (`tests/git_mirror_network.sh`).

## Webhooks & Callbacks

**Incoming:**
- None. The project exposes no HTTP server in the reviewed source.

**Outgoing:**
- None. Mirror publication is a Git push to a configured, explicitly opted-in remote, performed by the `git` subprocess described above (`crates/slicevcs-cli/src/native_git/remote.rs`).

---

*Integration audit: 2027-01-01*
