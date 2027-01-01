---
phase: 01-contract
source: 01-REVIEW.md
---

# Phase 1: what happened to each review finding

| Finding | Severity | Disposition | What was done |
| --- | --- | --- | --- |
| WR-01 | warning | fixed | `2fdf556`: `mirror sync` reads the outbox before the mirror changes; the refusal script tests it |
| WR-02 | warning | fixed | `2fdf556`: both documents say "when they change separate lines" |
| WR-03 | warning | fixed | `037bfe5`: both workflows also run on a push to `develop` |
| IN-01 | info | fixed | `2fdf556`: the refusal script requires exactly 50 refused inputs |
| IN-02 | info | fixed | `037bfe5`: each way out first requires a conflict after the trigger |
| IN-03 | info | fixed | `037bfe5`: the scripts use their own `XDG_CONFIG_HOME` and unset `JJ_CONFIG` |
