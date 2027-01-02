---
last_mapped_commit: b8811db42b13066a831991f71a5695b61939aec9
last_mapped_at: 2027-01-01
---
# Codebase Structure

**Analysis Date:** 2027-01-01

## Directory Layout

```
slicevcs/                          # repository root (git checkout, branch develop)
├── Cargo.toml                     # workspace: members = crates/slicevcs-cli; patch fuser from ../slicefs
├── Cargo.lock                     # pinned dependency lock (must stay unchanged unless intended)
├── rust-toolchain.toml            # Rust 1.100.0, rustfmt + clippy
├── README.md, AGENTS.md, CONTRIBUTING.md, LICENSE-MIT, LICENSE-APACHE
├── crates/
│   └── slicevcs-cli/              # the only workspace member: lib + bin crate "slicevcs"
│       ├── Cargo.toml
│       └── src/                   # all Rust source (see Directory Purposes)
├── docs/                          # architecture, PRD, roadmap, design notes, benchmarks
│   ├── architecture.md            # 4+1 architecture baseline (mixes current and target design)
│   ├── design/                    # one note per subsystem (mirror, pooling, refs, writable FUSE)
│   ├── benchmarks/                # committed benchmark JSON and markdown
│   └── releases/                  # release notes
├── experiments/
│   └── jj-backend/                # excluded from workspace; older duplicate of projection code
├── scripts/
│   ├── bootstrap.sh               # pinned source bootstrap and offline refusal checks
│   ├── init-gitflow.sh
│   ├── mirror-supervise.py        # Linux foreground supervisor for the two mirror workers
│   └── release/                   # package.py, verify-mounted.sh
├── tests/                         # shell fixtures; drive the built binary via $BIN
├── .github/
│   ├── workflows/                 # gitflow.yml, native-git-mirror.yml
│   └── ISSUE_TEMPLATE/
└── .planning/codebase/            # generated codebase maps (this document set)
```

Local tool output, not part of the project, and excluded from this map: `graphify-out/`, `.serena/`, `mempalace.yaml`. There is no tracked `.gitignore` in the working tree at analysis time (`.gitignore` not present at the root). Neither `.claude/skills/` nor `.agents/skills/` exists.

## Directory Purposes

**`crates/slicevcs-cli/src/`:**
- Purpose: every Rust module. `main.rs` is the binary root; `lib.rs` is the library root.
- Contains: storage adapter, pooling, projection (FUSE), Git bridge, mirror, ref publication, retention, and the protocol library modules.
- Key files: `main.rs`, `backend.rs`, `store_format.rs`, `native_git.rs`, `projection.rs`, `ref_publication.rs`.

**`crates/slicevcs-cli/src/native_git/`:**
- Purpose: submodules of `native_git.rs` (declared there with `mod` and `pub(crate) mod`).
- Contains: `worker.rs` (local mirror worker, 376 lines), `remote.rs` (scoped remote transport and worker, 762 lines), `gitignore.rs` (Git-ignore projection), `projection_policy.rs` (projection identity).

**`crates/slicevcs-cli/src/guarded_refs/`:**
- Purpose: submodule of `guarded_refs.rs`.
- Contains: `durable.rs` (checkpoint file persistence, `checkpoint.json` and `checkpoint.lock`).

**`docs/design/`:**
- Purpose: design contracts for each subsystem. Read these before changing behaviour that they describe.
- Key files: `native-git-mirror.md`, `local-mirror-worker.md`, `local-mirror-pack-pin.md`, `source-mirror-projection.md`, `scoped-git-remote-transport.md`, `trusted-local-pool.md`, `conditional-ref-publication.md`, `packed-tree-metadata.md`, `writable-projection-staging.md`, `writable-fuse-callbacks.md`, `writable-fuse-rename.md`, `signed-ref-advertisements.md`, `guarded-signed-ref-proposals.md`, `durable-signed-proposals.md`, `repository-authorization.md`.

**`tests/`:**
- Purpose: end-to-end fixtures that run the built binary on synthetic repositories.
- Contains: one script per feature, for example `git_native_mirror.sh`, `git_mirror_worker.sh`, `git_mirror_remote.sh`, `git_mirror_supervisor.sh`, `ref_publication.sh`, `multi_root_pool.sh`, `writable_projection.sh`, `fixed_revision_mount.sh`, `git_import_fixture.sh`.
- Invocation: scripts require the environment variables `BIN` (exact binary) and `WORKROOT` (scratch directory), and some also set `PACKED_TREES`. Example header from `tests/git_native_mirror.sh`: `: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"`. Run through `scripts/bootstrap.sh` or by hand. The exact invocation of each script was not verified for every file.

