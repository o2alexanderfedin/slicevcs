# Evaluation and adoption guide

SliceVCS is pre-alpha. Use disposable data, not the only copy of a repository,
and do not deploy it to production. The project is deliberately explicit about
feature readiness; a merged development feature is not automatically a feature
of a published binary.

## Choose the right entry point

- **Try the current release:** [v0.1.0](https://github.com/o2alexanderfedin/slicevcs/releases/tag/v0.1.0).
  Linux x86-64, read-only FUSE; follow the disposable repository example in
  [README](https://github.com/o2alexanderfedin/slicevcs#example-disposable-test-repository-only).
- **Evaluate the architecture:** see [the architecture](architecture.md) and
  the [frozen full-history benchmark](https://github.com/o2alexanderfedin/slicevcs/blob/develop/docs/benchmarks/full-slicefs-history.md).
  The latter uses public SliceFS history with actual independent checks and FUSE mounts.
- **Contribute:** build and test the current development branch with the pinned
  dependencies and [contribution guide](../CONTRIBUTING.md). Start with a
  reproducible issue or a small test fixture, not private production data.

## Readiness matrix (2026-12-29)

| Capability | Status | Evidence / remaining gate |
| --- | --- | --- |
| Native local history, historical read-only Linux FUSE | Tagged v0.1.0, pre-alpha | [Release](https://github.com/o2alexanderfedin/slicevcs/releases/tag/v0.1.0) |
| Import from a frozen complete SHA-1 Git mirror | Qualified on develop, unreleased | [#34](https://github.com/o2alexanderfedin/slicevcs/pull/34), [#49](https://github.com/o2alexanderfedin/slicevcs/pull/49), 5,508 commits, 677 refs, 45,598 objects |
| Independent local repositories sharing one pool; CLI staging and conditional local ref publication | Qualified on develop, unreleased | [#49](https://github.com/o2alexanderfedin/slicevcs/pull/49); trusted local store, serialized backend lifetimes |
| Writable FUSE, concurrent immutable pool views, durable signed proposals | Draft, runtime qualification pending | [#55](https://github.com/o2alexanderfedin/slicevcs/pull/55) |
| Editor-style atomic saves and conditional pooled stage publication | Draft, runtime qualification pending | [#61](https://github.com/o2alexanderfedin/slicevcs/pull/61) |
| Git export, Git-speaking tools, IDE/CI integration | In progress / planned | [#13](https://github.com/o2alexanderfedin/slicevcs/issues/13), [#12](https://github.com/o2alexanderfedin/slicevcs/issues/12); no blanket compatibility |
| Concurrent independent writable FUSE workspaces, remote synchronization, content and history authorization, safe destructive GC | Not production-qualified | [#35](https://github.com/o2alexanderfedin/slicevcs/issues/35), [#9](https://github.com/o2alexanderfedin/slicevcs/issues/9), [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14), [#3](https://github.com/o2alexanderfedin/slicevcs/issues/3) |
| One-command reproducible build / contributor onboarding | In progress | [#65](https://github.com/o2alexanderfedin/slicevcs/issues/65) |

The native storage engine is SliceFS. It already has an S3 backend, and a
decentralized backend is planned; availability of that storage layer does not
imply authenticated remote SliceVCS collaboration has been qualified.

## What to compare

For source-only repositories, Git's compact delta packs are a demanding
baseline. The frozen history study reports both allocated and apparent sizes,
raw canonical objects, and actual mounted correctness. On that workload the
qualified compact native layout still uses more physical space than Git packs.
This is not a claim that SliceVCS beats Git for ordinary repositories.

The strongest evaluation is an actual mounted workspace that includes binary
artifacts and build outputs: time to first test, allocated bytes across many
revisions and independent workspaces, cold and warm reads, network requests,
exact historical executable bytes and output, editing/atomic-save behavior,
conflicting publication and recovery. Measure against Git worktree, partial
clone/LFS and relevant projected or CoW filesystem baselines; record failures
and adverse results, not merely wins. The benchmark plan is [#7](https://github.com/o2alexanderfedin/slicevcs/issues/7).

## Compatibility boundaries

Native SliceVCS does not expose a synthetic .git object database. A stock Git
client, Git-only IDE integration, or a tool that parses .git directly is not
automatically compatible. The Git interoperability roadmap starts with exact
export of imported objects to a fresh real Git repository, then deterministic
new native-to-Git mappings, then an authenticated Git transport bridge.
A conventional Git client may still materialize its checkout. Native projected
workspaces use the SliceVCS/Jujutsu interfaces; normal tools that just read the
filesystem may use the read-only mount without knowing its VCS format.

## Operational and maintenance risk

This is a young project; it does not yet have an established independent
maintainer community, support SLA, or production track record. Reproducible
builds, recorded qualifications, a documented storage/VCS interface and
small reviewable changes reduce dependency on undocumented maintainer
knowledge, but do not remove the bus-factor risk. New contributors are welcome.
Use GitFlow; keep test fixtures public or synthetic, and describe exact
versions and observed outcomes. Do not include secrets, private repositories,
customer files, or sensitive diagnostic logs in a public issue.

A migration should keep the original repository independently recoverable
until the exported/retained history has been independently verified. GC must
stay disabled where reachability, shared-root retention and recovery have
not been proven. The release criteria for daily and production use are
tracked in [#7](https://github.com/o2alexanderfedin/slicevcs/issues/7).
