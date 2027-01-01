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

**Try it:** [v0.3.1 pre-alpha release](https://github.com/o2alexanderfedin/slicevcs/releases/tag/v0.3.1) offers a qualified Linux x86-64 GNU binary, adding optional native-to-Git mirroring, standard Git ignore semantics and explicitly scoped remote transport to the earlier writable FUSE, local pools and lossless imported-history export. Use disposable test data only. It has the same features as v0.3.0 and adds missing third-party license texts. See the [v0.3.1](docs/releases/v0.3.1.md) and [v0.3.0](docs/releases/v0.3.0.md) release notes for exact evidence and limitations.

**Verified:** the [full-history Git import benchmark](docs/benchmarks/full-slicefs-history.md) independently checked 5,508 commits, 677 refs and 45,598 Git objects from a frozen SliceFS mirror, including actual mounted historical revisions. Integrated qualifications [#49](https://github.com/o2alexanderfedin/slicevcs/pull/49), [#55](https://github.com/o2alexanderfedin/slicevcs/pull/55), [#61](https://github.com/o2alexanderfedin/slicevcs/pull/61), [#69](https://github.com/o2alexanderfedin/slicevcs/pull/69) and [#70](https://github.com/o2alexanderfedin/slicevcs/pull/70) verified local multi-root pools, mounted editing, publication, imported Git round trips and a reproducible source bootstrap. These are trusted local tests, not a remote multi-tenant guarantee.

For evaluation, supported workflows, compatibility boundaries and contribution
entry points, see the [Adoption guide](docs/adoption.md). Product requirements,
architecture and tracked delivery gates are in the [PRD](docs/prd.md),
[technical architecture](docs/architecture.md) and [roadmap](docs/roadmap.md).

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

### Native snapshot selection

On the development branch (not the v0.3.0 binary), new local-disk SliceVCS
workspaces use optional root and nested **`.slicevcsignore`** files with
Git-style pattern semantics. With no native rules, arbitrary files are
eligible for automatic capture, including files ignored by `.gitignore`.
The latter belongs to Git workflows; it does not filter native capture.
Already tracked files remain tracked after a rule change. Use the native
`file track --include-ignored PATH` command to deliberately include an
ignored file, and `file untrack PATH` to stop tracking an already ignored path.
The default 1 MiB JJ auto-add limit is removed for new native workspaces;
explicit user-configured size limits remain available.

Existing local workspaces retain their earlier JJ ignore behavior until
`slicevcs native-ignore-enable` is run explicitly. The command changes the
local working-copy policy, not previously recorded snapshots. Projected
explicit writes and pooled staging remain explicit captures rather than
untracked-file scans. See the [native ignore design and migration
guide](docs/design/native-ignore.md) and [issue #87](https://github.com/o2alexanderfedin/slicevcs/issues/87)
for scope and qualification.

### Large monorepos and parallel engineering

A large monorepo should not need a full clone or physical checkout for each
engineer, CI job or AI coding agent. SliceVCS aims to expose the selected tree
through a lazy filesystem projection, share content across branches and create
independent workspaces without duplicating unchanged files. This is especially
interesting for code, build scripts, dependencies, generated outputs, binaries,
and test data in one versioned tree. Existing read-only and writable projection tests are local and do not establish
monorepo-scale performance or remote/multi-tenant isolation.

### Multi-root storage: independent repositories, shared content

SliceFS's multi-root model provides the basis for hosting many independent
repositories within a single versioned filesystem storage pool. Each logical
repository can have its own root, commit graph, branches, tags and lifecycle;
identical chunks can be shared across repositories as well as across revisions.
The goal is shared physical storage without forcing independent projects into
one monorepo or combining their histories. Repository identity, authorization,
retention and publication boundaries must remain separate even when content is
physically deduplicated. Native cross-repository pooling, simultaneous immutable pooled mounts and
independent local staging have passed trusted local qualification. Pooled
publication uses exclusive writer admission; production multi-tenant access
isolation and concurrent writable pooled mounts are not qualified.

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
| Repository roots | Independent histories and shared content pool qualified locally; production authorization boundaries planned |
| Working copy | Native read-only projection, staged CLI edits and bounded opt-in regular-file writable Linux FUSE qualified locally |
| Metadata | Stable revision/tree identities and durable publication; prototype metadata uses Jujutsu SimpleBackend |
| Replication and access | Planned authenticated references, missing-chunk transfer, retention and ACL enforcement |
| Interoperability | Full-history Git import and imported-history-only export; native-to-Git mirror with standard ignore and explicitly scoped one-way transport; stock Git is not a drop-in native client |

The native projection does not synthesize a Git object database. Jujutsu
supplies VCS behavior through its existing Rust extension points rather than
requiring SliceVCS to rewrite the entire CLI. Git interoperability is a
separate compatibility boundary, not a promise that every Git tool can read a
native SliceVCS repository today.

## Implementation status

- **Qualified in v0.2.0:** native local history, full-history Git import,
  immutable historical Linux FUSE mounts, shared trusted local multi-root
  pools, independent CLI staging and conditional publication; metadata diff,
  retention inventory and offline replay of stored executable bytes.
- **Qualified experimental editing:** opt-in bounded regular-file writable
  FUSE with stale-writer rejection, pinned old read handles and same-directory
  atomic rename/replace. Simultaneous immutable pooled views and independent
  staged writers are supported for the tested local configurations.
- **Qualified interoperability and onboarding:** export previously imported,
  unmodified Git history to a fresh bare Git repository, preserving object
  IDs and refs; reproducible pinned source bootstrap. Projection of new native
  commits to Git is available separately via the v0.3.0 native-to-Git mirror, with scoped remote transport and independently supervised workers; see the mirror guide below.
- **Later:** general writable POSIX conformance, concurrent writable pooled
  mounts, authenticated remote synchronization, production ACL enforcement,
  safe history-aware GC and representative scale/real-workload benchmarks.

Track the implementation in [epic #1](https://github.com/o2alexanderfedin/slicevcs/issues/1).
See [architecture](docs/architecture.md), [adoption guide](docs/adoption.md)
and [release notes](docs/releases/v0.3.0.md) for the acceptance boundaries.

## Build from source

Development is initially on Linux x86-64 with Rust 1.100.0.
The source bootstrap checks out pinned Jujutsu and SliceFS dependencies in
sibling directories; on development revisions containing native-ignore support,
it constructs a verified clean JJ commit from the exact upstream base and the
checked-in patch, only in a newly fetched private checkout. It never overwrites
mismatched or dirty existing checkouts.

```sh
git clone https://github.com/o2alexanderfedin/slicevcs.git
cd slicevcs
git checkout v0.3.1  # or develop for ongoing work
./scripts/bootstrap.sh --release
./scripts/bootstrap.sh --test
```

See [build guide](docs/build.md) for prerequisites and no-clobber behavior.
Linux mounted tests require an actual `/dev/fuse`, FUSE3 and appropriate
permissions; compiled code alone does not qualify mounted behavior.

### Example (disposable test repository only)

From the built workspace, use the absolute binary path:

```sh
BIN="$PWD/target/release/slicevcs"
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

The default projected mount remains read-only. Bounded writable projections
require an explicit opt-in; see [writable FUSE limitations](docs/design/writable-fuse-callbacks.md).
The Git importer and imported-history-only export are included, but existing
Git tools cannot read the native store directly.

Starting with v0.3.0, the optional native-to-Git mirror uses standard Git
ignore semantics by default. A new configured local mirror follows committed
.gitignore rules, preserves already tracked paths (including original imported
Git history), and can deliberately force-add arbitrary captured files:

```sh
slicevcs mirror configure /local/mirror.git --bookmark main
slicevcs mirror worker --once
# An independent full mirror includes all Git-representable committed paths:
slicevcs mirror configure /local/full.git --bookmark main --mode full
```

See the [Git-ignore and force-add guide](docs/design/source-mirror-projection.md)
for the explicit commit-bound `mirror add -f`, policy migration, restricted
operational scope and limitations. Mirroring is enabled by default but no
destination is inferred. Remote push needs separate explicit authorization.
There is no application-defined content/extension/secret filter; Git tracking
is a deliberate user choice. The rejected legacy source-only projection
cannot silently widen an existing mirror. See the [v0.3.0 release notes](docs/releases/v0.3.0.md) for evidence and limitations. The installed archive includes the optional foreground supervisor at `scripts/mirror-supervise.py`. There is no production
remote server, encryption or GC guarantee. Data retention and garbage
collection are distinct from cache eviction; native destructive GC and
operation-history pruning are deliberately refused until safe reachability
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
