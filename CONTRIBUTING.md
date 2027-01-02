# Contributing to SliceVCS

This repository uses GitFlow. `main` is the release branch; `develop` is the
integration branch. Do not commit directly to either branch.

| Source branch | PR target |
| --- | --- |
| `feature/*`, `bugfix/*`, `fix/*`, `docs/*`, `chore/*`, `test/*`, `perf/*`, `refactor/*` | `develop` |
| `experiment/*`, `product/*` (existing development streams) | `develop` |
| `release/*` (branched from develop), `hotfix/*` (branched from main) | `main`, then backmerge to `develop` |
| `main` | `develop` only for a release backmerge |

Initialize a local clone with `bash scripts/init-gitflow.sh` (requires the
`origin/main` and `origin/develop` refs). This configures local GitFlow
branch names and prefixes without switching branches, modifying worktrees,
or installing tools. Normal Git commands or a GitFlow implementation both work.

All changes go through pull requests. The ordinary read-only pull request
workflow checks source/target routing using the event metadata and reports
the `Validate GitFlow` job result. It does not check out pull request code,
request a write token, or use secrets. External fork contributions should be
reviewed and brought into an appropriate maintainer integration branch.
A GitHub ruleset enforces this on `main` and `develop` for everyone, with no
bypass: changes need a pull request with a merge commit and a passing
`Validate GitFlow` check, and force pushes and deletion are blocked. Because of
this, open a pull request instead of using `git flow ... finish`, which merges
locally and cannot be pushed. The route check is not tamper-proof against
changes to the workflow itself. Product CI gates and any additional required tests remain separate
and must pass before merge. Do not include secrets, internal infrastructure logs or employer data.

Release from a release branch after validation, tag the released commit,
then merge the release history back to develop. Never use a feature PR
directly against main. A hotfix starts from main and must also reach develop.

## Getting involved

Start with the [adoption and readiness guide](docs/adoption.md) to identify what
is already qualified, what is under development, and which validation gates
are still open. Reproduce issues with small disposable or public fixtures and
include the exact version and observed result. Contributors should not need
access to any private runner or employer data. A GitFlow route check verifies
routing only; it does not establish software correctness. Keep the original
history independently recoverable when testing migration.

For easier source builds and packaging, see [#65](https://github.com/o2alexanderfedin/slicevcs/issues/65).
