---
phase: 01-contract
reviewed: 2027-01-01T18:27:46Z
depth: standard
files_reviewed: 25
files_reviewed_list:
  - .github/workflows/contract-linux.yml
  - .github/workflows/rust-tests.yml
  - crates/slicevcs-cli/src/backend.rs
  - crates/slicevcs-cli/src/gitlink_tree.rs
  - crates/slicevcs-cli/src/guarded_refs/durable.rs
  - crates/slicevcs-cli/src/native_git.rs
  - crates/slicevcs-cli/src/native_git/projection_policy.rs
  - crates/slicevcs-cli/src/native_git/remote.rs
  - crates/slicevcs-cli/src/native_git/worker.rs
  - crates/slicevcs-cli/src/pack_pin.rs
  - crates/slicevcs-cli/src/packed_trees.rs
  - crates/slicevcs-cli/src/pool.rs
  - crates/slicevcs-cli/src/projection.rs
  - crates/slicevcs-cli/src/retention.rs
  - docs/architecture.md
  - docs/design/contract-linux-results.md
  - docs/design/storage-and-vcs-contract.md
  - tests/contract_conflict_projection.sh
  - tests/contract_expected.txt
  - tests/contract_interrupted_rebase.sh
  - tests/contract_merge_cases.sh
  - tests/contract_mirror_undo.sh
  - tests/contract_overlay_rewrite.sh
  - tests/contract_refusal.sh
  - tests/lib/contract.sh
findings:
  critical: 0
  warning: 3
  info: 3
  total: 6
  necessity: 0
status: issues_found
---

# Phase 1: Code Review Report

**Reviewed:** 2027-01-01T18:27:46Z
**Depth:** standard
**Files Reviewed:** 25
**Status:** issues_found

## Summary

Reviewed: `git diff 9d2e893..HEAD -- crates tests .github docs` at `0a82c14`, by
reading. Nothing was built or run for this review.

No BLOCKER. The content interface in `backend.rs` keeps the old behavior. Two
statements marked as today's behavior in the decision record are not true in
every case (WR-01, WR-02). One workflow gap lets `develop` break without a red
run (WR-03). The Info items are weak points in the tests; none of them makes a
current result wrong.

Classification: WR and IN items are both **WARNING** in the two-level scheme. IN
items have no known effect on a hosted result today.

## Narrative Findings (AI reviewer)

## Warnings

### WR-01: An unknown mirror outbox is refused only after `mirror sync` moved the Git ref

**Classification:** WARNING
**File:** `docs/design/storage-and-vcs-contract.md:207` (rule at `:171`); code `crates/slicevcs-cli/src/native_git.rs:743-753`, `:906`
**Issue:** The record says that an unknown outbox schema is "Refused", and it is
not in the list of known exceptions. `sync` does not read the outbox before its
effects. It writes the map, runs `git update-ref`, writes the map again, and only
then calls `record_synced`, which reads the outbox and fails.

Failure case: `git-mirror-outbox-v1.json` has `"schema":2`, and the bookmark
moved forward. `mirror sync` moves the Git ref and the map, then exits with
`invalid mirror outbox record`. The user sees a refusal, but the mirror was
published. The outbox file itself stays unchanged. `refuses_unknown_outbox_schema`
does not show this, because it calls only `outbox_at`. The worker is not
affected: it reads the outbox first, in `observe`.

The order in `sync` is older than this phase. The statement in the record is new.

**Fix:** Read the outbox before any effect, in `sync` after the second policy check:
```rust
if !p.active(){return Ok(inert(&p));}
outbox_at(repo_path)?; // refuse an unknown outbox before any Git effect
```
If product code must not change in this phase, add the case to the known
exceptions and to the outbox row.

### WR-02: The record says that all different edits of a file with NUL bytes are joined today

**Classification:** WARNING
**File:** `docs/design/storage-and-vcs-contract.md:84-86`
**Issue:** The text is: "a NUL byte on any side makes two different edits of a
file a conflict ... Today such edits are joined without a conflict." This is true
only for edits of separate lines, which is the one case that
`tests/contract_merge_cases.sh` runs. The pinned Jujutsu merges by line and has no
special case for binary data (`merge_inner` in `core/src/files.rs`). Edits that
overlap stay unresolved.

Failure case: base `x\0\n`, one side `a\0\n`, the other side `b\0\n`. The record
says "joined"; the code gives a conflict. A Phase 3 test for MERG-01 that uses
such a fixture passes before the patch exists.

**Fix:** "Today such edits are joined without a conflict when they change
separate lines." Use the same words in
`docs/design/contract-linux-results.md:18`; its table at line 185 is already exact.

### WR-03: Nothing tests `develop` after a merge, and the pull request run does not test the merge result

**Classification:** WARNING
**File:** `.github/workflows/rust-tests.yml:3-4,28`; `.github/workflows/contract-linux.yml:4-5,31`
**Issue:** Both workflows run only on `pull_request`, and both check out
`pull_request.head.sha`, not the merge with the base. No hosted workflow in this
branch builds `develop` after a merge.

Failure case: this phase replaces the field `SliceBackend::chunks` with a method.
An open branch that was made earlier and adds a use of `backend.chunks.as_ref()`
in another file is green at its own head. It merges without a text conflict.
`develop` then does not compile, and no run is red until the next pull request.

**Fix:** Keep the exact-head run, and also run on a push to `develop` with the
same paths:
```yaml
on:
  push:
    branches: [develop]
    paths: [...]   # the same list
  pull_request:
    paths: [...]
concurrency:
  group: rust-tests-${{ github.event.pull_request.number || github.ref }}
# checkout
ref: ${{ github.event.pull_request.head.sha || github.sha }}
```

## Info

