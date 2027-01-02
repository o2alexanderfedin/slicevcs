---
phase: 01-contract
plan: 06
subsystem: testing
tags: [contract, refusal, saved-formats, projection, overlay, import, publication]

requires:
  - phase: 01-contract plan 01
    provides: Hosted contract runs and tests/lib/contract.sh
  - phase: 01-contract plan 03
    provides: The setup of projected workspaces and overlays
  - phase: 01-contract plan 05
    provides: Unit refusal tests for the readers of saved formats
provides:
  - tests/contract_refusal.sh, which checks 49 refusals and 1 ignored input through the command line
  - Proof that a refused command does not change the store, the pool or the state folder
affects: [01-contract, plan-07-record]

estimate:
  tokens: 50000
actuals:
  tokens: 3588
  tasks: 2
  commits: 2
commits: 2
plan_head_before: 594616f982eec85cade1e4670d9a87d85a950942
plan_head_after: 1103f6af5e0dd7cc402690f86a2bb03a3655a5f8

tech-stack:
  added: []
  patterns:
    - "Each refusal has a control before the change and after the original file is put back"
    - "The manifest of the changed input must differ from the manifest of the good state, or the script stops"

key-files:
  created:
    - tests/contract_refusal.sh
  modified: []

key-decisions:
  - "A publication receipt with an unknown name is ignored, not refused; a repeated request then ends with 'Stale publication operation' and changes nothing"

patterns-established: []

requirements-completed: [CONT-05, CONT-06]

coverage:
  - id: D1
    description: "Unknown store, pool and tree files are refused twice on formats 1, 4, 5 and 6, and the store and pool do not change"
    requirement: "CONT-05"
    verification:
      - kind: e2e
        ref: "tests/contract_refusal.sh, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53175869850"
        status: pass
    human_judgment: false
  - id: D2
    description: "Unknown workspace, overlay and import state is refused, and the changed file keeps its bytes"
    requirement: "CONT-05"
    verification:
      - kind: e2e
        ref: "tests/contract_refusal.sh, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53175869850"
        status: pass
    human_judgment: false
  - id: D3
    description: "A publication receipt with an unknown name is ignored"
    requirement: "CONT-06"
    verification:
      - kind: e2e
        ref: "IGNORED receipt_name format=1, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53175869850"
        status: pass
    human_judgment: false
  - id: D4
    description: "The error texts are clear to a user"
    requirement: "CONT-05"
    verification: []
    human_judgment: true
    rationale: "The script compares text. It cannot decide if a user understands the message."

duration: 15min
completed: 2027-01-01
status: complete
---

# Phase 1 Plan 06: Refusal through the command line Summary

**On real Linux, 49 unknown or incompatible inputs are refused twice and change nothing in the checked folders; one input, a publication receipt with an unknown name, is ignored.**

## Findings for the user

1. **One input is ignored: a publication receipt with an unknown name.** The script renames `slicevcs.ref-publication.v1` to `...v2` in the operation file. The same `publish-ref` request then ends with `Stale publication operation; read ref-state and retry with a new request ID`. The exit code is 1, and no file in the checked folders changes. The message does not tell the user that a receipt exists. A new receipt name must also read `v1`.
2. **Unknown store type and working copy type give Jujutsu text.** It says `Internal error` and `jj binary`. The second line names the problem:

   ```
   Internal error: This version of the jj binary doesn't support this type of repo
   Caused by: Unsupported commit backend type 'future-store'
   ```

   ```
   Internal error: This version of the jj binary doesn't support this type of repo
   Caused by: Unsupported working copy backend type 'future-working-copy'
   ```
3. **Other store refusals start with `Internal error: The repository appears broken or inaccessible`.** A store from a newer version is not broken. The `Caused by` line names the real problem.
4. **Some messages do not name the file or the version.** Examples: `invalid projection state`, `invalid overlay record header`, `unknown tree arena file format`.
5. **Nothing changed.** No store, pool or state folder changed after a refused try. The log also shows no change elsewhere under `.jj`.

No product code changed.

## Performance

- **Duration:** about 15 min from the first edit. The read time before it is not counted.
- **Started:** 2027-01-01T17:40:56Z
- **Completed:** 2027-01-01T17:56:13Z
- **Tasks:** 2
- **Files:** 1 (new)

## Refused inputs by format

| Format | Store files | Pool files | Tree files | State files | Total |
| --- | --- | --- | --- | --- | --- |
| 1 | 8 | - | - | 5 | 13 |
| 4 | 8 | - | 2 | - | 10 |
| 5 | 8 | 3 | - | 2 | 13 |
| 6 | 8 | 3 | 2 | - | 13 |
| Total | 32 | 6 | 4 | 7 | 49 |

