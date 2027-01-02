---
last_mapped_commit: b8811db42b13066a831991f71a5695b61939aec9
last_mapped_at: 2027-01-01
---
<!-- refreshed: 2027-01-01 -->
# Architecture

**Analysis Date:** 2027-01-01

## System Overview

```text
┌──────────────────────────────────────────────────────────────────────────┐
│ CLI entry: `crates/slicevcs-cli/src/main.rs` (clap subcommands on jj-cli)│
│  run_command() dispatches init-slice, import-git, project-*, overlay-*,  │
│  mirror *, ref-state/publish-ref, retention-inventory, diff-revisions    │
└──────┬───────────────────┬─────────────────────┬──────────────┬──────────┘
       │                   │                     │              │
       ▼                   ▼                     ▼              ▼
┌─────────────┐   ┌────────────────────┐  ┌─────────────┐ ┌─────────────────┐
│ Git bridge  │   │ Projection (WC)    │  │ Pooled      │ │ Ref publication │
│ git_source, │   │ projection.rs,     │  │ pool.rs,    │ │ ref_publication │
│ git_import, │   │ projection_fuse.rs │  │ pooled_*.rs │ │ .rs             │
│ gitlink_tree│   │ (FUSE, unix)       │  │ (unix)      │ │                 │
└──────┬──────┘   └─────────┬──────────┘  └──────┬──────┘ └────────┬────────┘
       │                    │                    │                 │
       │   ┌────────────────┴────────────────────┘                 │
       ▼   ▼                                                       ▼
┌──────────────────────────────────────────────────────────────────────────┐
│ Storage adapter `backend.rs` (SliceBackend: jj `Backend` trait)          │
│  metadata: jj-simple-stores SimpleBackend  |  trees: packed_trees.rs      │
│  content : slicefs ChunkStore + SFM1 manifests (file reads/writes)       │
└──────┬───────────────────────────────────────────────────────┬───────────┘
       ▼                                                       ▼
┌──────────────────────────────┐           ┌──────────────────────────────┐
│ Store format markers         │           │ Trusted-local chunk pool     │
│ store_format.rs (v1,4,5,6)   │           │ pool.rs (lease lock, members)│
└──────────────────────────────┘           └──────────────────────────────┘

┌──────────────────────────────────────────────────────────────────────────┐
│ Git mirror subsystem `crates/slicevcs-cli/src/native_git.rs` + `native_git/`│
│  policy + map + outbox  →  worker.rs (local push stage) / remote.rs       │
│  pack_pin.rs pins source packs for the worker's read-only backend         │
│  scripts/mirror-supervise.py runs both workers as supervised children     │
└──────────────────────────────────────────────────────────────────────────┘

┌──────────────────────────────────────────────────────────────────────────┐
│ Protocol building blocks (library target only, `crates/slicevcs-cli/src/lib.rs`)│
│  signed_refs.rs (wire format + OpenSSH signatures)                       │
│  authorization.rs (policy rules)  →  guarded_refs.rs (+ guarded_refs/durable.rs) │
└──────────────────────────────────────────────────────────────────────────┘
```

## Pattern Overview

**Overall:** Single Rust workspace member (`crates/slicevcs-cli`) that is a thin SliceVCS layer on top of pinned Jujutsu (`jj-lib`, `jj-cli`) and SliceFS (`slicefs`, `chunk-store`, `slicefs-traits`). The binary is a Jujutsu "subcommand host": `main()` builds a `jj_cli` runner and registers a custom store backend, working-copy factories and extra subcommands.

