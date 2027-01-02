---
phase: "2"
slug: "status-and-diff"
status: verified
nyquist_compliant: true
wave_0_complete: true
created: "2027-01-01"
---

# Phase 2 — Validation Strategy

> Per-phase validation contract for feedback sampling during execution.

## Test Infrastructure

| Property | Value |
|----------|-------|
| **Framework** | Rust built-in tests; Bash fixtures |
| **Config file** | none (`rust-toolchain.toml` pins Rust) |
| **Quick check (local)** | `bash -n` on changed scripts, a YAML parse of changed workflows, `git apply --check` of the Jujutsu patch on a disposable clone of its base |
| **Full suite (hosted)** | Rust tests, Contract on Linux and Native workspace ignore on the pull request |
| **Feedback time** | One hosted run per push. No build or test runs on the Mac. |

## Sampling Rate

- **After every task commit:** quick check. Push when Rust changes form a unit that can compile.
- **After every wave:** the hosted checks pass on the pushed commit.
- **Before verification:** every PR check passes on the final commit.

## Requirement Verification Map

| Requirement | Test type | Evidence |
|-------------|-----------|----------|
| DIFF-01 | Unit and shell | Pairing unit tests; renames in `status`, `diff`, `diff-revisions`; no removal is hidden in a merge |
| DIFF-02 | Shell | Records equal Git's own result for the same changes (`git diff -M100% --no-rename-empty --raw -z`) |
| DIFF-03 | Shell on Linux and FUSE | Saved state is byte-equal before and after `status` and each `diff` form; `commit` still saves staged edits |
| DIFF-04 | Shell | Byte-equal output in repeated runs; no change records after a limit error |
| DIFF-05 | Shell | `log <path>` lists the expected commits for edit, rename, merge, conflict and rebase |
| DIFF-06 | Shell | Measured content reads are 0 for equal trees, wide and deep; a positive control reads more than 0 |

## Wave 0 Requirements

- [x] Draft pull request, so that hosted checks run
- [x] `contract_interrupted_rebase.sh` no longer relies on `status` to save staged edits

## Manual-Only Verifications

| Behavior | Requirement | Why manual |
|----------|-------------|------------|
| The messages for staged edits are clear to a user | DIFF-03 | Needs human judgment |

**Evidence:** all five workflows passed on commit `b34cba4` (ignore fixtures: run 53273467734). Details are in `02-VERIFICATION.md`.

**Approval:** pending, the user checks the messages and three rules
