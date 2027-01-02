# Phase 1: Contract - Research

**Researched:** 2027-01-01
**Domain:** Rust `jj` backend adapter, saved formats, hosted Linux test runs
**Confidence:** MEDIUM. Facts about the source are HIGH. No command was built or run, so every predicted behavior is `[ASSUMED]`.

Path shorthand: `sv/` means `crates/slicevcs-cli/src/`. `jj:` means a path in the pinned Jujutsu source.

<user_constraints>
## User Constraints (from CONTEXT.md)

### Locked Decisions

#### Test environment
- GitHub-hosted Ubuntu 24.04 machines are the approved isolated runner for all of v0.4.0 (user, 2027-01-01). Logs are public, so use synthetic data only. Run no heavy build on the Mac.

#### Conflicts in shared history
- Refuse both publishing and mirroring when the head, or any commit in its history, has an unresolved conflict stored in it, even if a later commit resolves it — **Reversibility:** costly — it is a published contract, and `publish-ref` becomes stricter than today (it checks only the target). The user moves the fix into the conflicted commit first. Phase 1 writes the rule; Phase 3 (MERG-08) implements it.

#### Workspace state format
- Write `projection.json` version 3 only while the workspace has an open conflict, and return to version 1 or 2 when the conflict is resolved or the merge is undone — **Reversibility:** costly — it is a saved format, and older SliceVCS versions refuse version 3. Phase 1 writes the rule; Phase 3 implements it.

#### Already decided by the user (earlier, "match Git")
- A divergent binary file (NUL byte on any side) is a conflict, through a patch to the pinned Jujutsu (Phase 3).
- Rename/delete and rename/rename are conflicts for unchanged content only; #100 tracks the rest.
- Local rewrites are allowed with a warning; publishing and mirroring are guarded; never force-push.
- Projected workspaces open conflicted commits and show markers, if the Linux runs show that this is practical. If not, return to the user.

#### Decided autonomously
- [Conflict rules] Q: "Which side is the user's own version of a binary file?" → Selected: "The first side of the conflict: the first parent in a merge, the destination in a rebase, as Git's 'ours'" — only text in the record until Phase 3
- [Conflict rules] Q: "Which merge settings are fixed?" → Selected: "merge.hunk-level=line and merge.same-change=accept, the defaults, which also match Git" — only text in the record until Phase 3
- [Linux runs] Q: "How are the four risky cases run?" → Selected: "Repeatable shell scripts under tests/, run by a hosted workflow, with results saved in the repository" — scripts can be changed or removed
- [Linux runs] Q: "How is the conflict marker question answered?" → Selected: "A throwaway prototype that is run on real FUSE but not merged into product code" — nothing depends on it
- [Hosted tests] Q: "What runs on a pull request?" → Selected: "The locked Rust test suite for any change under crates/, Cargo.toml, Cargo.lock, rust-toolchain.toml or scripts/bootstrap.sh" — one workflow file
- [Contract tests] Q: "Where is the boundary for the fake store?" → Selected: "A small crate-private content interface inside the backend; the in-memory fake exists only in test builds; one shared test suite runs on both" — private code, no stored data changes
- [Contract tests] Q: "Which reference gives the expected results?" → Selected: "Jujutsu's own SimpleBackend where identity can be compared, else fixed expected values" — test code only
- [Record] Q: "Where is the decision record?" → Selected: "docs/design/storage-and-vcs-contract.md, linked from docs/architecture.md" — one document
- [Record] Q: "How are migrations handled?" → Selected: "State today's rule: no automatic upgrade, unknown versions are refused unchanged, and every new version needs a written failure, migration and rollback rule first" — records existing behavior and project constraints

### Claude's Discretion
None listed in CONTEXT.md.

### Deferred Ideas (OUT OF SCOPE)
None. Discussion stayed within phase scope.

### Also from CONTEXT.md (specifics)
- "git behavior" is the user's standing answer for conflict, rename and protection questions.
- Run the four cases before writing the rules that depend on them.
- Repeat the five upstream merge cases from `.planning/research/SUMMARY.md` on `SliceBackend`.
- Phase boundary: no merge, rename, rewrite or mirror features. Record what must change and prove current behavior.
</user_constraints>

<phase_requirements>
## Phase Requirements

| ID | Description | Research Support |
|----|-------------|------------------|
| CONT-01 | A maintainer can read test results from real Linux runs for the risky cases: conflict in a projected workspace, overlay after a rewrite, mirror after undo, and interrupted rebase | "Four risky cases", "Conflict marker prototype" |
| CONT-02 | A contributor gets hosted Rust tests on every pull request that changes any file under `crates/` | "Hosted Rust tests" |
| CONT-03 | A contributor can read one decision record that defines revision, workspace, conflict, publication and durability rules, and what the file model cannot store (hard links, ACLs, full permissions, empty folders, non-UTF-8 names) | "Decision record" |
| CONT-04 | A contributor can run contract tests against both a fake content store and the pinned SliceFS, on store formats 1, 4, 5 and 6 | "Content seam" |
| CONT-05 | A user who opens an unknown or incompatible store gets a clear refusal, and the store is unchanged | "Refusal" |
| CONT-06 | A maintainer can look up the failure, migration and rollback rule for every store and workspace state format | "Saved formats" |
</phase_requirements>

## Summary

The phase needs no new crate and no stored data change. It needs one new test workflow, one small private trait in the backend, shell scripts for the Linux runs, refusal tests, and one document.

Three facts shape the plan. First, there is no local feedback: Linux code is built and tested only on hosted machines, and no pull request exists yet for `feature/6-contract` (as of research time). So the first task must create the test workflow and open a draft pull request. Second, the "five upstream merge cases" are the five command-line runs in the table in `.planning/research/SUMMARY.md` ("Verified by a run"). Repeat them as a shell script, not as Rust tests. Third, the content seam is small: only `read_file` and `write_file` use SliceFS content. Projection, retention and pool code can stay concrete.

