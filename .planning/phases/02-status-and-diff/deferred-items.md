# Phase 2: Deferred items

Found during plan 02-01. Not changed.

- The stale-workspace message tells the user to run `jj workspace update-stale`.
  The program name in SliceVCS is `slicevcs`. The text comes from Jujutsu and
  was there before this plan.
- A `diff` form that reads file content (`--git`, `--stat`, `--tool`, default
  color output) can possibly fail with a missing-object error when
  `project-write` stages a file while the command runs. This comes from reading
  the code (the store reads its pack list when it opens). No test shows it.
  `status` reads no file content.

Found during plan 02-03. Not changed.

- `tests/git_mirror_supervisor.sh` failed once with "root re-enable failed"
  (run 53257931175, first attempt). The same commit passed on the second
  attempt. The cause was not looked for. The plan did not change mirror code.