**`scripts/`:**
- Purpose: operator and CI tools. None of these are part of the Rust build.
- Key files: `bootstrap.sh` (verifies pinned sibling checkouts before fetching anything), `mirror-supervise.py` (spawns `slicevcs mirror worker` and `slicevcs mirror remote worker`).

**`experiments/jj-backend/`:**
- Purpose: historical experiment. Not built by the workspace (`Cargo.toml` `exclude`).
- Contains: its own `src/main.rs`, `src/projection.rs`, `src/projection_fuse.rs`, plus `smoke.sh` and `projection_smoke.sh`.
- Do not add new code here.

## Key File Locations

**Entry Points:**
- `crates/slicevcs-cli/src/main.rs`: binary `slicevcs`; `fn main` around line 608, `run_command` at line 143.
- `crates/slicevcs-cli/src/lib.rs`: library target; declares `authorization`, `signed_refs`, `guarded_refs` only.
- `scripts/mirror-supervise.py`: supervisor `main`.

**Configuration:**
- `Cargo.toml` (root): workspace members, `[patch.crates-io]` for `fuser` from `../slicefs/vendor/fuser`.
- `crates/slicevcs-cli/Cargo.toml`: dependencies, with path deps on `../../../jj/...` and `../../../slicefs/...`.
- `rust-toolchain.toml`: toolchain pin.
- Runtime state files inside a native repository (not in git): `.jj/repo/git-mirror-policy-v1.json`, `.jj/repo/git-mirror-outbox-v1.json`, `.jj/repo/git-mirror-remote-policy-v1.json`, `.jj/repo/git-mirror-remote-journal-v1.json`, `SLICEVCS_MIRROR_MAP_V1.json` in the mirror destination. Names verified in `native_git.rs:25-26`, `native_git.rs:760`, `native_git/remote.rs:6-7`.

**Core Logic:**
- `crates/slicevcs-cli/src/backend.rs`: `SliceBackend`, the jj `Backend` implementation.
- `crates/slicevcs-cli/src/store_format.rs`: format markers and validation.
- `crates/slicevcs-cli/src/packed_trees.rs`: binary packed tree index and data.
- `crates/slicevcs-cli/src/pool.rs`: shared chunk pool, leases and members.
- `crates/slicevcs-cli/src/pooled_overlay.rs`, `pooled_revision.rs`: pooled staging and immutable pooled views (unix only).
- `crates/slicevcs-cli/src/projection.rs`, `projection_fuse.rs`: working copy and FUSE mount.
- `crates/slicevcs-cli/src/ref_publication.rs`: conditional bookmark publication.
- `crates/slicevcs-cli/src/retention.rs`: read-only reachable-history inventory.
- `crates/slicevcs-cli/src/metadata_diff.rs`: JSONL metadata diff of two revisions.
- `crates/slicevcs-cli/src/git_source.rs`, `git_import.rs`, `gitlink_tree.rs`: Git import, verify and export.
- `crates/slicevcs-cli/src/native_git.rs`: mirror policy, map, outbox, observe, configure, sync, read-pinned.
- `crates/slicevcs-cli/src/native_git/worker.rs`: local mirror worker (`run_once`).
- `crates/slicevcs-cli/src/native_git/remote.rs`: scoped remote status, configure, outbox and worker.
- `crates/slicevcs-cli/src/native_git/gitignore.rs`: Git-ignore projection of committed rules.
- `crates/slicevcs-cli/src/native_git/projection_policy.rs`: projection identity.
- `crates/slicevcs-cli/src/pack_pin.rs`: hard-link pinning of source packs for a stage.
- `crates/slicevcs-cli/src/authorization.rs`, `signed_refs.rs`, `guarded_refs.rs`, `guarded_refs/durable.rs`: library-only protocol and policy.

**Testing:**
- Rust unit tests: `#[cfg(test)] mod tests` at the end of each module (for example `native_git.rs:948`, `native_git/remote.rs:741`, `native_git/projection_policy.rs:61`, `pack_pin.rs:195`, `backend.rs` tests, `pool.rs:245`, `store_format.rs:84`).
- Shell fixtures: `tests/*.sh`.

## Naming Conventions

