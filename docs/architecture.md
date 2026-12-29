# SliceVCS architecture and delivery gates

Status: implementation started, 2026-12-29 UTC. Epic #1; architecture #6.
The experiment in #16 established actual byte-identical historical reads via
SliceFS chunk manifests and a read-only projected WorkingCopy over three
revision roots. The code in this product branch is derived from that experiment
and passed independent qualification of the native format, exact historical
content, and real read-only Linux FUSE (including root switch and old open
handle semantics). Linux FUSE runtime is a distinct gate; a CLI-only
projection pass is not a kernel mount pass.

## Decision and boundaries

Use upstream Jujutsu as the *semantic engine* through its Rust library and
CliRunner/Backend/WorkingCopy extension points. Keep a separate SliceVCS
binary rather than reimplementing the Git or Jujutsu CLI. SliceFS remains
the single content-addressed chunk store. No synthetic .git objects in the
mounted tree, no materialized whole checkout for native projections and no
requirement to clone all data.

| Layer | Responsibility | Initial implementation |
|---|---|---|
| CLI and workflows | Commands, histories, bookmarks, conflicts, replay | Jujutsu CLI |
| Revision graph | Commit/change/tree IDs, operation log and views | Pinned Jujutsu; temporary SimpleBackend metadata |
| Content | Immutable tagged manifest IDs; streaming I/O and dedup | SliceFS content::Stream/Reader and ChunkStore |
| Workspace | Baseline immutable tree, overlay, publication, old handles | Read-only projected WorkingCopy + FUSE adapter |
| Storage format | Explicit version, compatibility and migration | SliceVCS-owned format marker; no implicit conversion |
| Remotes and policy | Authenticated identity, ref CAS, reachability, ACL enforcement | Not implemented; never expose raw chunks to untrusted users |

The interim Jujutsu SimpleBackend is a testing implementation; it is not the
production metadata design. Replace it behind the same Backend trait before
claiming durability or large-monorepo scale. Object identity includes exact
immutable content, not mutable app settings. Git object IDs and native IDs are
not interchangeable. Git-compatible transport/export is a separate adapter
with measured behavior; stock `git` does not automatically use our backend.

## Milestone 0: repository product foundation (this branch)

Root Cargo workspace, crate and command entry point `slicevcs`, separate
backend, format and projection modules; pinned Jujutsu and SliceFS source
revisions. SHA-verified private runner mirror and tests. Native backend name
`slicevcs-content-v1`, separate from the spike's backend name. Marker records
version 1, content and metadata representations, GC disabled. The marker
is atomically persisted only after storage setup and content sync; no overwrite.
Opening an unknown, missing or incomplete marker/component fails before opening
the chunk store. No compatibility claim with normal SliceFS FS stores, Git
repositories or the prototype. Marker validation is a trusted-local-filesystem
guard, **not** an authorization mechanism against a malicious local process.

Byte reads are bounded, projection state decoding is bounded and unknown fields
are refused. File chunks are flushed before returning a manifest ID. This does
not establish end-to-end commit crash durability because the metadata backend
and operation log persist separately. A failed initial setup may leave an
incomplete directory; do not automatically recreate or delete it.

## Implementation sequence and acceptance gates

1. **Local product foundation (#6, #12).** Versioned contract and CLI/package
   boundary, reproducible lockfile, format tests, existing history and projection
   smoke. No production use. Verify missing/unknown markers do not mutate a
   store; wrong component fails closed; old revision bytes round-trip exactly.
2. **Writable projection (#4, #12).** Integrate actual FUSE read/write via
   SliceFS native metadata and journal, not a whole working copy scan. Define
   durable per-workspace overlay, dirty/deleted/renamed path set, immutable root
   on checkout, snapshot at WAL boundary and conflict handling. Pin old
   open handles; support concurrent reads and independent workspace overlays.
   Fail rather than silently drop uncommitted data. Compare against ordinary
   Jujutsu/Git checkout + indexed status in a real repository. FUSE must pass
   real system calls; no skipped gate counts as success.
3. **Durable metadata and retention (#2, #3, #15).** Replace SimpleBackend with
   content-addressed metadata with atomic publication and reference closure.
   Commit/operation/view publication follows durable objects. Native history,
   operation undo, bookmarks, tags, active workspace roots, pending operations
   and open readers form GC roots. GC remains explicitly disabled until their
   reachability is verified by interrupted and concurrent writer tests. Cache
   eviction is not history deletion. Keep engine and VCS history independent
   of current projected root. Crash between object persistence, ref CAS and
   local state publish must recover old or new valid state; never a missing link.
4. **Local VCS semantics (#4, #11, #10).** Reuse Jujutsu graph, merge and
   operation semantics; test deterministic binary conflict representation,
   divergent branches, rebase, undo, cherry-pick, rename, and no-op snapshot.
   Establish explicit conflict projection and metadata semantics. Support no
   more native POSIX metadata than is actually represented; UID/GID, xattrs,
   non-UTF8 names, hard links and special files require product decisions.
5. **Distributed service and security (#9, #5, #8, #14).** Model signed
   immutable revision announcements and author-specific ref namespaces
   (Radicle-inspired, not tied to IPFS or Git object storage). Verify signed
   publication, CAS against expected previous head, authorization and audit.
   Fetch only missing authorized chunks; discovery is not permission. ACL
   integration with SliceFS #704 must cover historical roots, direct object
   lookup, cache trust domains, revocation, and denial on uncertain policy.
   No shared production service before negative security and concurrent
   publication tests pass. Start with two trusted isolated clients; no secrets,
   production data or public endpoint.
6. **Interoperability (#13) and workloads (#7).** Git import/export or gateway
   with exact Git IDs and observable CLI/IDE behavior where promised; never
   fake compatibility by projecting .git/objects. Verify large-tree switch,
   lazy reads, changed-path status, write overlay, clone/fetch byte economics,
   retained versions and failure recovery on representative public fixtures.
   Measure real user outcomes and compare with appropriate existing products.

## Acceptance discipline

No silent test skipping or substituted baseline. Every issue records exact
revisions, runnable tests, observed evidence and remaining limitations.
Use the owner's Mac Pro GitHub dispatcher with the established Linux container
isolation; actual mount support is preflighted and separately required for
FUSE qualification. Keep runner mirror/infrastructure logs private. Do not publish
production credentials or change SliceFS public API without a separately scoped
upstream task. Product readiness requires independently demonstrated correctness,
crash recovery, security and scale, not just successful compilation.

### Whole-workspace snapshot requirement

Version all deliberately selected workspace files, including source, build
scripts, generated artifacts, compiled binaries, executable metadata and
lockfiles together. Verify actual captured bytes across two rebuilt versions;
never equate a source snapshot or a build recipe with the exact binary
snapshot. Full Git history migration plus the augmented-workspace benchmark
is specified in #26.