**Key Characteristics:**
- Jujutsu owns VCS semantics (commits, operations, bookmarks, op heads). SliceVCS supplies a `Backend` (`backend.rs`), a `WorkingCopy` (`projection.rs`), and CLI subcommands (`main.rs`).
- Content bytes are immutable SliceFS chunks addressed by `ObjectKey`; metadata stays in `SimpleBackend` (interim, per `backend.rs` header comment). Packed tree storage is an optional format (`packed_trees.rs`).
- Concurrency control is file-lock based, not in-process: `pool.rs:76` (`lease`, `try_lock` / `try_lock_shared`), `pack_pin.rs` guard files, worker/remote scratch `active` directories, and `native_git.rs:156-168` (`lock`, `control_lock` with timeouts).
- Mirror state is JSON files under the native repo's `.jj/repo/` directory, written durably (`native_git.rs:145 durable_json`) and reconciled on restart (`native_git.rs:391 recover_pending`).
- Tests are shell fixtures in `tests/*.sh` driving the built binary (via a `BIN` env var), plus `#[cfg(test)]` modules in most source files (about 38 `#[cfg(test)]` occurrences).

## Layers

**CLI / command host:**
- Purpose: parse arguments, load the workspace, and dispatch to domain modules.
- Location: `crates/slicevcs-cli/src/main.rs`
- Contains: `enum Command` (line 28), `enum MirrorCommand` (line 113), `RemoteMirrorCommand`, `run_command` (line 143), `guard_native_maintenance` (line 587), `main` (line 608).
- Depends on: all bin modules, `jj_cli`, `jj_lib`.
- Used by: end users and every script in `tests/` and `scripts/`.

**Storage adapter:**
- Purpose: implement jj `Backend` over SliceFS content and SimpleBackend metadata.
- Location: `crates/slicevcs-cli/src/backend.rs` (struct at line 27, `impl Backend` at line 165), `packed_trees.rs`, `store_format.rs`, `gitlink_tree.rs`.
- Contains: `SliceBackend` with `init`, `init_with_pool`, `load`, `load_mirror_pinned`, `readonly` and pool guard fields.
- Depends on: `jj_simple_stores::simple_backend::SimpleBackend`, `chunk_store::ChunkStore`, `slicefs::content`.
- Used by: `main.rs` (registered near line 610 as `SliceBackend::NAME` = `slicevcs-content-v1`), projection, mirror worker, ref publication.

**Store format and pooling:**
- Purpose: detect and validate on-disk format, and share an immutable chunk pool between roots.
- Location: `crates/slicevcs-cli/src/store_format.rs` (formats at lines 6-9: version 1 simple, 4 packed, 5 pooled, 6 pooled-packed), `pool.rs`, `pooled_revision.rs`, `pooled_overlay.rs` (unix).
- Contains: `PoolMarker`, `Link`, `Admission { Exclusive, Immutable }` (`pool.rs:75`), overlay state (`pooled_overlay.rs:31`).
- Depends on: std `File::try_lock` / `try_lock_shared` (`pool.rs:76-85`); no external locking crate.
- Used by: `backend.rs`, `main.rs` pool and overlay commands.

**Projection (working copy and FUSE):**
- Purpose: present a selected immutable tree as files, with optional bounded whole-file staging.
- Location: `crates/slicevcs-cli/src/projection.rs` (`Projected` at line 80, `Projection` at line 374, `Factory` at line 276), `projection_fuse.rs` (`Fs` at line 31, `mount_mode` at line 396).
- Contains: persistent `projection.json` state (`projection.rs:40`), overlay roots, `FileEdit` enum (line 266).
- Depends on: `fuser` (vendored via path, see Constraints), `SliceBackend`.
- Used by: `main.rs` (`ProjectAdd`, `ProjectMount`, `MountRevision`) and the writable working-copy factory `projection::WRITABLE_NAME`.

**Git bridge (import/export):**
- Purpose: import a complete local SHA-1 Git mirror and verify or export the frozen imported history.
- Location: `git_source.rs` (`isolated_git` at line 9 removes all `GIT_*` env vars and sets `GIT_CONFIG_GLOBAL=/dev/null`), `git_import.rs`, `gitlink_tree.rs`.
- Used by: `main.rs` `ImportGit`, `VerifyGitImport`, `ExportGit`, and `native_git.rs` (`OriginalHistory`).