**Primary recommendation:** Plan in this order: (1) Rust test workflow and draft PR, (2) Linux scripts and the marker prototype, together with the content seam and refusal tests, (3) the decision record, written after the run results are in.

## Project Constraints (from AGENTS.md)

The repository has no `CLAUDE.md`. `AGENTS.md` is the project instruction file.

- Use GitFlow. Branch from `develop` on a feature, fix, docs or experiment branch. Open pull requests to `develop`.
- Only release and hotfix branches target `main`.
- No direct commits, force pushes or deletion of protected branches.
- Do not bypass the GitFlow route check or product verification gates.
- Keep credentials, internal infrastructure logs and employer data out of the repository.
- Use an approved isolated runner for heavy builds and tests.

## Architectural Responsibility Map

| Capability | Primary Tier | Secondary Tier | Rationale |
|------------|-------------|----------------|-----------|
| Content read/write contract | Backend adapter (`sv/backend.rs`) | SliceFS content store | The trait sits between them |
| Format refusal | Saved-state readers | CLI error output | Each reader checks its own marker before use |
| Conflict markers in a projection | Projection (`sv/projection.rs`) | FUSE (`sv/projection_fuse.rs`) | Projection produces bytes and size; FUSE serves them |
| Linux runs and Rust tests | GitHub Actions | `tests/*.sh`, `cargo test` | Only approved runner |
| Rules and format table | `docs/design/` | `docs/architecture.md` link | One record |

## Standard Stack

No new dependency. Use what the repository pins.

| Item | Version | Source |
|------|---------|--------|
| Rust | `channel = "1.100.0"` | [VERIFIED: `rust-toolchain.toml:2`] |
| Jujutsu | `jj_pin=7c41378fabc3603d72c4b77fc3ab77cc0aab1412` (0.48.0) | [VERIFIED: `scripts/bootstrap.sh:46`] |
| SliceFS | `slicefs_pin=b09850e4621a3a94cf9fba5961dbd458a0e74359` | [VERIFIED: `scripts/bootstrap.sh:47`] |
| Test harness | Rust built-in tests, `tempfile`, `futures::executor::block_on` | [VERIFIED: `sv/backend.rs:234-267`] |
| Shell fixtures | Bash, with `BIN` and `WORKROOT` | [VERIFIED: `tests/writable_projection.sh`, first lines: `: "${BIN:?}" "${WORKROOT:?}"`] |

Runner OS packages (apt, not project dependencies): `libfuse3-dev pkg-config clang make openssh-server openssl` (as in the mirror workflow), `fuse3` for mounts, `strace` only for the optional kill test.

## Package Legitimacy Audit

Not applicable. The phase installs no npm, PyPI or crates packages.

## Architecture Patterns

### Data flow

```
push to draft PR -> develop
   |
   +--> rust-tests workflow --> bootstrap.sh --test --> unit tests
   |                                                   (contract suite: fake + SliceFS 1/4/5/6,
   |                                                    refusal tests)
   +--> linux-runs workflow --> build binary --> tests/contract_*.sh
                                   |                (four cases, five merges, on /dev/fuse)
                                   v
                          job log --> results file in docs/ --> decision record
experiment/* draft PR --> marker prototype on real FUSE --> yes/no --> (if no) ask the user
```

## Content seam (CONT-04)

### Every direct SliceFS touch today

| Where | What | Put behind the trait? |
|-------|------|----------------------|
| `sv/backend.rs:174-182` `read_file` | `content::Reader::open(&self.chunks, ...)` | Yes |
| `sv/backend.rs:142-164` `StreamReader` | `self.reader.read(&self.chunks, self.offset, n)`, 1 MiB cap, error on short read | Yes |
| `sv/backend.rs:183-197` `write_file` | `content::Stream`, `push`, `finish`, `chunks.sync()` | Yes |
| `sv/backend.rs:208,217` `read_tree`/`write_tree` | pass `&self.chunks` to packed trees | Remove the argument (see below) |
| `sv/backend.rs:46-134` constructors | `ChunkStore::open` / `read_only_dir` | Wrap the result |
| `sv/packed_trees.rs:96,100` | `read(&self,_chunks:&ChunkStore,..)`, `write(&self,_chunks:&ChunkStore,..)`: the argument is unused | Delete the argument and the test-only `ChunkStore` opens that feed it |
| `sv/projection.rs:444` `chunks()` | gets the concrete store from the backend | No. Keep concrete, now `Option` |
| `sv/projection.rs:458-503` | refresh on `chunk_store::Error::Missing`, `file_len`, `range` | No |
| `sv/retention.rs:105` and `:249-292` | walks chunk manifests | No |
| `sv/pool.rs` (`create`) | `ChunkStore::open` | No |

[VERIFIED: files and lines above]

Projection staging, ref publication, Git import and the mirror reach content only through `Store`/`Backend` calls. [VERIFIED: grep for `ChunkStore|content::(Stream|Reader)` over `sv/`]

Complete list of users of the backend field (search for `.chunks` over `crates/slicevcs-cli/src`): `backend.rs:154,179,181,190,192,195,208,217` plus the constructors, `projection.rs:446`, `retention.rs:105`. Other `.chunks` hits are the pool's path field.

### Smallest trait

```rust
// crate-private. Proposed, not compiled.
pub(crate) trait Content: Send + Sync {
    fn writer(&self) -> Box<dyn ContentWriter + '_>;
    fn reader(&self, key: [u8; 33]) -> io::Result<Box<dyn ContentReader>>;
    fn chunk_store(&self) -> Option<&ChunkStore> { None } // None only in the fake
}
pub(crate) trait ContentWriter: Send {
    fn push(&mut self, data: &[u8]) -> io::Result<()>;
    fn finish(self: Box<Self>) -> io::Result<[u8; 33]>; // durable when it returns
}
pub(crate) trait ContentReader: Send {
    fn len(&self) -> u64;
    fn read_at(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>>;
}
```

