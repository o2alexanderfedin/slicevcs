---
gsd_state_version: "1.0"
milestone: v0.4.0
milestone_name: Local merge and recovery
current_phase: 2
current_phase_name: Status and diff
status: verifying
stopped_at: Completed 02-04-PLAN.md
last_updated: "2027-01-02T08:00:06.571Z"
last_activity: 2027-01-01
last_activity_desc: Phase 2 execution started
state_head: 00cffe1731887cfb854e6a0e60b430364584c9db
progress:
  total_phases: 7
  completed_phases: 2
  total_plans: 11
  completed_plans: 11
---

# Project State

## Project Reference

See: .planning/PROJECT.md (updated 2027-01-01)

**Core value:** Saved history is never silently lost or changed.
**Current focus:** Phase 2 — Status and diff

## Current Position

Phase: 2 (Status and diff) — EXECUTING
Plan: 4 of 4
Status: All plans executed — ready for verification
Last activity: 2027-01-01 — Phase 2 execution started

Progress: [██░░░░░░░░] 17%

## Performance Metrics

**Velocity:**
- Total plans completed: 7
- Average duration: -
- Total execution time: 0 hours

**By Phase:**

| Phase | Plans | Total | Avg/Plan |
|-------|-------|-------|----------|
| 1 | 7 | - | - |

**Recent Trend:**
- No plans completed yet

**Per-Plan Metrics:**

| Plan | Duration | Tasks | Files |
|------|----------|-------|-------|
| Phase 01 P01 | 11 min | 2 tasks | 6 files |
| Phase 01 P02 | 8 min | 2 tasks | 1 files |
| Phase 01 P03 | 22 min | 3 tasks | 8 files |
| Phase 01 P04 | 27 min | 2 tasks | 4 files |
| Phase 01 P05 | 12 min | 2 tasks | 10 files |
| Phase 01 P06 | 15 min | 2 tasks | 1 files |
| Phase 01 P07 | 11 min | 2 tasks | 2 files |
| Phase 02 P01 | 38 min | 3 tasks | 11 files |
| Phase 02 P02 | 39 min | 3 tasks | 9 files |
| Phase 02 P03 | 50 min | 2 tasks | 5 files |
| Phase 02 P04 | 55 min | 3 tasks | 8 files |

## Accumulated Context

### Decisions

Decisions are logged in PROJECT.md Key Decisions table.
Recent decisions affecting current work:

- [Phase 3]: Patch the pinned Jujutsu so a NUL byte on any side gives a conflict
- [Phase 3]: Rename/delete and rename/rename are real conflicts
- [Phase 3]: Projected workspaces show conflict markers; Phase 1 must show this is practical
- [Phase 4]: Local rewrites are allowed with a warning; publishing and mirroring are guarded
- [Roadmap]: IGNR-01 is an entry gate of Phase 3, with no plans here (PR #90, another session)
- [Phase 01]: Contract scripts observe and fail only on setup errors; tests/contract_expected.txt pins the RESULT lines
- [Phase 01]: Observed: new A B in a projection exits 255, publishes the operation, and leaves the workspace stale while it serves the old tree
- [Phase 01]: Conflict markers are practical for a fixed read-only mount (run 53161787337); writable mounts and projected workspaces are not yet proven
- [Phase 01]: Observed: every later operation stops overlay publication; staged bytes stay and can be staged again on a new overlay
- [Phase 01]: Observed: after an interrupted rebase, update-stale moves a staged projection edit into a divergent commit; nothing is destroyed
- [Phase 01]: SliceBackend reads and writes file content only through the private Content trait; finish syncs before it returns an ID
- [Phase 01]: An extra field next to the mirror projection modes full and gitignore is ignored and not kept; a new field there needs a new mode name or schema
- [Phase 01]: A publication receipt with an unknown name is ignored, not refused; a new receipt name must also read v1
- [Phase 01]: The storage and VCS contract is docs/design/storage-and-vcs-contract.md; a new saved format version needs a failure, migration and rollback rule there first
- [Phase 01]: The Migration and Rollback text for each saved format is accepted by the user (2027-01-01)
- [Phase 02]: The type of working copy decides the staged view of status and diff, not what is staged at that time
- [Phase 02]: diff -r asks for copy records only if the commit pairs match the trees that it shows
- [Phase 02]: Renames are computed on each read from content IDs; the empty content ID comes from put_all of no bytes into a chunk store in RAM
- [Phase 02]: A merge pairs renames only among changes that every parent has, so no removed path is hidden
- [Phase 02]: diff-revisions prints slicevcs-metadata-diff-v2; counts.changes is the number of printed records, so a rename counts once
- [Phase 02]: A content read is one open of file content by the backend; SLICEVCS_REPORT_CONTENT_READS=1 prints the count as a test aid
- [Phase 02]: Path history needs no new command: log PATH and files() give the commits that changed a path

### Pending Todos

None yet.

### Blockers/Concerns

- [All phases] GitHub-hosted Ubuntu 24.04 is the approved runner for v0.4.0 (user, 2027-01-01). Logs are public: synthetic data only.
- [Phase 3] Entry gate met: PR #90 is merged and released in v0.3.2. The pinned Jujutsu now carries a checked-in patch (`patches/jj-native-ignore.patch`); the Phase 3 patch must build on it.
- [Phase 3] To confirm with the user: rename detection covers exact content only, so a rename with an edit against a delete gives no conflict. MERG-02 and MERG-03 do not state this limit.
- [Phase 3] How rename detection reaches the Jujutsu merge path needs research.
- [Phase 5] #71 open items are not researched. The replay test after garbage collection waits on #3.

## Deferred Items

Items acknowledged and deferred at milestone close, most recent first:

| Category | Item | Status | Deferred At | Milestone |
|----------|------|--------|-------------|-----------|
| *(none)* | | | | |

## Session Continuity

Last session: 2027-01-02T08:00:06.301Z
Stopped at: Completed 02-04-PLAN.md
Resume file: None