### IN-01: The contract run stays green if the refusal script is removed or checks fewer inputs

**Classification:** WARNING (no effect on a hosted result today)
**File:** `.github/workflows/contract-linux.yml:49`; `tests/contract_refusal.sh:5,175,335`
**Issue:** The workflow runs the scripts that it finds. For the other five
scripts, a missing script removes `RESULT` lines and the comparison fails.
`contract_refusal.sh` prints no `RESULT` line. If it is deleted or renamed away
from `tests/contract_*.sh`, or if its loop loses a format, the run is green. The
record uses this script as evidence for 11 rows of the format table.
**Fix:** Count the inputs and pin the count: increase `refused` where `REFUSED`
is printed, call `result refused_inputs "$refused"` before `finish`, and add
`RESULT refusal refused_inputs 49` to `tests/contract_expected.txt` in sort order.

### IN-02: The ways out of a conflict do not check that the conflict was there

**Classification:** WARNING (no effect on a hosted result today)
**File:** `tests/contract_conflict_projection.sh:137-141`
**Issue:** `recover` runs the trigger on a new setup but saves neither its exit
code nor the state of `writer@`. `observe` never stops the script. For
`op_restore`, and for `main_undo` after a rebase, the pinned end state (clean, old
content) is also the state before the trigger.

Failure case: the trigger fails in only the `op_restore` setup, for example with
exit 124 after 60 s. `op restore` then has nothing to repair, and every pinned
line for that case can still match. A trigger that always fails is found, because
`update_stale`, `undo` and the observed trigger have other pinned values.
**Fix:** After `trigger_command "$2"` in `recover`:
```bash
conflict_result "$key.trigger_head" 'writer@'
[[ $observed_out == conflict ]]
```
Then add the new lines to the expected file.

### IN-03: `JJ_CONFIG_DIR` does not isolate the scripts from the user's settings

**Classification:** WARNING (no effect on a hosted result today)
**File:** `tests/lib/contract.sh:7-9`
**Issue:** The pinned Jujutsu does not read `JJ_CONFIG_DIR`. It reads `JJ_CONFIG`
and the platform configuration folder (`cli/src/config.rs`). The export has no
effect. Hosted machines have no user settings, so the saved results are right.

Failure case: a contributor runs a script on a machine with
`merge.same-change = "keep"` or with commit signing on. The script uses those
settings, and the mirror refuses signed native commits. Older scripts in `tests/`
have the same line.
**Fix:**
```bash
export XDG_CONFIG_HOME="$WORKROOT/config"
unset JJ_CONFIG
```

## Checked and found correct

**Backend (`backend.rs`, `packed_trees.rs`, `projection.rs`, `retention.rs`)**

- Durability: `SliceWriter::finish` ends the stream, calls `sync`, and only then
  returns the key. `write_file` makes the ID from that key. The order is the same
  as before, and a failed `sync` returns no ID.
- Drop order: `content` is in the old place of `chunks`, before `pool_guard`,
  `_reader_scratch` and `_mirror_pin`. `StreamReader` drops its reader, which
  holds the chunk store, before its three guards. A detached reader still holds
  the store and the lease.
- Errors: a `sync` error now has one more `io::Error` around it. Its text and its
  source chain are the same, and no code looks for the inner type on that path.
  The check for a missing object in `projection.rs` reads through SliceFS directly
  and did not change. `ReadFile` and `InvalidHashLength` did not change.
- Read limits, the short-read check, the read-only refusals and the store formats
  did not change. The removed chunk store argument of the packed trees was unused.

**Rust tests**

- Each refusal test first accepts the valid record and then changes one thing.
  Most also check the error text. `refuses_unknown_checkpoint_version` has no
  text to check, but shows that a plain rewrite is accepted.
- The content suite compares tree, symlink and commit IDs with Jujutsu's
  `SimpleBackend`, reads after the backend is dropped, and opens real stores again.

**Shell scripts**

- `observe` keeps the real exit code. `files_of` returns its own errors, although
  `set -e` is off there. `kill_at` runs inside a condition and checks each failure
  itself.
- `contract_refusal.sh` proves that its comparison can fail, that the input
  changed, and that each command works before and after.
- `contract_expected.txt` has no `other`, `unreadable` or `not_json` value.
- The real kill attempts cannot fail the run. The script and the record say so.

**Workflows**

- A failed or timed-out script, a missing `CONTRACT_PASS` line, a failed build and
  a changed `RESULT` line each make the run red. `pipefail` is set where a pipe is
  used.
- Permissions are `contents: read`, checkout keeps no credentials, no secret is
  used, and no text from the pull request goes into a shell command.

**Record (`Today` rules compared with the code)**

- True as written: the reachability check for overlays and pooled mounts; the
  staged-edit guard and how `update-stale` passes it; the conflict checks of
  `publish-ref`, `overlay-publish`, `mirror sync` and `mount-revision`; exact
  operation and head, and forward-only moves, in `publish-ref`; the stop of an
  overlay after any later operation; no forced Git update, local or remote; sync
  before the content ID; the refusal of `util gc` and `operation abandon`; merge
  settings from the user.
- The format table matches the names, versions and checks in the code, except for
  WR-01. The listed exceptions for receipts, the import manifest, mirror
  projection modes and plain tree files are right.
- The tables in `contract-linux-results.md` for the projection, overlay, mirror,
  rebase and merge cases match `contract_expected.txt`. The kill table matches the
  log of a later hosted run.

## Not checked

- No build, test or script was run for this review.
- The marker prototype is on another branch and was not read.
- The file model limits come from linked issues and were not checked again.

---

_Reviewed: 2027-01-01T18:27:46Z_
_Reviewer: Claude (gsd-code-reviewer)_
_Depth: standard_
