# <img src="docs/assets/slicevcs-logo.svg" alt="SliceVCS" width="480">

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

**SliceVCS is a general-purpose version control system built on the
[SliceFS](https://github.com/o2alexanderfedin/slicefs) content-addressed
filesystem and the [Jujutsu](https://github.com/jj-vcs/jj) version control
engine.** It is designed to version whole engineering workspaces, including
source code, binary artifacts, large datasets and dependencies, without
requiring a complete physical copy of every revision. Its architecture targets both
large monorepos and multiple independent repositories sharing one deduplicated
storage pool.

> Status: **early development / pre-alpha.** Implementation and qualification are underway. Do not store irreplaceable
> data or use SliceVCS in production yet.

**Try it:** [v0.1.0 pre-alpha release](https://github.com/o2alexanderfedin/slicevcs/releases/tag/v0.1.0) provides the initial read-only Linux FUSE prototype. Use disposable test data only.

**Verified since v0.1.0 (on `develop`, not yet released):** the [full-history Git import benchmark](https://github.com/o2alexanderfedin/slicevcs/blob/develop/docs/benchmarks/full-slicefs-history.md) preserved and independently checked 5,508 commits, 677 refs and 45,598 Git objects from a frozen SliceFS mirror, including actual mounted historical revisions. [Integrated qualification #49](https://github.com/o2alexanderfedin/slicevcs/pull/49) also verified independent local repositories sharing a deduplicated pool, staged edits, conditional publication and historical replay. This is a trusted local test, not a remote multi-tenant guarantee.

For evaluation, supported workflows, compatibility boundaries and contribution
entry points, see the [Adoption guide](docs/adoption.md).

## Why SliceVCS?

Traditional version control is optimized primarily for source trees and local
working copies. Git partial clone and sparse checkout can reduce these costs,
but very large repositories and binary-heavy, rapidly changing environments
still create difficult tradeoffs between materialization, network transfer,
history and storage.

SliceVCS takes a filesystem-first approach: common content is stored once,
revisions describe immutable trees, and a workspace can expose the selected
revision through a filesystem projection. The goal is to retrieve only the
data an application actually accesses while preserving normal engineering
workflows and meaningful version history.

**One commit can capture the true workspace state:** sources, build scripts,
lockfiles, generated files and compiled binaries, including build outputs
conventionally excluded from source-control commits. A historical snapshot
can restore the exact saved executable bytes alongside their source and build
inputs without requiring a rebuild. This is a design goal for a complete
workspace, not a guarantee that an independent rebuild is deterministic.

### Large monorepos and parallel engineering

A large monorepo should not need a full clone or physical checkout for each
engineer, CI job or AI coding agent. SliceVCS aims to expose the selected tree
through a lazy filesystem projection, share content across branches and create
independent workspaces without duplicating unchanged files. This is especially
interesting for code, build scripts, dependencies, generated outputs, binaries,
and test data in one versioned tree. Existing read-only projection tests do not
yet establish monorepo-scale performance or writable workspace isolation.

### Multi-root storage: independent repositories, shared content

SliceFS's multi-root model provides the basis for hosting many independent
repositories within a single versioned filesystem storage pool. Each logical
repository can have its own root, commit graph, branches, tags and lifecycle;
identical chunks can be shared across repositories as well as across revisions.
The goal is shared physical storage without forcing independent projects into
one monorepo or combining their histories. Repository identity, authorization,
retention and publication boundaries must remain separate even when content is
physically deduplicated. Native cross-repository pooling has passed trusted local qualification on
`develop`; these tests serialize backend lifetimes. Production multi-tenant
access isolation and concurrent writable mounts are not yet qualified.

Potential applications include:

- Large monorepos with code, build outputs and dependencies.
- Multi-root version control for independent repositories within a shared storage pool.
- AI-agent development with many independent, inexpensive workspaces.
- Versioned datasets, model artifacts and reproducible experiments.
- Build and release environments that can be inspected or rolled back without
  reconstructing the entire tree.
- Distributed collaboration over local or object-backed SliceFS stores.

These are target use cases, not performance claims or completed features.

## Architecture

### Why Jujutsu?

Google uses Jujutsu internally. The [upstream roadmap](https://www.jj-vcs.dev/v0.37.0/roadmap/#open-source-cloud-based-repos-server-and-daemon-process) describes Google's database-backed Jujutsu server and a local caching daemon. Google's [Jujutsu Dojo VS Code extension](https://github.com/jj-vcs/jj-dojo) also reports adoption by thousands of engineers inside Google. This is a concrete precedent for separating VCS semantics from physical storage.

SliceVCS applies that principle independently: Jujutsu provides the version-control engine, while SliceFS provides deduplicated content storage and filesystem projections. SliceVCS is not a Google product or an endorsed Google integration.

SliceFS already supports S3-backed storage; decentralized storage is planned
at the SliceFS layer. SliceVCS is responsible for authenticated version-root
publication and synchronization, not a replacement for either storage backend.
End-to-end remote SliceVCS qualification remains pending.

| Layer | Responsibility |
| --- | --- |
| VCS semantics | Jujutsu commit graph, changes, operation history and CLI |
| Content store | SliceFS content-defined chunking, immutable IDs and deduplication |
| Repository roots | Independent histories and shared content pool qualified locally on `develop`; production authorization boundaries planned |
| Working copy | Native read-only projection and staged CLI edits qualified on `develop`; writable FUSE qualification pending |
| Metadata | Stable revision/tree identities and durable publication; prototype metadata uses Jujutsu SimpleBackend |
| Replication and access | Planned authenticated references, missing-chunk transfer, retention and ACL enforcement |
| Interoperability | Full-history Git import qualified on `develop`; export and transport planned; stock Git is not yet a drop-in client |

The native projection does not synthesize a Git object database. Jujutsu
supplies VCS behavior through its existing Rust extension points rather than
requiring SliceVCS to rewrite the entire CLI. Git interoperability is a
separate compatibility boundary, not a promise that every Git tool can read a
native SliceVCS repository today.

## Implementation status

- **Experiment:** byte-identical historical reads via the SliceFS library;
  deduplicated binary content; persistent read-only logical working-copy
  projection and root switching without a materialized full tree.
- **Product foundation:** native repository format, fail-closed format
  validation, a dedicated CLI binary and read-only Linux FUSE projection;
  real Linux FUSE read-only qualification passed. No production durability claim.
- **Qualified on `develop` (unreleased):** full-history Git import and
  verification, fixed historical FUSE mounts, shared local multi-root pools,
  CLI staging, conditional ref publication, metadata diff, history-retention
  inventory and offline workspace replay ([qualification #49](https://github.com/o2alexanderfedin/slicevcs/pull/49)).
- **Implemented, qualification pending:** writable FUSE callbacks, concurrent
  immutable pooled views, durable signed proposals ([#55](https://github.com/o2alexanderfedin/slicevcs/pull/55)); atomic editor saves and conditional pooled
  staging publication ([#61](https://github.com/o2alexanderfedin/slicevcs/pull/61)).
- **Later:** concurrent writable pooled mounts, authenticated remote synchronization,
  production ACL enforcement, safe history-aware GC, Git export/transport and
  representative scale/real-workload benchmarks.

The repository tracks the implementation in
[epic #1](https://github.com/o2alexanderfedin/slicevcs/issues/1).
See [product foundation PR #17](https://github.com/o2alexanderfedin/slicevcs/pull/17)
for the qualification evidence. [Architecture](docs/architecture.md) records the architecture and acceptance gates.
Features not in a qualified release are not represented as shipped.

## Build the current development implementation

Development is initially on Linux x86-64 with Rust 1.100.0. The initial
product CLI is available on the release line after the foundation qualification.

Clone the three repositories into sibling directories. The pinned dependency
revisions currently used by the implementation are:

```sh
git clone https://github.com/o2alexanderfedin/slicevcs.git
git clone https://github.com/jj-vcs/jj.git
git clone https://github.com/o2alexanderfedin/slicefs.git
git -C jj checkout 7c41378fabc3603d72c4b77fc3ab77cc0aab1412
git -C slicefs checkout b09850e4621a3a94cf9fba5961dbd458a0e74359
cd slicevcs
git switch main  # release source; develop contains ongoing work
cargo build --locked -p slicevcs
cargo test --locked -p slicevcs
```

Linux FUSE runtime testing requires a functioning `/dev/fuse`, FUSE3 and
normal build dependencies. The exact resolved Cargo.lock is committed; the locked debug build and
Linux FUSE tests have passed. Release binary qualification is separate. The initial read-only mount is experimental.

### Example (disposable test repository only)

From the built workspace, use the absolute binary path:

```sh
BIN="$PWD/target/debug/slicevcs"
WORK=$(mktemp -d)
mkdir "$WORK/source"
cd "$WORK/source"
"$BIN" init-slice
printf 'version one\n' > hello.txt
"$BIN" commit -m "First version"
"$BIN" log
"$BIN" project-add "$WORK/projected"
cd "$WORK/projected"
"$BIN" project-read hello.txt
mkdir "$WORK/mount"
"$BIN" project-mount "$WORK/mount"
# In a separate terminal, inspect the mounted path; unmount when finished:
# fusermount3 -u "$WORK/mount"
```

The projected mount in the tagged release is read-only. The verified Git
importer is on `develop`, not included in v0.1.0. There is no production
remote server, encryption or GC guarantee. Data retention
and garbage collection are distinct from cache eviction; GC is deliberately
disabled for the initial SliceVCS repository format until history reachability
and recovery have been qualified.

## Contributing

Use [GitFlow](CONTRIBUTING.md): branch from `develop`, submit a pull request,
run relevant integrity and workload tests; release/hotfix branches target
`main`. See [AGENTS.md](AGENTS.md) for repository workflow instructions.
Issues and feedback are welcome; discuss substantial proposed changes before implementation.

## License

Original SliceVCS source and documentation are available, at your option,
under either:

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

SPDX: `MIT OR Apache-2.0`. Dependencies and any bundled third-party material
retain their own licensing terms. Jujutsu is Apache-2.0; SliceFS offers
MIT or Apache-2.0. Preserve applicable upstream copyright and license
notices when distributing a combined build. 