**Git mirror (outbound, local and scoped remote):**
- Purpose: project a configured published bookmark to a local bare Git repository, and optionally push it to one authorized remote ref.
- Location: `native_git.rs` (policy, map, outbox, observe, configure, sync), `native_git/worker.rs` (local worker), `native_git/remote.rs` (remote worker and transport), `native_git/gitignore.rs` and `native_git/projection_policy.rs` (projection identity), `pack_pin.rs`.
- Depends on: `backend.rs` (via `SliceBackend::load_mirror_pinned`), `ref_publication`, `git_source::isolated_git`, `git_import::OriginalHistory`.
- Used by: `main.rs` `Mirror` subcommands and `scripts/mirror-supervise.py` (which invokes `mirror worker` and `mirror remote worker`).

**Ref publication:**
- Purpose: conditional (compare-and-set) local bookmark advance keyed by operation and head.
- Location: `crates/slicevcs-cli/src/ref_publication.rs` (`state` at line 92, `publish` at line 153, `publish_overlay` at line 235).
- Depends on: `jj_lib::simple_op_heads_store::SimpleOpHeadsStore` (must be the concrete upstream store; enforced by `concrete_lock_store`, line 61).
- Used by: `main.rs` `RefState`, `PublishRef`, `OverlayPublish`, and the mirror `publish` path.

**Protocol and policy library (no CLI wiring):**
- Purpose: transport-neutral signed ref advertisements and authorization decisions, with durable checkpoints.
- Location: `crates/slicevcs-cli/src/lib.rs` (declares only `authorization`, `signed_refs`, `guarded_refs`), `signed_refs.rs` (domain strings at lines 10-11), `authorization.rs` (`PolicyStore` at line 182, `RwLock<State>`), `guarded_refs.rs` (`GuardedRef` at line 92, `Mutex<State>` at line 99), `guarded_refs/durable.rs` (`Checkpoint` at line 31).
- Used by: tests in the same files and the cross-process fixture under `tests/`; not reachable from `main.rs`.

## Data Flow

### Primary Request Path: local native commit to a mounted view

1. `main.rs` builds the jj runner, registers `SliceBackend::NAME` and the two projection working-copy factories (`main.rs` ~lines 608-615).
2. A command such as `project-add --writable` creates a workspace whose working copy is `projection::Projected` (`projection.rs:80`).
3. `project-mount` spawns a thread running `projection_fuse::mount_mode` (`main.rs` ~line 577), which serves inode lookups from `Projection` (`projection.rs:374`).
4. File reads resolve `TreeValue::File` through the tree and then `SliceFS` range reads (`projection.rs`, `backend.rs:165` onward).
5. Writable FUSE callbacks stage complete touched files as immutable overlay roots (`projection.rs:266 FileEdit`, `projection_fuse.rs` constants `MAX_EDIT` 64 MiB and `MAX_REQUEST` 8 MiB at lines 11-12).

### Mirror flow: publish to local Git (`mirror worker`)

1. `native_git::observe` (`native_git.rs` ~line 878 onward) reads the published bookmark through `published_target` and writes a coalesced intent to `git-mirror-outbox-v1.json` (`native_git.rs:760`).
2. `native_git/worker.rs:362 run_once` loads the intent. Blocked, synced, permanent and retry-wait states return early.
3. `worker.rs:257 attempt` reloads the policy and rechecks that the selected head is still current (no lock held across staging, by design per the comment at line 259).
4. It takes a private `Scratch` directory under the repo (`worker.rs:51-90`), initialises a stage bare repo (`init_stage`, line 153), and opens a pinned read-only backend via `SliceBackend::load_mirror_pinned`.
5. `PackPin::acquire` (`pack_pin.rs:159`) hard-links source pack files into a private `active/depot` under the source's pack root, guarded by a lock file, before any payload stream.
6. A `Converter` (`native_git.rs:548`) streams native content into Git objects through `git hash-object -w --stdin` (`native_git.rs:417`). Staged objects are installed with `install_objects` (`worker.rs:220`). The destination ref is then moved with `git update-ref --no-deref <ref> <new> <old>` (`worker.rs:337`), so Git rejects the update if the ref no longer holds the expected old value.
7. The mapping file `SLICEVCS_MIRROR_MAP_V1.json` records `pending` before update and `published` afterwards; `recover_pending` (`native_git.rs:391`) reconciles after a crash and refuses divergent refs.

