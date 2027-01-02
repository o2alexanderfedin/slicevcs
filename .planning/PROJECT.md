# SliceVCS

## What This Is

SliceVCS is a filesystem-first, general-purpose version control system. It combines Jujutsu's version control semantics with SliceFS content-addressed storage, so a whole engineering state (source, binaries, data, build outputs) can be versioned and opened lazily without a full checkout. It is an open-source pre-alpha for developers, platform teams and AI-agent or CI operators who work with large trees and many parallel workspaces.

## Core Value

Saved history is never silently lost or changed: any committed state can be found, opened and verified byte for byte.

## Current Milestone: v0.4.0 Local merge and recovery

**Goal:** A user can compare, merge, rebase, revert and undo work locally, with explicit conflicts and no lost history.

**Target features:**
- Finish work already started: native `.slicevcsignore` ([#87](https://github.com/o2alexanderfedin/slicevcs/issues/87), PR #90). The pool lease fix ([#91](https://github.com/o2alexanderfedin/slicevcs/issues/91), PR #92) is merged.
- Storage and VCS contract: written decision record, contract tests, version refusal and migration rules ([#6](https://github.com/o2alexanderfedin/slicevcs/issues/6))
- Status, tree diff with renames, and path history ([#4](https://github.com/o2alexanderfedin/slicevcs/issues/4))
- Deterministic three-way merge with explicit conflicts ([#11](https://github.com/o2alexanderfedin/slicevcs/issues/11))
- Rebase, cherry-pick, revert and recovery ([#10](https://github.com/o2alexanderfedin/slicevcs/issues/10))
- Finish the Git mirror: speed measurements, replay safety, and correct behavior after merge and rebase ([#71](https://github.com/o2alexanderfedin/slicevcs/issues/71))
- Complete license notices in release packages, enforced by the packaging script ([#65](https://github.com/o2alexanderfedin/slicevcs/issues/65))

## Requirements

### Validated

"Validated" means qualified by project tests within the documented limits. It is not a production claim.

- ✓ Native immutable commits and trees on SliceFS, with refusal of unknown store formats (v0.1.0)
- ✓ Read-only projected workspace and exact historical revision mounts on Linux FUSE (v0.1.0, v0.2.0)
- ✓ Complete SHA-1 Git history import, and exact export of unchanged imported history (v0.2.0)
- ✓ Bounded writable FUSE edits with atomic editor safe-save (v0.2.0)
- ✓ Conditional local ref publication (v0.2.0)
- ✓ Trusted local pool: independent histories sharing chunks (v0.2.0)
- ✓ Metadata-only diff between immutable revisions, and a read-only retention inventory (v0.2.0)
- ✓ One-command pinned bootstrap and locked build (v0.2.0)
- ✓ Pool lease is released at its final owner (#91, PR #92) — v0.3.2
- ✓ Native-to-Git mirror with Git-ignore projection and a scoped remote push (v0.3.0)
- ✓ Native `.slicevcsignore` with Git-compatible rules (#87) — v0.3.2
- ✓ Every third-party crate in a release package has its license notice (#65) — v0.3.1, Phase 6
- ✓ Documented, tested storage and VCS contract (#6) — Phase 1

### Active

- [ ] Status, rename-aware diff and path history (#4)
- [ ] Deterministic three-way merge with explicit conflicts (#11)
- [ ] Rebase, cherry-pick, revert and recovery (#10)
- [ ] Git mirror remaining acceptance, including rewritten and conflicted history (#71)
- [ ] Save and restore permissions, owner, group, times, extended attributes and POSIX ACLs (#95, #97)

### Out of Scope

- Remote sync and object access control (#9, #8): they depend on #5 and #14, which are not done
- Garbage collection, pruning and cache eviction (#3): stays disabled until retention is proven (M5)
- Full POSIX or IDE compatibility: only a defined subset is supported in pre-alpha
- Production readiness, performance or cost claims: no evidence yet (#7)

## Context

- GitHub issues are the backlog and hold the full acceptance criteria. Requirements here link to them and do not replace them.
- Jujutsu owns commits, operations, bookmarks and op heads. The CLI is a Jujutsu subcommand host, so some merge, rebase and undo behavior may already be available. Check that before building anything new.
- Main code: `crates/slicevcs-cli/src/`. Codebase map: `.planning/codebase/`, made at `b8811db`. v0.3.0 is released and merged back into `develop` (PR #94).
- Product docs: `docs/prd.md`, `docs/architecture.md`, `docs/roadmap.md`.
- Most shell suites in `tests/` do not run in hosted CI.

## Constraints

- **Workflow**: GitFlow. Branch from `develop`, open PRs to `develop`, no direct commits to protected branches.
- **Testing**: Heavy builds and real FUSE tests need an approved isolated Linux runner. macOS cannot exercise FUSE.
- **Dependencies**: Jujutsu and SliceFS are pinned sibling checkouts. Do not change SliceFS formats from this repository.
- **Compatibility**: No store format change without a migration, rollback and refusal plan.
- **Safety**: Published history is never rewritten silently. Destructive commands need explicit confirmation.
- **Privacy**: No credentials, internal infrastructure logs or employer data in the repository. Use public or synthetic fixtures.

## Key Decisions

| Decision | Rationale | Outcome |
|----------|-----------|---------|
| v0.4.0 covers #6, #4, #11, #10 and #65 | Roadmap M3 chain; #8 and #9 wait on #5 and #14 | — Pending |
| #87 and #91 added to v0.4.0 | Partly done issues are selected too; both have tested draft PRs to finish | — Pending |
| #71 added to v0.4.0 | Close to done, and merge and rebase affect the mirror | — Pending |
| PR #90 is finished in another session | Avoids two sessions changing the same branches | ✓ Merged, released in v0.3.2 |
| Binary merges: patch the pinned Jujutsu to report a conflict on NUL bytes | Covers merge, rebase and revert; uses the patch method from PR #90 | — Pending |
| Rename/delete and rename/rename are real conflicts | Matches Git; a deletion must not be lost silently | — Pending |
| Local rewrites are allowed; publishing and mirroring are guarded | Matches Git | — Pending |
| Projected workspaces open conflicted commits and show markers | Matches Git; must be proven practical in phase 1 | Practical for a fixed read-only mount; Phase 3 proves the rest |
| Features Jujutsu cannot store are tracked in #95 to #101 | The user moved file metadata (#95, #97) into v0.4.0 on 2027-01-01 as Phase 2.1; the rest is later | — Pending |
| `status` and `diff` do not save staged edits in a projected workspace | User choice (2027-01-01); differs from Jujutsu and needs a patch to it | — Pending |
| `diff-revisions` prints only the new v2 format | A rename is one record; scripts that read v1 must be updated | — Pending |
| Rename conflicts cover unchanged content only in v0.4.0 | Keeps merge work smaller; no content is lost; #100 tracks the rest | — Pending |
| Phase 6 (licenses) runs first | The published v0.3.0 package lacks three license texts | ✓ Released in v0.3.1 |
| GitHub issues stay the source of truth | Avoids a second backlog | — Pending |

## Evolution

This document evolves at phase transitions and milestone boundaries.

**After each phase transition** (via `/gsd-transition`):
1. Requirements invalidated? → Move to Out of Scope with reason
2. Requirements validated? → Move to Validated with phase reference
3. New requirements emerged? → Add to Active
4. Decisions to log? → Add to Key Decisions
5. "What This Is" still accurate? → Update if drifted

**After each milestone** (via `/gsd-complete-milestone`):
1. Full review of all sections
2. Core Value check — still the right priority?
3. Audit Out of Scope — reasons still valid?
4. Update Context with current state

---
*Last updated: 2027-01-01 after Phase 1*
