---
status: complete
phase: 01-contract
source: [01-VERIFICATION.md]
started: 2027-01-01T19:14:51Z
updated: 2027-01-01T19:14:51Z
---

## Current Test

[testing complete: the user accepted all three items]

## Tests

### 1. The rules match the user's decisions, and the Migration and Rollback text is accepted
expected: The user accepts the rules in docs/design/storage-and-vcs-contract.md.
result: pass

### 2. "Not verified" is enough as the failure rule for Jujutsu's own files
expected: The user accepts that these files follow the pinned Jujutsu, without own tests in this phase.
result: pass

### 3. The conflict marker result is enough to start Phase 3
expected: The user accepts a result for a fixed read-only mount; Phase 3 must prove the projected workspace.
result: pass

## Summary

total: 3
passed: 3
issues: 0
pending: 0
skipped: 0
blocked: 0

## Gaps
