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
physically deduplicated. Native cross-repository pool integration and access
isolation are planned, not qualified features of the initial release.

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

| Layer | Responsibility |
| --- | --- |
| VCS semantics | Jujutsu commit graph, changes, operation history and CLI |
| Content store | SliceFS content-defined chunking, immutable IDs and deduplication |
| Repository roots | Planned independent histories and authorization boundaries sharing a physical content pool |
| Working copy | Native projected view with an explicit revision root; writable overlay planned |
| Metadata | Stable revision/tree identities and durable publication; prototype metadata uses Jujutsu SimpleBackend |
| Replication and access | Planned authenticated references, missing-chunk transfer, retention and ACL enforcement |
| Interoperability | Planned Git import/export and transport; stock Git is not yet a drop-in client |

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
- **Next:** writable overlays, durable journals, change-set snapshots,
  conflict handling and native metadata/operation retention; full-history Git import.
- **Later:** multi-root repository pooling, distributed synchronization, ACLs, interoperability and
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

The projected mount is read-only. There is no supported migration,
production remote server, encryption or GC guarantee. Data retention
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