- Replace the field `chunks: Arc<ChunkStore>` with `content: Arc<dyn Content>`. If the concrete field stays, a fake-backed `SliceBackend` cannot be built.
- Keep field order. The source says "Keep the lease after the chunk store" (`sv/backend.rs:32`). Rust drops fields in order, so `content` stays before `pool_guard`. In `StreamReader`, the wrapped reader stays before `_pool_guard`.
- `StreamReader` keeps its pool, scratch and pin guards.
- Add a `#[cfg(test)]` constructor, for example `with_content(path, packed, content)`, that starts `SimpleBackend` and `PackedTrees` with the fake.
- Fake: a `Mutex<Vec<Arc<[u8]>>>`. The 33-byte key is the index of the first equal entry. No hash crate needed.

### What the shared suite checks

Run it through `&dyn Backend`: on the fake (plain and packed trees) and on real SliceFS (formats 1, 4, 5, 6). The fake has no pool. Formats 5 and 6 differ only in where chunks live and in the lease, so they are real-store runs. This reading of CONT-04 is `[ASSUMED]`.

- Round trip: empty file, 1 byte, just over 64 KiB (write loop), just over 1 MiB (read cap), a few MiB of non-compressible bytes.
- Same bytes give the same ID; different bytes give a different ID.
- Missing ID fails; wrong ID length gives `InvalidHashLength`.
- A reader still works after the backend is dropped.
- Keep each test file at 4 MiB or less and the suite to a few seconds: the mirror workflow runs the binary suite 40 times.
- Trees, symlinks and commits round trip.

### Real store only

Pool lease, read-only fronts, reopen with `SliceBackend::load`, packed arena corruption, projection refresh, retention walk, durability. `sv/backend.rs:234-267` already shows how to build a pooled packed backend in a unit test; copy that setup.

### Comparing with `SimpleBackend`

File IDs never match: SliceBackend requires 33 bytes (`sv/backend.rs:176`), SimpleBackend hashes content itself. Compare object IDs instead, by writing the same `Tree`, `Commit` or symlink value to both backends. Tree IDs match for packed and plain formats, because `sv/gitlink_tree.rs:27` is `TreeId::new(blake2b_hash(tree).to_vec())` and `jj: simple-stores/src/simple_backend.rs:286` is `TreeId::new(blake2b_hash(tree).to_vec())`. [VERIFIED: both lines]

### Not worth abstracting

The chunk-store refresh in projection, retention inventory, pool creation, mirror pinning, metadata storage (`SimpleBackend`), and any second production implementation.

## Four risky cases (CONT-01)

Rules for all scripts:
- Observe first. Record exit code and output of each step. Fail only on setup errors. A wrong prediction in an assertion costs a full hosted run.
- Set `JJ_CONFIG_DIR` and synthetic identity variables as `tests/writable_projection.sh` does.
- Replace the work directory with a placeholder before saving output. Keep host details out.
- `$S` is the built binary. All outcomes below are `[ASSUMED]` until run.

### (a) Conflict in a projected workspace

Source facts:
- `select()` refuses with `"unresolved root: projection supports resolved trees only"` (`sv/projection.rs:308-317`). `check_out` and `recover` both call it (`:332-350`).
- `jj` publishes the operation before it updates the working copy (`jj: cli/src/cli_util.rs:2041-2058`).
- So a command that makes `@` conflicted should publish, then fail, and leave `projection.json` at the old operation.

```bash
mkdir $W/repo; cd $W/repo; $S init-slice            # repeat with --packed-trees
printf 'base\n' > f.txt; $S commit -m base
BASE=$($S log -r '@-' --no-graph -T commit_id)
$S new $BASE; echo left  > f.txt; A=$($S log -r @ --no-graph -T commit_id)
$S new $BASE; echo right > f.txt; B=$($S log -r @ --no-graph -T commit_id)
$S project-add $W/proj --name writer --writable
cd $W/proj
$S new $A $B                                       # trigger 1
$S status; $S op log --ignore-working-copy; cat .jj/working_copy/projection.json
```

Trigger 2 (realistic): from `$W/repo`, rebase the writer's `@` onto a conflicting commit.

Escapes to try, each from a fresh copy of the setup:
1. `$S workspace update-stale` (expected to fail again)
2. `$S undo`
3. `$S undo --ignore-working-copy`, then `$S status`
4. `$S op restore <id before> --ignore-working-copy`, then `$S status`
5. `$S new $A --ignore-working-copy`, then `$S workspace update-stale`
6. From `$W/repo`: resolve or abandon the conflicted commit, then `update-stale` in `$W/proj`

Also record whether `project-read` and a writable mount still serve the old tree while `@` is conflicted.

### (b) Overlay after its base is rewritten or hidden

Source facts:
- `Overlay::open` takes the overlay lock, reads the marker, then opens the base commit (`sv/pooled_overlay.rs:76-89`). A base that is not reachable from current heads is refused with `"commit is not reachable from this repository's current published heads"` (`sv/pooled_revision.rs:89`).
- A bound publish takes `expected_operation` from the overlay (`sv/ref_publication.rs:248`). `check_expected` refuses any other current operation (`:141-142`, `"Stale publication operation; ..."`). So any later operation should block publish, even if the base is unchanged.
- Pooled stores only (formats 5 and 6). No mount is needed.

```bash
$S pool-init $W/pool; mkdir $W/repo; cd $W/repo; $S init-slice --pool $W/pool   # repeat with --packed-trees
printf 'base\n' > f.txt; $S commit -m base
BASE=$($S log -r '@-' --no-graph -T commit_id)
$S bookmark create keep -r $BASE
$S overlay-init $BASE $W/stage --bookmark keep
echo staged > $W/new.txt; $S overlay-put $W/stage f.txt $W/new.txt
$S overlay-read $W/stage f.txt
$S describe -r $BASE -m rewritten                  # variants: abandon; unrelated commit; undo
$S overlay-read $W/stage f.txt
$S overlay-publish $W/stage --message m --request-id r1
find $W/stage/records -type f                      # staged bytes should still be on disk
```

