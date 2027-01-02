---
phase: "2"
slug: "status-and-diff"
status: verified
threats_open: 0
asvs_level: 1
created: "2027-01-02"
---

# Phase 2: security check

Checked on commit `f580f2c`. The descriptions of the threats are in the plan
files. "Ignore run" is run 53270579298, "Rust run" is run 53270579336. Both
passed.

| Threat | Severity | Disposition | Status | Evidence |
| --- | --- | --- | --- | --- |
| T-02-01 | high | mitigate | closed | `status` and `diff` of staged edits open no transaction. `tests/writable_projection.sh` compares the saved state after each form, in both tree modes (ignore run). Content chunks and lock files are not compared |
| T-02-02 | high | mitigate | closed | One locked object gives the stale check and the staged tree. In the ignore run, 5 of 10 `status` calls ran before the last write. Only `status` ran during writes |
| T-02-03 | high | mitigate | closed | The patch gives the pinned tree and commit again. `bootstrap.sh` and the workflows stop if they differ. The lines in the release workflow run only for `main` and have not run yet |
| T-02-04 | medium | mitigate | closed | Hint in `status`, text in the document, and tests (ignore run) |
| T-02-05 | medium | mitigate | closed | Synthetic identity; no personal data in the logs. The work folder of the hosted runner is in the output of setup, the compiler and older fixtures |
| T-02-06 | high | mitigate | closed | Commits and trees use the same rule. Tests for merges, several heads and staged merges pass. A merge of three parents is tested in run 53273467734 |
| T-02-07 | medium | mitigate | closed | Limits for each tree walk. A passed limit shows no renames; a failed read is still an error (Rust run) |
| T-02-08 | low | mitigate | closed | Test on all store formats (Rust run) |
| T-02-09 | high | mitigate | closed | Both limit checks come before the first output; the complete record is last (both runs) |
| T-02-10 | medium | mitigate | closed | The walk stops at a fixed limit (Rust run) |
| T-02-11 | low | mitigate | closed | Names with a space, a quote and a non-ASCII letter; the comparison with Git passes (ignore run) |
| T-02-12 | high | mitigate | closed | The counter is in the real command; three controls read content. The first symlink control was too weak; the corrected one passes in run 53273467734 |
| T-02-13 | low | mitigate | closed | Prints only a number, and only when it is asked for (ignore run) |
| T-02-14 | low | accept | closed | Accepted in plan 04. Each fixture has a time limit of 600 seconds |
| T-02-SC | low | accept | closed | Accepted in all plans. No package added |
