# Phase 1: Contract - Discussion Log

> **Audit trail only.** Do not use as input to planning, research, or execution agents.
> Decisions are captured in CONTEXT.md — this log preserves the alternatives considered.

**Date:** 2027-01-01
**Phase:** 1-Contract
**Areas discussed:** Test environment, Conflicts in shared history, Workspace state format

---

## Test environment

| Option | Description | Selected |
|--------|-------------|----------|
| GitHub-hosted (Recommended) | Ubuntu 24.04 machines for the whole milestone; public logs, synthetic data | ✓ |
| Another runner | User names a machine; runs wait for access | |

**User's choice:** GitHub-hosted

## Conflicts in shared history

| Option | Description | Selected |
|--------|-------------|----------|
| Refuse both (Recommended) | Shared history never contains a conflict; `publish-ref` becomes stricter | ✓ |
| Publish yes, mirror no | Keeps today's `publish-ref` behavior | |

**User's choice:** Refuse both

## Workspace state format

| Option | Description | Selected |
|--------|-------------|----------|
| Only during a conflict (Recommended) | Version 3 only while a conflict is open | ✓ |
| Always, after an upgrade | One format; going back needs a downgrade command | |

**User's choice:** Only during a conflict

## Decided autonomously

[auto] [Conflict rules] — Q: "Which side is the user's own version of a binary file?" → Selected: "The first side of the conflict: the first parent in a merge, the destination in a rebase, as Git's 'ours'" (reversible technical — decided autonomously: only text in the record until Phase 3)
[auto] [Conflict rules] — Q: "Which merge settings are fixed?" → Selected: "merge.hunk-level=line and merge.same-change=accept, the defaults, which also match Git" (reversible technical — decided autonomously: only text in the record until Phase 3)
[auto] [Linux runs] — Q: "How are the four risky cases run?" → Selected: "Repeatable shell scripts under tests/, run by a hosted workflow, with results saved in the repository" (reversible technical — decided autonomously: scripts can be changed or removed)
[auto] [Linux runs] — Q: "How is the conflict marker question answered?" → Selected: "A throwaway prototype that is run on real FUSE but not merged into product code" (reversible technical — decided autonomously: nothing depends on it)
[auto] [Hosted tests] — Q: "What runs on a pull request?" → Selected: "The locked Rust test suite for any change under crates/, Cargo.toml, Cargo.lock, rust-toolchain.toml or scripts/bootstrap.sh" (reversible technical — decided autonomously: one workflow file)
[auto] [Contract tests] — Q: "Where is the boundary for the fake store?" → Selected: "A small crate-private content interface inside the backend; the in-memory fake exists only in test builds; one shared test suite runs on both" (reversible technical — decided autonomously: private code, no stored data changes)
[auto] [Contract tests] — Q: "Which reference gives the expected results?" → Selected: "Jujutsu's own SimpleBackend where identity can be compared, else fixed expected values" (reversible technical — decided autonomously: test code only)
[auto] [Record] — Q: "Where is the decision record?" → Selected: "docs/design/storage-and-vcs-contract.md, linked from docs/architecture.md" (reversible technical — decided autonomously: one document)
[auto] [Record] — Q: "How are migrations handled?" → Selected: "State today's rule: no automatic upgrade, unknown versions are refused unchanged, and every new version needs a written failure, migration and rollback rule first" (reversible technical — decided autonomously: records existing behavior and project constraints)

## Claude's Discretion

None.

## Deferred Ideas

None.