**Files:**
- Rust modules use `snake_case.rs`. A module with submodules uses both `name.rs` and a `name/` directory (`native_git.rs` with `native_git/`, `guarded_refs.rs` with `guarded_refs/`).
- Shell tests use `snake_case.sh`, with a `git_mirror_*` prefix for mirror fixtures and `product_tranche*.sh` for product qualification.
- Design notes use `kebab-case.md` under `docs/design/`.
- Mirror state files use the versioned pattern `git-mirror-*-v1.json`, and the map uses `SLICEVCS_MIRROR_MAP_V1.json`. Pinned format constants are all-caps with a `_V1` or `-v1` suffix.

**Functions and types:**
- Functions and variables are `snake_case`. Types are `CamelCase`. Constants are `SCREAMING_SNAKE_CASE` (for example `MAX_STAGE_BYTES`, `WORKER_DIR`, `MAX_CAPTURE`).
- Command-line names are kebab-case, derived by clap from variants: `ProjectAdd` becomes `project-add`, `PublishRef` becomes `publish-ref`, and `mirror worker` is the nested `MirrorCommand::Worker`.
- Crate-visible helpers use `pub(crate)` (for example `native_git.rs` `pub(crate) fn status`).

**Formatting:**
- The code is dense, with several statements per line. Match this style in existing files. Rustfmt is installed per `rust-toolchain.toml`, but the source is not uniformly formatted. Confirm with the repository's CI before relying on `cargo fmt`.

## Where to Add New Code

**New CLI subcommand:**
- Add a variant to `enum Command` or `MirrorCommand` in `crates/slicevcs-cli/src/main.rs`, and a match arm in `run_command`. Put the logic in the domain module, not in `main.rs`.
- Add a matching shell fixture under `tests/` (named `<feature>.sh`) and wire it into the CI workflow paths if it touches the mirror.

**New storage or format behaviour:**
- Implementation: `crates/slicevcs-cli/src/backend.rs` or a new module declared in `main.rs` with `mod name;`. Format markers go in `store_format.rs` and must fail closed for unknown inputs.

**New projection or working-copy feature:**
- `crates/slicevcs-cli/src/projection.rs` (state and Working Copy trait) and `projection_fuse.rs` (FUSE callbacks). Add new FUSE operations behind the writable check that existing callbacks use.

**New mirror behaviour:**
- Policy and record changes: `crates/slicevcs-cli/src/native_git.rs`.
- Worker staging changes: `crates/slicevcs-cli/src/native_git/worker.rs`.
- Remote transport changes: `crates/slicevcs-cli/src/native_git/remote.rs`.
- Projection rules: `crates/slicevcs-cli/src/native_git/gitignore.rs` and `projection_policy.rs`. Changing these changes the projection identity and requires reconfiguration; see `docs/design/source-mirror-projection.md`.
- Update the path filter in `.github/workflows/native-git-mirror.yml` when you add a mirror module, so that CI runs for it.

**New protocol or authorization behaviour:**
- `crates/slicevcs-cli/src/authorization.rs`, `signed_refs.rs`, `guarded_refs.rs`. These are library-only, so add tests in their `#[cfg(test)]` modules and do not expect `main.rs` to pick them up. Expose a new public item from `lib.rs` only if it must be used outside the crate.

**Shared utilities:**
- Jujutsu-facing helpers that the mirror needs: `crates/slicevcs-cli/src/ref_publication.rs` (`check_name`, `check_request_id`) and `git_source.rs` (`isolated_git`, `Oid`). Reuse them rather than writing new copies.

**Scripts and operator tools:**
- Python or shell tools go in `scripts/`. `scripts/release/` is for packaging and mounted verification.

**Do not add new code to:**
- `experiments/jj-backend/`, which is excluded from the build and is a duplicate of the projection code.
- Generated or local tool directories: `graphify-out/`, `.serena/`.

## Special Directories

**`.planning/codebase/`:**
- Purpose: generated codebase analysis documents (this file and `ARCHITECTURE.md`, plus the other focus-area maps).
- Generated: Yes, by `/gsd-map-codebase`.
- Committed: Not determined from the tree. Check the repository policy before committing.

**`graphify-out/`:**
- Purpose: graphify knowledge-graph output.
- Generated: Yes. Local tool output, excluded from project structure.
- Committed: Not determined.

**`.serena/`:**
- Purpose: local tooling state. Untracked at analysis time (`git status` shows `?? .serena/`).
- Generated: Yes. Excluded from project structure.

**Ignored runtime state inside repositories:**
- Native repositories keep `.jj/` with `store`, `repo`, and mirror JSON files. The mirror destination is a bare Git repository with `SLICEVCS_MIRROR_MAP_V1.json`. Neither is part of this source tree.

---

*Structure analysis: 2027-01-01*
