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

Ordinary pooled commands retain a nonblocking exclusive filesystem lease for
the entire pooled backend lifetime. An explicitly immutable view may instead
hold shared admission:

    (cd /tmp/example-alpha && "$BIN" mount-pooled-revision FULL_NATIVE_COMMIT_ID /tmp/existing-empty-mount)

Multiple such views may coexist across independent repositories or revisions;
**all** ordinary pooled commands continue to be excluded until the final
reader (including any detached stream) exits. This is not simultaneous
writer/reader publication or concurrent write support. Busy opens fail rather
than wait indefinitely. Pool paths are intentionally not relocatable.

The dedicated mount does not use Jujutsu's generic workspace/repo loader:
the pinned default index loader can rebuild/reinitialize files on a missing
or corrupt index. Instead it reads the simple op-head and operation/view
stores directly without reconciliation, follows parent edges from the
single current published operation's visible commit heads, and verifies
the selected immutable root. It deliberately refuses even existing raw local
commit IDs that are not reachable from those visible heads. This is narrower
than the ordinary index-based mount; abandoned commits reachable only via
old operation history are not exposed by this path. Traversal is bounded
by `--max-commits` (default 100,000, maximum 1,000,000). No index repair or
workspace snapshot is performed.

The read-only backend is not registered as a general Jujutsu factory. Its
file, symlink, copy, tree and commit write methods all fail; GC remains
disabled. The content front is pinned SliceFS's `read_only_dir`
(`Reader::open_all`), with private temporary scratch outside the pool.
The pinned SharedDir creates missing layout components and lock files, so
the immutable path checks all required spaces and regular lock files under
the shared pool lease first. Existing lock files are used by the engine;
no repair is attempted. This safety model applies only to cooperating local
processes, not external modification or external SliceFS collectors.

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

The additional `tests/pooled_immutable.sh` fixture runs the same pooled base
fixture with isolated scratch, then starts three independent actual FUSE
views (two roots, two revisions in one root), validates exact bytes and
read-only mount flags, rejects foreign/short IDs and invalid budgets, checks
that ordinary pooled commands promptly fail during any reader lifetime, and
compares complete metadata/pool file hashes before, during and after the
mounts. It confirms exclusive admission resumes after all unmounts. Unit
fixtures also exercise shared read admission, missing-lock failure without
repair, rejected mutations, and detached streams retaining the read lease.
These are new unqualified gates, not measured or shipped behavior.