Escapes to try: `bookmark create hold -r $BASE`, then `overlay-read`; `op restore`; publish after each. There is no command that lists staged paths; record that.

### (c) Mirror after undo

Source facts: sync refuses with `"Git ref would need a rewrite; disable or reconfigure explicitly"` (`sv/native_git.rs:728`). The worker reports `"Git ref would need a rewrite; no update allowed"` (`sv/native_git/worker.rs:300`).

```bash
$S init-slice; echo a > f; $S commit -m a; A=$($S log -r '@-' --no-graph -T commit_id)
$S bookmark create main -r $A
$S mirror configure $W/mirror.git --bookmark main --mode full
$S mirror enable; $S mirror sync
echo b > f; $S commit -m b; $S bookmark set main -r '@-'; $S mirror sync
git --git-dir=$W/mirror.git rev-parse main
$S undo; $S bookmark list; $S mirror status; $S mirror sync; $S mirror worker --once
git --git-dir=$W/mirror.git rev-parse main         # should not move
$S redo; $S mirror sync
```

Escapes to try: `redo`; disable and configure a new destination. Also record `mirror outbox` and the map file `SLICEVCS_MIRROR_MAP_V1.json`.

### (d) Interrupted rebase

**Deterministic method (use this):** `--ignore-working-copy` publishes the operation and skips the working-copy update. This is the on-disk state of a kill between the two.

```bash
mkdir $W/repo; cd $W/repo; $S init-slice
printf 'base\n' > base.txt; $S commit -m base
BASE=$($S log -r '@-' --no-graph -T commit_id)
$S new $BASE; echo a > a.txt; A=$($S log -r @ --no-graph -T commit_id)
$S new $BASE; echo b > b.txt; B=$($S log -r @ --no-graph -T commit_id)
$S new $B; echo c > c.txt; $S status               # clean, @ is a child of B
before=$($S op log --no-graph -n1 -T id)
$S rebase -s $B -d $A --ignore-working-copy
$S status                                          # expect "stale"
$S workspace update-stale
$S op log; ls .jj/repo/op_heads/heads
$S log -r $B; $S log -r 'divergent()'; $S file list -r @
```

Run it in an on-disk workspace and in a writable projection (also with a staged edit present; record whether the edit survives). Case (a) is a second deterministic failure after publication.

**Optional real process death, a different window (during publication):** the op head store writes the new head file and then removes the old one (`jj: simple-stores/src/simple_op_heads_store.rs:117-138`). This kills between the two:

```bash
old=$(ls .jj/repo/op_heads/heads | grep -v '^lock$')
strace -f -o $W/trace -P "$(realpath .jj/repo/op_heads/heads)/$old" \
  -e trace=unlink,unlinkat -e inject=unlink,unlinkat:signal=KILL $S rebase -s $B -d $A
```

For a real kill after publication and before the working-copy update, use the same command in the on-disk workspace with `-P "$(realpath c.txt)"`, after a rebase target that changes or removes that file, so the checkout must remove it (`jj: local-working-copy/src/local_working_copy.rs:754-756`). `[ASSUMED]`: strace works on the runner and the path matches what `jj` passes. If it does not, keep the deterministic method. Expected result: two op heads; `ref-state` refuses (`sv/ref_publication.rs:75`); a normal `jj` command merges them. The full kill-point matrix belongs to Phase 4 (`.planning/research/PITFALLS.md`, Pitfall 14).

### Five upstream merge cases

Shell script on `init-slice` stores, all four formats (`--packed-trees`, `--pool`, both). This also shows that `jj` commands work on each format. Expected values are the upstream results in `SUMMARY.md`:

| Case | Upstream result |
|---|---|
| Both sides edit separate parts of a binary file with NUL bytes | No conflict; both edits |
| A renames `x` to `y`, B deletes `x` | No conflict; `y` stays |
| A renames `x` to `y`, B renames `x` to `z` | No conflict; both exist |
| A renames `x` to `y`, B edits `x` | Conflict |
| `describe` on a bookmarked commit, no remotes | Rewritten, no refusal; bookmark moves |

Check with `log -r @ --no-graph -T 'if(conflict,"conflict","clean")'`, `file list -r @`, `file show`. Keep files small. Phase 3 changes several of these on purpose.

## Conflict marker prototype

### Jujutsu functions

| Function | Location |
|---|---|
| `materialize_tree_value(store, path, value, labels)` returns `MaterializedTreeValue::FileConflict` | `jj: core/src/conflicts.rs:208-220` |
| `choose_materialized_conflict_marker_len(contents)` | `:420-433` |
| `materialize_merge_result_to_bytes(contents, labels, options)` | `:476-501` |
| `ConflictMaterializeOptions {marker_style, marker_len, merge}` | `:327-331` |
| `update_from_content(file_ids, store, path, content, marker_len)` (parse back) | `:1057` |
| `MergedTree::labels()`, `path_value()`, `entries()` | `jj: core/src/merged_tree.rs:122,235,283` |

The on-disk working copy uses these at `jj: local-working-copy/src/local_working_copy.rs:2565-2585`. Copy that sequence.

### What the projection lacks

- `mount-revision` refuses conflicts: `"Unresolved conflict tree cannot be projected"` (`sv/main.rs:499-501`).
- `value()` wraps one `TreeId` and returns `"conflicted entry"` (`sv/projection.rs:438-443`).
- `attr()` takes size from `view.file_len` (`sv/projection_fuse.rs:78`); reads use `view.range`; `list()` reads one tree object.

### Smallest throwaway prototype