### Mirror flow: scoped remote push (`mirror remote worker`)

1. `native_git/remote.rs` loads `git-mirror-remote-policy-v1.json` (the remote policy) and a journal `git-mirror-remote-journal-v1.json` with one active receipt and a capped list of uncertain retired receipts (`MAX_RETIRED` = 32, line 12).
2. `current` (`remote.rs:266`) checks the local and remote generations. `run_once` (`remote.rs:604`) acquires a per-binding `Scratch` (its own `Scratch` struct at line 376, distinct from the worker's).
3. The transport is a child Git process with a configured endpoint (`Endpoint` enum at line 37: `Https`, `Ssh`, `Local`). Output is capped at `MAX_CAPTURE` 64 KiB (line 11). `run_fenced` (line 522) re-checks liveness around the push, and `hook_verified` (line 586) checks the hook.
4. The journal holds an `active` receipt and `retired_uncertain` receipts (`remote.rs:330`), so an interrupted push is kept as uncertain state. The exact write order around the push was not traced in full.

### Supervision flow

`scripts/mirror-supervise.py` (`--repo` explicit, must contain `.jj`) launches two children with `start_new_session=True`: `slicevcs mirror worker` and `slicevcs mirror remote worker` (inside `main()` in `scripts/mirror-supervise.py`). It makes itself a child subreaper via `prctl(36)` (`become_subreaper`, `prctl` call at line 32), restarts failed children with exponential backoff capped at 30 s (`RESTART_MAX`), and on stop sends SIGTERM to each child group, then SIGKILL after `STOP_GRACE` and reaps adopted descendants.

### Ref publication flow

1. `ref-state` returns the bookmark target plus the operation head it was read under (`ref_publication.rs:92`).
2. `publish-ref` (`ref_publication.rs:153`) validates the name and request ID, checks `concrete_lock_store`, snapshots the operation under lock, releases the lock, stages immutable objects, then re-takes the lock to compare `expected_operation` and `expected_head`. A retry of an already-applied request is answered from a receipt (`retry_at_head`, line 112).

**State Management:**
- Jujutsu operation heads are the generation token (`ref_publication.rs:1-5` comment).
- Projection state is a persisted JSON file (`projection.rs:40`, `projection.rs:70 save_state`).
- Mirror state is JSON plus lock files under the native repo `.jj/repo/` (`native_git.rs:25-26`, `native_git.rs:145-168`).

## Key Abstractions

**`SliceBackend`:**
- Purpose: the only jj `Backend` implementation in this crate.
- Location: `crates/slicevcs-cli/src/backend.rs:27`.
- Pattern: composition. Holds `SimpleBackend` for metadata, `Arc<ChunkStore>`, optional `PackedTrees`, optional pool lease, read-only flag, and `_mirror_pin: Option<Arc<PackPin>>`. Drop order is documented in the struct comment ("Keep the lease after the chunk store").

**`Projection` and `Projected`:**
- Purpose: read-only projection of a tree root (`Projection`, `projection.rs:374`) and the persistent working-copy state around it (`Projected`, line 80).
- Pattern: `Projection` is shared with FUSE through `Arc`/`Mutex` state (`projection.rs:377`) and exposes `range`, `value`, `stage_at`, `rename_at`.

**`Policy`, `Map`, `Intent`, `Status` (mirror):**
- Purpose: versioned, `serde(deny_unknown_fields)` records for mirror configuration (`native_git.rs:61`), the bookmark-to-Git map (`native_git.rs:240`), the selected published intent (`native_git.rs:766`), and status output (`native_git.rs:113`).
- Pattern: each record has a `schema` field and `generation` counter; policy changes advance the generation so stale intents are never eligible (`Policy::advance`).

**`Projection` policy identity (`native_git/projection_policy.rs`):**
- `Projection` enum (line 12) with `Full` (default, `native_git.rs:79`) and Git-ignore mode. `fingerprint()` and `matches_recorded_id` bind a mirror to its projection identity; a mismatch yields state `needs_reconfigure`.

**`PackPin`:**
- Purpose: make a mirror worker's source pack files unlinkable for the duration of a stage.
- Location: `crates/slicevcs-cli/src/pack_pin.rs:12`. Drop removes only the owned `active` directory (`pack_pin.rs:13`).

**`PolicyStore` / `GuardedRef` (library only):**
- `authorization.rs:182` holds rules guarded by an `RwLock`; `guarded_refs.rs:92` wraps a signed-advertisement state machine with a `Mutex` checkpoint, and `durable.rs` persists it with `checkpoint.lock` (line 9).

## Entry Points

**`slicevcs` executable:**
- Location: `crates/slicevcs-cli/src/main.rs` (`fn main`, line ~608).
- Triggers: direct invocation; scripts `tests/*.sh` via `BIN`; `scripts/mirror-supervise.py` via `--binary`.
- Responsibilities: dispatch all subcommands listed in `enum Command` (line 28) and `MirrorCommand`.

**`slicevcs` library target:**
- Location: `crates/slicevcs-cli/src/lib.rs`.
- Triggers: `cargo test` of the library and any external consumer of the crate.
- Responsibilities: expose only `authorization`, `signed_refs` and `guarded_refs`. The CLI modules are not part of the library.

**Mirror supervisor:**
- Location: `scripts/mirror-supervise.py` (`main`).
- Triggers: explicit operator invocation (`--repo`, `--binary`, `--interval-ms`, `--timeout-secs`, `--max-stage-bytes`).

**CI mirror fixture:**
- Location: `.github/workflows/native-git-mirror.yml`. It runs on pull requests to `develop` with path filters covering the mirror modules, runs `scripts/bootstrap.sh --test`, builds with `cargo build --locked -p slicevcs`, then runs seven `tests/git_*.sh` fixtures with `PACKED_TREES` 0 and 1, followed by `git_mirror_network.sh` and `git_mirror_supervisor.sh`.

## Architectural Constraints

- **Threading:** Mostly synchronous with `futures::executor::block_on` inside FUSE callbacks (`projection_fuse.rs:71`, `:79`, `:135`, `:174`). The only explicit threads are one per mount (`main.rs` lines ~506, 519, 577). Async is used at the jj `Backend` boundary (`async_trait`). Tokio is not used.
- **Global state:** Only test-scoped `thread_local!` `FILE_READ_TRACE` (`backend.rs:18-22`, `cfg(test)`). Shared mutable state lives in instance-owned `Mutex`/`RwLock` values: `packed_trees.rs:63` (`Cache`), `projection_fuse.rs:31` (`Index`, `mutations`), `projection.rs:377`, `authorization.rs:183`, `guarded_refs.rs:99`. No `OnceLock` or `static mut` found.
- **Lib/bin split:** `main.rs` declares its own module tree and does not include `authorization`, `signed_refs` or `guarded_refs`. Those three are compiled only as the library target (`lib.rs`). `guarded_refs.rs` imports them via `crate::`. Editing the protocol modules does not rebuild the CLI modules, and vice versa.
- **Dependency pins and sibling checkouts:** `crates/slicevcs-cli/Cargo.toml` uses path dependencies on `../../../jj/...` and `../../../slicefs/...`, and root `Cargo.toml` patches `fuser` from `../slicefs/vendor/fuser`. Builds therefore require sibling checkouts of Jujutsu and SliceFS at pinned revisions (per `scripts/bootstrap.sh`, which verifies them). Confirm the layout before building.
- **Platform:** Projection, FUSE, pooled-overlay and pooled-revision modules are `cfg(unix)` in `main.rs`; `worker` and `remote` mirror subcommands are `cfg(target_os = "linux")`; `pack_pin.rs` has a non-Unix stub. The supervisor refuses non-Linux (`mirror-supervise.py`, `main`). Exact non-Unix build coverage was not verified.
- **Not a security boundary:** Docs state the pool and ref publication are trusted-local mechanisms (`docs/architecture.md`, `ref_publication.rs:7-9`). Treat the code's checks as fail-closed integrity checks, not authorization.
- **Store format is fail-closed:** `store_format.rs` and `pool.rs` reject unknown markers before opening chunk stores. Invalid states are refused, not repaired.

## Anti-Patterns

These are observed in the code. Each item lists the file reference and the alternative the code already uses elsewhere.

### Duplicated private helpers across mirror modules

**What happens:** `native_git/worker.rs:50` and `native_git/remote.rs:375` each define `private_dir`; `worker.rs:51` and `remote.rs:376` each define a `Scratch` struct (`remote.rs` also has its own `own_marker`); `worker.rs:5` and `remote.rs:9` both define `ACTIVE`, and `OWNER` is defined in `worker.rs:6`, `remote.rs:10` and `pack_pin.rs:7`.
**Why it's wrong:** Safety fixes such as mode `0o700` or lock release must be applied in several places, and the copies can drift.
**Do this instead:** Move shared scratch and lock logic into `native_git.rs` (where `lock_with_timeout` already lives, line 158) and import it from both `worker.rs` and `remote.rs`.

### Experimental duplicate of the projection stack

**What happens:** `experiments/jj-backend/` contains its own `projection.rs`, `projection_fuse.rs` and `main.rs` and is excluded from the workspace (`Cargo.toml` `exclude`).
**Why it's wrong:** Fixes made in `crates/slicevcs-cli/src/projection*.rs` do not reach the experiment, and the experiment can be mistaken for current code.
**Do this instead:** Change only `crates/slicevcs-cli/src/`. Treat `experiments/` as historical reference unless a task names it.

### Hard-wired CLI dispatch in one large function

**What happens:** `run_command` in `main.rs` (about 400 lines) interleaves dispatch, policy checks and output formatting.
**Why it's wrong:** New subcommands require editing one long `match`, and error mapping (`user_error`) is repeated.
**Do this instead:** Add a subcommand by adding a variant to `Command` or `MirrorCommand`, putting the logic in its domain module (for example `native_git.rs`), and calling it from a short arm, as the existing `Mirror` arms do.

## Error Handling

**Strategy:** Explicit `io::Error` with `InvalidData` or `Other` kinds, and typed failure classes in the mirror worker.

**Patterns:**
- `native_git/worker.rs:9` `FailureClass { Transient, Permanent, Superseded }` and `Problem` (line 10) decide whether an intent is retried, parked, or dropped. `record_failure` (line 346) persists the class into the outbox.
- `native_git.rs:38 invalid()` wraps refusal messages; state refusals (for example "local mirror diverged; no ref overwritten", `native_git.rs:400`) leave refs untouched.
- `remote.rs:560 permanent_reason` classifies transport output, and `remote.rs:354 outcome` reports states such as `busy` and `retry_wait`.
- CLI errors are mapped to `jj_cli::command_error::user_error` in `main.rs`.
- Partial output is suppressed: `RetentionInventory` emits no JSON if traversal fails (`main.rs` comment "No partial JSON is emitted on traversal failure").

## Cross-Cutting Concerns

**Logging:** Supervisor events are JSON lines on stderr (`emit` in `scripts/mirror-supervise.py`). CLI output is JSON on stdout for mirror and ref commands. No logging framework is used in Rust.

**Validation:** Policy and record validation in `Policy::validate` (`native_git.rs:82`), ref and request name checks (`ref_publication.rs:43`, `:54`), remote URL canonicalisation (`remote.rs:50`), and `deny_unknown_fields` on versioned JSON records.

**Authentication:** None in the CLI. Remote transport relies on the endpoint's own credentials, optionally through a configured credential helper (`RemoteMirrorCommand::Configure` in `main.rs`, and `Helper` in `native_git/remote.rs:17`). Signature verification for advertisements lives in `signed_refs.rs` (OpenSSH via `jj_lib::ssh_signing::SshBackend`), used only by the library target.

---

*Architecture analysis: 2027-01-01*