Format 1 also has the one `IGNORED` input.

| Input | Text in the `Caused by` or `Error` line |
| --- | --- |
| `marker_version_0`, `_2`, `_3`, `_7`, `marker_empty`, `marker_extra_line` | `unsupported SliceVCS store format; refusing implicit migration` |
| `marker_missing` | `missing SliceVCS format marker: No such file or directory (os error 2)` |
| `store_type` | `Unsupported commit backend type 'future-store'` |
| `pool_marker` | `unsupported pool marker` |
| `pool_link` | `invalid or relocated pool member` |
| `pool_member` | `repository member binding mismatch` |
| `tree_index_magic`, `tree_data_magic` | `unknown tree arena file format` |
| `workspace_type` | `Unsupported working copy backend type 'future-working-copy'` |
| `projection_version` | `invalid projection state` |
| `projection_field` | ``unknown field `future`, expected one of `version`, `tree`, `operation`, `workspace`, `overlay` at line 1 column 9`` |
| `projection_mode` | `projection mode/state version mismatch` |
| `overlay_version` | `invalid or relocated overlay` |
| `overlay_record` | `invalid overlay record header` |
| `import_schema` | `unknown import manifest version` (also from `export-git`, which creates no destination) |

Store, workspace and projection refusals exit with 255. Overlay, import and receipt errors exit with 1.

## How the proof can fail

- The script starts with a test of its own manifest on a scratch folder. It shows that changed content, a changed mode, a changed link target and a new empty folder each make a difference. An unchanged copy makes none.
- For each input, the manifest of the changed state must differ from the manifest of the good state. If not, the script stops.
- After the original file is back, the manifest must equal the first one, and each command must work again.

## Task Commits

1. **Task 1: store, pool and tree files on four formats** - `f00b018` (test)
2. **Task 2: workspace, overlay, import and receipt state** - `1103f6a` (test)

## Hosted Runs

| Commit | Contract on Linux | Rust tests | Native Git mirror | GitFlow |
| --- | --- | --- | --- | --- |
| `f00b018` | [53174898917](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53174898917) passed | [53174898943](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53174898943) passed | [53174899000](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53174899000) passed | [53174898979](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53174898979) passed |
| `1103f6a` | [53175869850](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53175869850) passed | [53175869845](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53175869845) passed | [53175869925](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53175869925) passed | [53175869916](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53175869916) passed |

The first push also sent the three local commits of plan 01-05.

## Verification

Both verify commands of the plan exit 0. Each one ran while HEAD was the pushed commit.

- Task 1 (`f00b018`, run 53174898917): 42 different `REFUSED` lines.
- Task 2 (`1103f6a`, run 53175869850): 8 of 8 named lines and `CONTRACT_PASS refusal`. The same run also has the 42 store lines.

All expected texts matched on the first run. No text in the script needed a correction.

## Decisions Made

See `key-decisions`.

## Deviations from Plan

No auto-fixed issues. No product code change.

- The script has a test of its own manifest. The plan does not ask for it.
- A wrong result does not stop the script at once. The script prints a `FINDING` line, continues, and fails at the end. No run had a `FINDING` line.
- The receipt request runs two times after the change. The plan asks for one.
- `requirements.mark-complete` was not run. CONT-05 and CONT-06 stay open, because plan 07 also lists them.
- The commit trailer is `Claude Opus 5.6`, as the plan says. The executor model was Claude Sonnet 5.6.

## Not Verified

- Commands other than the ones in the script. For store files, only `log --ignore-working-copy` and `status` ran. Mounts, overlay commands and mirror commands were not run on an unknown store.
- From the code only: `mirror status`, `enable` and `disable` check the format marker and `store/type`, but not the pool files or tree files (`validate_policy_root` in `native_git.rs`).
- Unknown names in `op_store/type`, `op_heads/type` and `index/type`.
- The manifest does not record time, owner or extended attributes. Files in the work folder outside `.jj` are not compared.
- Mirror state files have unit tests only (plan 05).
- Only Ubuntu 24.04 was run.

## Next Phase Readiness

- Ready for 01-07. The record can name a line of `tests/contract_refusal.sh` for each format in it.
- The record needs the rule for a new receipt name.
- The SUMMARY and state commit is local. The next plan pushes it.

## Self-Check: PASSED

`tests/contract_refusal.sh` and the two task commits were found.