Change only `mount-revision`: the fixed view holds a `MergedTree`. For a conflicted file, materialize into memory, cache by path, report the buffer length as size, and serve reads from the buffer. List folders from `MergedTree::entries()`. A fixed mount has one root, so path is enough as the inode key here. The product (Phase 3) must key on the tree terms and labels, and must materialize already at `getattr` to know the size.

### How to run it without product code

Cut an `experiment/conflict-markers` branch from the feature branch after the workflows exist, and open a draft PR to `develop`, closed without merge. Give the branch its own job that builds, mounts and runs the check. Copy the FUSE steps from the release qualification workflow on `hotfix/v0.3.1` (`fuse3` install, Docker stop, `/dev/fuse` check). The GitFlow check allows `experiment/`. Only the results and the commit SHA go into the feature branch. It needs `fuse3` on the runner (the mirror workflow's apt list does not have it). It edits `main.rs`, so the mirror workflow also runs. Opening a PR is a visible action; the plan should name it.

### Yes/no criteria (set before the run)

1. `stat` size equals the number of bytes read; a partial read at an offset matches.
2. The mounted text is byte-equal to what an on-disk `init-slice` workspace writes for the same conflicted commit (free reference).
3. `cat`, `grep` and `sha256sum` work.
4. Reported separately: can edited text be parsed back with `update_from_content` into a resolved file?

Record these points too: size needs all conflict terms in memory; the bytes depend on the marker style setting, so a projection must fix the style.

## Hosted Rust tests (CONT-02)

The only PR test workflow today runs for a fixed path list (`.github/workflows/native-git-mirror.yml:2-28`). That list has no `projection.rs`, `projection_fuse.rs`, `ref_publication.rs`, `pooled_overlay.rs` or `store_format.rs`. [VERIFIED: same lines]

Add `.github/workflows/rust-tests.yml`:

```yaml
name: Rust tests
on:
  pull_request:            # no branch filter: "every pull request"
    paths: ['crates/**', 'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml',
            'scripts/bootstrap.sh', '.github/workflows/rust-tests.yml']
permissions:
  contents: read
concurrency:
  group: rust-tests-${{ github.event.pull_request.number }}
  cancel-in-progress: true
jobs:
  test:
    runs-on: ubuntu-24.04
    timeout-minutes: 45
    env: { CARGO_BUILD_JOBS: '2', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_PROFILE_TEST_DEBUG: '0' }
    steps:
      - uses: actions/checkout@v4
        with: { path: slicevcs, persist-credentials: false }   # bootstrap puts jj and slicefs beside it
      - run: sudo apt-get update && sudo apt-get install -y --no-install-recommends libfuse3-dev pkg-config clang make openssh-server openssl
      - run: bash scripts/bootstrap.sh --test                  # cargo test --locked -p slicevcs
        working-directory: slicevcs
```

- Threads: default. The `#91` fix (commit `3598e90`) is in this branch, so the `RUST_TEST_THREADS: '1'` used by the release workflow on the hotfix branch is not needed.
- Caching: none today. Do not add it; the release build was reported at about 4 minutes.
- Overlap: when mirror paths change, the suite also runs inside the mirror workflow (which repeats it 30 times with 8 threads and 10 times with 1). Leave that workflow alone.
- Do not add `fmt` or `clippy` gates.
- `[ASSUMED]`: a path-filtered workflow should not be made a required check, because skipped runs stay pending.

The Linux runs need a second workflow (path filter `tests/contract_*.sh` and the workflow file) with `fuse3`, `/dev/fuse`, a built binary, and results printed to the log.

## Refusal (CONT-05)

### Already tested

- `sv/store_format.rs` unit tests (from line 92): marker, components, symlinks, unknown markers.
- `tests/format_guard.sh`: missing and `future-format` marker through the CLI; checks only the marker file, on a format 1 store. No PR workflow runs it.
- `sv/projection.rs:511-527`: unit level. Version 1 with an overlay and version 3 are refused; version 2 is accepted.
- `sv/pool.rs:493-517`: missing engine lock, link copied to another store, local chunk folder, removed member entry, symlinks.
- `sv/packed_trees.rs:138-221`: partial index record, record with a wrong checksum, truncated data.
- `sv/gitlink_tree.rs:195-235`: bad binary encodings and a changed last byte.
- `sv/guarded_refs/durable.rs:327-330`: a checkpoint file that is not JSON.
- `sv/signed_refs.rs:455-457`: wrong wire domain.

### Gaps

Evidence: a search of `tests/` and the crate for `version` and `schema` values finds one test that sets an unknown version (`sv/projection.rs:524`). The test modules listed above set no unknown pool version and no unknown arena or tree magic. For the mirror and import files, only the same search was done, so "no test" there is `[ASSUMED]` for refusals caused by other changes.

| Input | Message | Priority |
|---|---|---|
| Pool marker `version` 2 | `unsupported pool marker` | Required |
| Pool link `version` 2; member entry with different content | `invalid or relocated pool member`, `repository member binding mismatch` | Required |
| Marker on formats 4, 5, 6, whole-store proof | `unsupported SliceVCS store format; ...` | Required |
| Wrong tree arena magic | `unknown tree arena file format` | Required |
| `store/type` unknown | Jujutsu's own error `[ASSUMED]` | Required |
| `projection.json` version 3 through the CLI, with unchanged-store proof | `invalid projection state` | Required (unit level exists) |
| `projection.json` unknown field, mode mismatch | parse error, `projection mode/state version mismatch` | Required |
| `overlay.json` version 2 | `invalid or relocated overlay` | Required |
| Mirror policy, map, outbox, remote policy, journal, worker owner, pin owner | see "Saved formats" | Unit test each |
| Import manifest `schema` 2, unknown extended tree magic, checkpoint version | see "Saved formats" | Unit test each |

### Proof that the store is unchanged

"Unchanged" means the same entry types, modes, link targets, file hashes and empty folders in `store/` and in the pool folder.

```bash
manifest() { (cd "$1" && find . -printf '%y %m %p %l\n' | LC_ALL=C sort &&
  find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum); }
manifest "$STORE" > before
if "$BIN" log --ignore-working-copy > out 2>&1; then exit 1; fi
grep -q 'unsupported SliceVCS store format' out
manifest "$STORE" | cmp - before
```

- Run one good command first, so lock files already exist.
- `jj` may write files elsewhere under `.jj` before the backend loads `[ASSUMED]`. Report them separately.
- Order in code: marker, then pool binding, then tree arena, then `ChunkStore::open` (`sv/backend.rs:81-87`: "Validate without opening or creating anything in an incompatible store.").
- The pool lease is taken before the registry check (`sv/pool.rs:166-200`) and before the tree arena check. Taking it opens an existing file.
- Mirror commands may create a policy lock file before they refuse.

## Saved formats (CONT-06)

All rows are `[VERIFIED: path and line in the row, read this session]` except cells marked `[ASSUMED]` and rows without a line number, which are from search results.

| Format and path | Version | Writer / reader | Unknown today |
|---|---|---|---|
| `store/slicevcs-format` | exact bytes: `version=1`, `4`, `5`, `6` (`sv/store_format.rs:6-9`) | `publish_mode` / `validate_mode` | `missing SliceVCS format marker`; `unsupported SliceVCS store format; refusing implicit migration` |
| `store/type` | `"slicevcs-content-v1"` (`sv/backend.rs:44`) | `jj` | Jujutsu error `[ASSUMED]` |
| `.jj/working_copy/type` | `"slice-projected-readonly-v1"`, `"slice-projected-writable-v1"` (`sv/projection.rs:27-28`) | `jj` | Jujutsu error `[ASSUMED]` |
| `.jj/working_copy/projection.json` | `version`, accepts `1 \| 2` (`sv/projection.rs:54`) | `save_state` / `read_state` | `invalid projection state`; over 65536 bytes refused; unknown fields refused |
| `store/slicevcs-pool-link` and `<pool>/members/<repo_id>` | `version!=1` refused (`sv/pool.rs:170`) | pool attach / `load_mode` | `invalid or relocated pool member` |
| `<pool>/slicevcs-pool` | `m.version!=1 \|\| m.domain!="trusted-local"` (`sv/pool.rs:68`) | pool create / `read_pool` | `unsupported pool marker` |
| Chunk store | manifest magic `b"SFM1"` (`slicefs: crates/chunk-store/src/file.rs:61`) | SliceFS | No store-level version check found `[ASSUMED]`; the SliceVCS marker names `slicefs-sfm1` |
| `store/packed-tree-index`, `packed-tree-data` | `SVCS-TREE-ARENA-INDEX-V2\n`, `SVCS-TREE-ARENA-DATA-V2\n` (`sv/packed_trees.rs:8-9`) | `PackedTrees` | `unknown tree arena file format` |
| Extended trees in `store/trees/` | `\xffSLICE-GITLINK-TREE-V1\n`, `\xffSLICE-PACKED-BINARY-TREE-V1\n` (`sv/gitlink_tree.rs:9-10`) | `gitlink_tree` | `unknown extended tree format`; a first byte other than `0xff` falls to `SimpleBackend` (`:165`) |
| Commits, trees, symlinks, conflicts, op store, op heads, index | upstream | pinned Jujutsu | No SliceVCS version |
| `<overlay>/overlay.json` | `version!=1` refused (`sv/pooled_overlay.rs:26`) | overlay init / `read_marker` | `invalid or relocated overlay`; unknown fields refused |
| `<overlay>/records/**/entry` | 2-byte header, no version | `pooled_overlay` | `invalid overlay record header` |
| Mirror projection identity: `projection`, `projection_id` in policy, map, outbox | tag `mode`: `full`, `gitignore`, `source`; fingerprint over `SliceVCS Git projection\0` plus `full-v1\0`, `gitignore-v1\0` or `source-v1\0` (`sv/native_git/projection_policy.rs:8-45`) | `Projection` | Unknown `mode` fails to parse; an unknown field next to `full` or `gitignore` is ignored (Plan 05 tests it); ID mismatch refused by the map; `source` is retired and inert |
| Publication receipt (operation attribute) | name `"slicevcs.ref-publication.v1"` (`sv/ref_publication.rs:14`) | publish / replay check | A different name is simply not read; unknown fields accepted (`:16-23`) |
| `git-mirror-policy-v1.json` | `self.schema != 1` (`sv/native_git.rs:84`) | `Policy` | `invalid mirror policy`; unknown fields refused |
| `<destination>/SLICEVCS_MIRROR_MAP_V1.json` | `self.schema!=1` (`sv/native_git.rs:267`) | `Map` | `mirror belongs to another native root/bookmark, projection or format` |
| `git-mirror-outbox-v1.json` | `self.schema!=1` (`sv/native_git.rs:784`) | `Intent` | `invalid mirror outbox record` |
| `git-mirror-remote-policy-v1.json` | `p.schema!=1` (`sv/native_git/remote.rs:212`) | `RemotePolicy` | `invalid remote mirror policy` |
| `git-mirror-remote-journal-v1.json` | `j.schema!=1` (`sv/native_git/remote.rs:334`) | `Journal` | `invalid remote receipt journal` |
| `git-mirror-worker-v1/owner.json`, `git-mirror-remote-worker-v1/owner.json` | worker: `{"schema":1,"owner":owner}` (`sv/native_git/worker.rs:43`) | workers | `unknown worker scratch; never adopt or remove` (remote scratch message not checked) |
| `.slicevcs-mirror-pack-pin-v1/owner.json` | `Owner{schema,...}` must equal expected (`sv/pack_pin.rs:84`) | pack pin | `pin scratch belongs to a different source depot` |
| `store/git-import-v1/manifest.json` (plus `metadata.bin`, `INCOMPLETE`) | `manifest.schema!=1` (`sv/git_import.rs:257`) | import / verify | `unknown import manifest version`; unknown fields accepted |
| `checkpoint.json` | `version`, compared with expected (`sv/guarded_refs/durable.rs:129`) | library only | `Rejected`; unknown fields refused |
| Signed advertisement wire bytes | `b"SliceVCS/ref-advertisement/v1\0"`, `v2` (`sv/signed_refs.rs:10-11`) | library only | `Error::InvalidEncoding` |

Outputs, not saved state: diff format `slicevcs-metadata-diff-v1`, inventory format `slicevcs-retention-inventory-v1`.

### Rule text to propose in the record

The user fixed the general rule (no automatic upgrade; refuse unchanged; new version needs a written rule). Per group, the following is a proposal `[ASSUMED]`:

| Group | Failure | Migration | Rollback |
|---|---|---|---|
| Store markers, pool, tree arena, extended trees, chunk format | Refuse, change nothing | None exists. Do not invent one | Use the SliceVCS version that wrote the store. Never edit markers |
| `projection.json` | Refuse | None | Version 3 (Phase 3): resolve or undo the conflict with the new version first |
| Overlay | Refuse; staged bytes stay in `records/` | None | Use the writing version |
| Mirror policy, map, outbox, remote journal, scratch | Refuse; never adopt or delete unknown data | None | Writing version, or configure a new destination |
| Publication receipt | Ignored if unknown | A `v2` name must also still read `v1` | Older versions do not see newer receipts, so replay detection is lost. State this |

## Decision record (CONT-03)

File: `docs/design/storage-and-vcs-contract.md` (the name in CONTEXT; `research/ARCHITECTURE.md` uses another name). Link it from `docs/architecture.md`, near line 165, which already promises this contract under #6.

Link to existing text; do not copy it:

| Topic | Already stated in | Record adds |
|---|---|---|
| Identity, formats, adapter boundary | `docs/architecture.md` (context decisions; "Storage schema and identities"; fail-closed markers, line 64) | Format table and rules |
| Revision | `docs/architecture.md:12`; `docs/prd.md` FR-01 | Rewrites keep old commits by ID |
| Workspace | `docs/design/writable-projection-staging.md` (its line 68-69: a crash between operation and state publication "is an unresolved recovery case") | v3 rule; Linux result for case (d) |
| Publication | `docs/design/conditional-ref-publication.md`, `trusted-local-pool.md` | Conflicted-history refusal (Phase 3) |
| Durability | `docs/prd.md` section 4 ("Process-exit tests are not power-loss ... guarantees"); `architecture.md:64` | Content is synced before its ID is returned (`sv/backend.rs:193-195`) |
| Mirror | `docs/design/native-git-mirror.md` | Never force; case (c) result |
| Retention | `docs/design/history-retention-inventory.md` | GC and `op abandon` stay blocked (`sv/main.rs:590-604`) |
| Migration | `docs/prd.md` section 4 ("No implicit upgrade or data deletion") | Per-format table |
| File model limits | `.planning/REQUIREMENTS.md` "Out of Scope" | Hard links #96, ACLs and xattrs #97, full permissions #95 (only the executable bit is kept), empty folders #98, non-UTF-8 names #99 |

Also required: user's side of a binary conflict, fixed merge settings, and what the NUL check (binaries without NUL) and exact-content rename detection (edited renames) do not catch. Write only decisions locked in CONTEXT as decided. Other items in `SUMMARY.md` "Decisions for the User" belong to later phases.

## Don't Hand-Roll

| Problem | Don't build | Use instead |
|---|---|---|
| Conflict marker text | Own marker writer or parser | `materialize_merge_result_to_bytes`, `update_from_content` |
| Content chunking, hashing | Anything new | SliceFS behind the trait |
| Reference results | Jujutsu `testutils` crate (turns on the Git backend and changes `Cargo.lock`) | `SimpleBackend` |
| Fault injection | Test hooks in product code | `--ignore-working-copy`; optional `strace` |
| Interrupted-operation recovery | A rebase state file | `op log`, `workspace update-stale`, `undo`, `op restore` |

## Code Examples

The examples are in their topic sections. All are proposals that have not been run.

- Content trait: "Content seam", "Smallest trait"
- Script command sequences: "Four risky cases"
- Test workflow YAML: "Hosted Rust tests"
- Unchanged-store proof: "Refusal", "Proof that the store is unchanged"

## Common Pitfalls

1. **Green for the wrong reason.** `init-slice` uses the on-disk working copy, which writes conflicts to files. Only `project-add` workspaces show the projection refusal.
2. **Lease released early.** Reordering backend fields can drop the pool lease before the chunk store. Keep the existing readonly-pool test passing.
3. **Fake that is not used.** If the backend still holds a concrete `ChunkStore`, the "fake" run silently uses the real one.
4. **Stale expectations.** `snapshot` in a projection moves the staged overlay into a new operation, so `status` is not read-only there. Use `project-overlay-status`.
5. **Auto-snapshot in scripts.** `log -r @` records file edits; `--ignore-working-copy` does not. Choose on purpose.
6. **New files over 1 MiB stay untracked** in on-disk workspaces (`SUMMARY.md`). Keep fixtures small.
7. **Slow loop.** Edits to `backend.rs`, `pool.rs`, `main.rs` or `Cargo.lock` also start the mirror workflow (45 minute limit). Batch pushes.
8. **Public logs.** Synthetic data only. No host paths or names in saved results.
9. **Merge conflict in the PR** stops `pull_request` runs entirely [CITED: docs.github.com, events that trigger workflows].

## Validation Architecture

### Test framework

| Property | Value |
|---|---|
| Framework | Rust built-in tests (unit tests at module end; the crate is mainly a binary, `sv/lib.rs` exports only three modules) and Bash fixtures |
| Config | `rust-toolchain.toml`; no test config file |
| Local quick check | `bash -n tests/contract_*.sh` only. Nothing is built on the Mac |
| Quick command (hosted) | `cargo test --locked -p slicevcs --bin slicevcs <filter>` |
| Full suite (hosted) | `bash scripts/bootstrap.sh --test`, then the contract scripts |

Verification runs only on hosted machines. Each round is push, wait, read the log (about 4 minutes of build was reported for a release build; other times are unknown). Plan for this:
- Create the workflow and draft PR first. `workflow_dispatch` cannot help: it works only when the workflow file is on the default branch [CITED: docs.github.com], which is `main`.
- Put compile-risk work (the trait refactor) in its own push.
- Make scripts print everything needed, so one run answers all questions.

### Requirements to tests

| Req | Behavior | Type | Command | Exists? |
|---|---|---|---|---|
| CONT-01 | Four cases and five merges | Shell on Linux/FUSE | `bash tests/contract_<case>.sh` | No |
| CONT-02 | PR under `crates/` runs tests | Workflow | `gh pr checks` on the draft PR | No |
| CONT-03 | Record exists and covers topics | Review | manual checklist; link check by reading | No |
| CONT-04 | Shared suite, fake and 1/4/5/6 | Unit | `cargo test --locked -p slicevcs --bin slicevcs content_contract` | No |
| CONT-05 | Refuse, store unchanged | Unit and shell | `cargo test ... refus`; `bash tests/contract_refusal.sh` | Partial (`format_guard.sh`) |
| CONT-06 | Rule for each format | Review | compare record table with "Saved formats" | No |

### Sampling rate
- Per task: `bash -n` for scripts; push when Rust changes form a compilable unit.
- Per wave: hosted Rust tests green; contract scripts green.
- Phase gate: all PR checks green on the final commit, results file matches that run.

### Wave 0 gaps
- [ ] `.github/workflows/rust-tests.yml` and a draft PR
- [ ] Workflow for the Linux scripts
- [ ] `tests/contract_*.sh`
- [ ] Contract suite module and fake (test builds only)

## Environment Availability

| Dependency | Available | Notes |
|---|---|---|
| Hosted Ubuntu 24.04 | Yes (approved) | All builds and tests |
| Rust 1.100.0 | Installed by rustup from `rust-toolchain.toml` `[ASSUMED]` | |
| Real FUSE on the runner | Reported working by the release qualification workflow (`hotfix/v0.3.1`); its first run passed the Rust tests. Logs not read here | Not on this branch yet |
| `/usr/bin/ssh-keygen` | Needed by signing tests (`sv/signed_refs.rs:523`) | Present in the existing hosted job `[ASSUMED]` |
| `strace` | Install by apt `[ASSUMED]` | Optional; fallback is the deterministic method |
| Local Mac build | Not allowed | |

## Security Domain

| ASVS category | Applies | Control |
|---|---|---|
| V2 Authentication, V3 Session | No | No users or sessions in this phase |
| V4 Access Control | No new control | Trusted local pool only |
| V5 Input Validation | Yes | Strict parsing of saved state: size limits, version checks, `deny_unknown_fields`, symlink checks |
| V6 Cryptography | No new use | Existing hashes; do not hand-roll |

| Threat | STRIDE | Mitigation |
|---|---|---|
| PR code in CI gets a write token | Elevation | `permissions: contents: read`, `persist-credentials: false`, no secrets |
| Secrets or host details in public logs and results | Information disclosure | Synthetic data; replace paths |
| Damaged or foreign state is adopted | Tampering | Refusal tests with manifest proof |

## Assumptions Log

| # | Claim | Risk if wrong |
|---|---|---|
| A1 | All command outcomes and escapes in cases (a) to (d) | Expected; the runs answer them |
| A2 | Fake needs only plain and packed trees; 5 and 6 are real-store runs | Reviewer reads CONT-04 as fake on all four |
| A3 | The proposed trait compiles (`Send` bounds) | Small redesign; one lost CI round |
| A4 | `strace` kill works on the runner | Use the deterministic method only |
| A5 | Jujutsu refuses unknown `store/type` and working-copy type; may write under `.jj` first | Refusal test expectations change |
| A6 | Per-group failure, migration and rollback text | Needs user or reviewer approval |
| A7 | No store-level chunk format version in SliceFS | Format table row is wrong |
| A8 | Hosted runner package and toolchain setup as listed | Workflow needs one fix round |

## Open Questions (RESOLVED)

1. **Marker style for projected workspaces.** The bytes depend on the style. "Match Git" suggests Git style; on-disk workspaces follow the user's setting. **RESOLVED: deferred to the Phase 3 discussion.** Plan 02 records the question in the results file and does not choose a style.
2. **Where to save run results.** Recommend `docs/design/contract-linux-results.md`, linked from the record, with the run URL and commit SHA. **RESOLVED: as recommended.**
3. **Should the contract scripts assert results after the first run?** Recommend: observe first; then pin the stable outcomes, so later phases change them on purpose. **RESOLVED: as recommended.**

## Sources

Primary (read this session with the Read tool or printed by line range, not run):
- `sv/` modules, `tests/` fixtures, `.github/workflows/native-git-mirror.yml`, `scripts/bootstrap.sh`, `Cargo.toml`, `docs/`.
- Pinned Jujutsu: `core/src/conflicts.rs`, `core/src/merged_tree.rs`, `cli/src/cli_util.rs`, `lib/src/workspace.rs`, `simple-stores/`, `local-working-copy/`.
- Planning research in `.planning/research/` (not repeated here).

Secondary:
- https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows
- https://man7.org/linux/man-pages/man1/strace.1.html

## Metadata

**Confidence:** stack HIGH (pins read); seam design MEDIUM (not compiled); runtime behavior LOW until the hosted runs; format inventory MEDIUM-HIGH.
**Valid until:** the next change to the pins or to `sv/` on this branch.
