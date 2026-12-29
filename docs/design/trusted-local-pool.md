# Trusted-local native content pools (experimental)

This is a first implementation slice of #35, not a multi-tenant security
feature. A pool is an explicitly created local directory shared by independent
native SliceVCS repositories within one mutually trusted principal domain.
Each repository still has its own Jujutsu commits, trees, operation log,
bookmarks, workspaces and separate metadata. The existing SliceFS
`ChunkStore` holds the immutable file manifests and chunks for all members.

## Try it with disposable data

    BIN=/absolute/path/to/slicevcs
    mkdir /tmp/example-alpha /tmp/example-beta
    "$BIN" pool-init /tmp/example-pool
    (cd /tmp/example-alpha && "$BIN" init-slice --pool /tmp/example-pool)
    (cd /tmp/example-beta && "$BIN" init-slice --pool /tmp/example-pool --packed-trees)

Existing native v1/v4 repositories are unchanged. New pooled v5/v6 formats
respectively keep separate simple/packed tree metadata; old binaries reject
the unknown markers. No implicit migration or pooled Git import exists.
Independent commit IDs and ordinary Jujutsu history lookup stay repository
local. This is not a shared VCS history and no raw content API is exposed to
untrusted callers.

## Fail-closed local binding

The pool contains an immutable versioned marker with a random 256-bit ID,
a chunk-store directory, a lease file and a member registry. Each independent
repository publishes a separate random 256-bit ID and the identical member
binding in both its metadata directory and the registry. The canonical
absolute paths, pool ID and member registration must match. A copied link,
missing pool/member, symlink substituted for a layout component, unknown
format, or conflicting local chunk store fails rather than opening a different
store or initializing a fallback. The pool and member workspaces may not be
nested. Metadata is atomically published with no-clobber and sync; the VCS
marker is last. Failed initialization may leave unreferenced registrations;
there is no automated reclaim.

For this tranche a nonblocking exclusive filesystem lease is held for the
entire pooled backend lifetime, including detached payload read streams.
A second concurrent command or mount fails with a busy error rather than
making any claims about concurrent open writers or cross-process visibility.
This deliberately trades parallelism for an explicit safety boundary pending
qualification of independent writer leases and read publication. Use each
pooled member sequentially. Pool paths are intentionally not relocatable.

The registry is **not** an ACL, cryptographic capability or hostile-user
boundary. A process able to read or alter the pool filesystem can inspect or
modify raw content. Do not pool mutually untrusted repositories, grant direct
access to the storage directory, copy/rewrite member bindings, move a live
pool, use a remote store, or invoke SliceFS's standalone GC on the pool.
SliceVCS GC remains disabled. Authorization and per-repository reachability,
reference publication, retention and distributed transport remain separate
work; do not treat a trusted-host test as production isolation.

## Qualification

`tests/multi_root_pool.sh` initializes two independent pooled repositories
and two standalone controls, writes the same deterministic incompressible
4 MiB payload, verifies exact recovered bytes, physical chunk-store size
growth for the duplicate and separate commit histories, and checks that an
independent update preserves old snapshots. It also verifies missing-pool
failure without a fallback. Unit tests exercise distinct binding IDs,
one-session lease exclusion, copied/missing registration and symlink
failures. The fixture reports measured bytes; do not claim a deduplication
ratio until actual qualification. FUSE, concurrent writers, power-loss
durability, ACL, lifecycle deletion and GC are not qualified here.
