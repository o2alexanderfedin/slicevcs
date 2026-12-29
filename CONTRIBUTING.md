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

All changes go through pull requests. The trusted base workflow validates
the source/target route and posts a target-specific check (`gitflow/main`
or `gitflow/develop`) on the proposed commit. GitHub branch protection is not enforced on this private repository under
the current account tier. Follow the route check and PR convention regardless;
do not bypass the validation workflow. When server-side enforcement becomes
available, require the respective status check and pull requests, disable
force pushes and deletion, and apply the protection to administrators. The check validates branch
routing, not code quality. Product CI gates and any additional required tests
remain separate and must pass before merge. Keep this private repository
private.

Release from a release branch after validation, tag the released commit,
then merge the release history back to develop. Never use a feature PR
directly against main. A hotfix starts from main and must also reach develop.
