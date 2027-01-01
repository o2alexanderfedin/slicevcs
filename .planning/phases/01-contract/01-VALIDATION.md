---
phase: "1"
slug: "contract"
status: verified
nyquist_compliant: true
wave_0_complete: true
created: "2027-01-01"
---

# Phase 1 — Validation Strategy

> Per-phase validation contract for feedback sampling during execution.

## Test Infrastructure

| Property | Value |
|----------|-------|
| **Framework** | Rust built-in tests; Bash fixtures |
| **Config file** | none (`rust-toolchain.toml` pins Rust) |
| **Quick check (local)** | `bash -n tests/contract_*.sh` and a YAML parse of changed workflows |
| **Full suite (hosted)** | `bash scripts/bootstrap.sh --test`, then `tests/contract_*.sh` |
| **Feedback time** | One hosted run per push. No build or test runs on the Mac. |

## Sampling Rate

- **After every task commit:** quick check. Push when Rust changes form a unit that can compile.
- **After every wave:** hosted Rust tests and contract scripts pass on the pushed commit.
- **Before verification:** every PR check passes on the final commit, and the saved results name the run and commit that produced them.

## Requirement Verification Map

| Requirement | Test type | Evidence |
|-------------|-----------|----------|
| CONT-01 | Shell on Linux and FUSE | `tests/contract_*.sh` in a hosted run; saved results |
| CONT-02 | Workflow | `gh pr checks` shows the Rust tests on a PR that changes `crates/` |
| CONT-03 | Review | Record covers each listed topic; links resolve |
| CONT-04 | Unit | Shared suite passes on the fake and on formats 1, 4, 5, 6 |
| CONT-05 | Unit and shell | Refusal message, and an equal store manifest before and after |
| CONT-06 | Review | Each format in the code has a rule in the record |

## Wave 0 Requirements

- [x] Hosted Rust test workflow and a draft PR
- [x] Hosted workflow for the Linux scripts

## Manual-Only Verifications

| Behavior | Requirement | Why manual |
|----------|-------------|------------|
| The rules in the record match the user's decisions | CONT-03, CONT-06 | Needs human judgment |

## Result

All five checks passed on `037bfe5`. Later commits change only documents.

- [Rust tests](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53181579249): CONT-02, CONT-04, CONT-05
- [Contract on Linux](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53181579399): CONT-01, CONT-05
- CONT-03 and CONT-06: the code review compared the record with the code.

**Approval:** automated checks passed; the manual verification above waits for the user
