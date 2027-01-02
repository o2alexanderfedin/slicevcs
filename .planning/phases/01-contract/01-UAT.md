---
status: complete
phase: 01-contract
source: [01-VERIFICATION.md]
started: 2027-01-01T19:14:51Z
updated: 2027-01-01T19:14:51Z
---

## Current Test

[testing complete: the user accepted all items]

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

### 4. The saved results do not show an expected outcome as an observed one, and steps that did not run are marked
expected: The user confirms this rule of plan 01.
result: pass

### 5. The results file does not call a present unsafe merge result correct, and names the phase that changes it
expected: The user confirms this rule of plan 03.
result: pass

### 6. The record does not show a later-phase rule as current, and makes no claim of production readiness or safety after power loss
expected: The user confirms this rule of plan 07.
result: pass

## Summary

total: 6
passed: 6
issues: 0
pending: 0
skipped: 0
blocked: 0

## Gaps
