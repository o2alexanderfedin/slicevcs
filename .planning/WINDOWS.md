---
schema_version: 1
open_count: 0
waived_count: 0
fixed_count: 1
total_count: 1
last_updated: 2027-01-02T05:50:37.308Z
---

# Broken Windows Ledger

> Cross-phase defect register. With `workflow.windows_enforce` enabled, `/gsd-ship` blocks while `open_count > 0`.
> Waive with `gsd-tools windows waive <id> "<reason>"` (reason required).
> Mark fixed with `gsd-tools windows fixed <id>`.

| id | phase | kind | file | line | description | status | reason | recorded_at | resolved_at |
|----|-------|------|------|------|-------------|--------|--------|-------------|-------------|
| 1 | 02 | stub | patches/jj-native-ignore.patch |  | WorkingCopy::tree_copy_records returns no records until plan 02-02 | fixed |  | 2027-01-02T05:05:59.213Z | 2027-01-02T05:50:37.308Z |

````json
[
  {
    "id": 1,
    "kind": "stub",
    "phase": "02",
    "file": "patches/jj-native-ignore.patch",
    "line": null,
    "description": "WorkingCopy::tree_copy_records returns no records until plan 02-02",
    "status": "fixed",
    "reason": "",
    "recorded_at": "2027-01-02T05:05:59.213Z",
    "resolved_at": "2027-01-02T05:50:37.308Z",
    "milestone": "v0.4.0"
  }
]
````
