---
phase: "1"
slug: "contract"
status: verified
threats_open: 0
asvs_level: 1
created: "2027-01-01"
---

# Phase 1: security check

The descriptions of the threats are in the plan files. Open threats below
"high" do not block. The accepted risks were accepted in the plans.

| Threat | Severity | Disposition | Status | Evidence |
| --- | --- | --- | --- | --- |
| T-01-01 | high | mitigate | closed | Read-only permissions, no stored credentials, no secrets. The workflows also run on a push to `develop`, which is merged code only |
| T-01-02 | high | mitigate | closed | Synthetic identity; explicit log template; the workflow replaces the work folder in all script output |
| T-01-03 | low | accept | closed | Time limits; older runs are cancelled |
| T-01-04 | high | mitigate | closed | PR #106 closed without a merge; its code is not in this branch |
| T-01-05 | medium | mitigate | closed | The prototype compared bytes with the on-disk workspace |
| T-01-06 | low | accept | closed | Cost is recorded for Phase 3 |
| T-01-07 | high | mitigate | closed | Only `RESULT` lines are saved; text check passed |
| T-01-08 | medium | mitigate | closed | Each result names its commit and run; two runs gave the same lines |
| T-01-09 | low | accept | closed | Kills act only on a disposable store |
| T-01-10 | high | mitigate | closed | Field order in `backend.rs`; the lease test passes |
| T-01-11 | high | mitigate | closed | Sync before the ID is returned; content is read again after reopen. No test proves the sync itself |
| T-01-12 | medium | mitigate | closed | The fake exists only in test builds |
| T-01-13 | high | mitigate | closed | 16 refusal tests pass |
| T-01-14 | high | mitigate | closed | 50 inputs refused twice, with unchanged files |
| T-01-15 | low | accept | closed | Lock files do not change saved data |
| T-01-16 | medium | mitigate | open | Each rule has a mark and evidence. **Open:** the user has not read the record yet |
| T-01-17 | high | mitigate | closed | Text check passed on documents, scripts and PR text |
| T-01-18 | high | mitigate | closed | No rule tells a user to edit a marker or state file |
| T-01-19 | medium | accept | closed | Test and record show the ignored field |
| T-01-20 | medium | accept | closed | Script and record show the ignored receipt name |
| T-01-SC | low | accept | closed | No package added |

The audit found T-01-02 open: public logs showed the work folder of the hosted
runner and one default log template. No personal data was shown. Fixed after the
audit: [this run](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53184318126)
shows no such path in the script output.
