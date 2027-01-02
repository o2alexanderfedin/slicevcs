# SliceVCS — Technical architecture (4+1)

**Scope:** general-purpose VCS built on a versioned filesystem.  
**Maturity:** pre-alpha. This is the architecture baseline and target design, not a claim of production readiness. [PRD](prd.md) defines requirements; [Roadmap](roadmap.md) orders work; [Adoption](adoption.md) tracks evidence and limitations.

## Context and architectural decisions

SliceVCS is independently built on pinned [Jujutsu](https://github.com/jj-vcs/jj) and [SliceFS](https://github.com/o2alexanderfedin/slicefs). The product boundary is the VCS and its policies, not a new chunk store, Git implementation, kernel filesystem, or agent scheduler. Google uses Jujutsu internally, including a [database-backed server and caching daemon](https://www.jj-vcs.dev/v0.37.0/roadmap/#open-source-cloud-based-repos-server-and-daemon-process) and [Dojo's reported adoption at Google](https://github.com/jj-vcs/jj-dojo). That is evidence that upstream VCS semantics can be separated from storage, not an endorsement or integration with SliceVCS.

- Reuse `jj_cli::CliRunner`, the `jj_lib::Backend` trait, `StoreFactories`, and `WorkingCopy`/factory extension points. Native content IDs are not Git IDs. Do not synthesize a fake `.git/objects` view or imply unmodified stock Git supports the native store.
- Use SliceFS library interfaces for content-defined chunking, immutable file manifests, deduplication, verified reads and backed storage. SliceFS's format-11 stores are not directly interchangeable with the separate SliceVCS native repository format. No implicit migration.
- Commit/tree/content identity is immutable; repository/root identity, publication authority, operation history, cache policy and access policy are separate. Share physical content only within an allowed trust domain.
- Maintain the semantic/source adapter boundary ([#6](https://github.com/o2alexanderfedin/slicevcs/issues/6)). Preserve the existing lockfile and dependency pins. Qualify exact source, not a nearby branch. Use real mounts; no mocked or skipped FUSE gate.

Legend for diagrams: **Current** = implemented architecture including qualified development components; **Target** = planned integration, dashed arrows where applicable. Individual design notes document local contracts; current tagged support is narrower.

### Prior art and scope of the claim

Rational ClearCase [dynamic views using the MVFS](https://www.ibm.com/docs/en/clearcase/11.0.0?topic=views-about-types) are a concrete precedent for exposing version-selected files directly through a filesystem. ClearCase also records build configuration information and supports reuse/management of [derived objects](https://www3.software.ibm.com/ibmdl/pub/software/rational/web/datasheets/version6/clearcase.pdf); SliceVCS does not claim to invent versioned views, build artifact retention or binary VCS. Our verified specific result is a Jujutsu-native captured workspace tree exposing its corresponding saved executable and source together in a real mounted offline A→B→A replay, without rebuilding that executable ([fixture report](benchmarks/whole-workspace-replay.md)). This is a snapshot of actual bytes/metadata, not proof of reproducible builds or provenance. Large/binary file and monorepo benefits remain workload hypotheses until matched qualified results.

## View 1 — logical (functional decomposition)

```mermaid
flowchart TD
    TOOL["CLI / native VCS operations"] --> JJ["Jujutsu CLI and repo semantics"]
    APP["Editor / build / test / ordinary file tools"] --> FU["Linux FUSE projection"]
    JJ --> WC["Projected WorkingCopy + staged root"]
    FU --> WC
    JJ --> SB["SliceBackend implements Backend"]
    WC --> SB
    SB --> META["Commit, tree, symlink and conflict metadata"]
    SB --> SF["SliceFS ChunkStore + manifest Stream / Reader"]
    SF --> LOCAL["Local disk, trusted content pool"]
    GIT["Ordinary Git repository"] --> BR["Explicit Git import / export boundary"]
    BR --> JJ
    BR --> SF
    JJ -.-> POLICY["Target: mediated ref, remote and authorization service"]
    POLICY -.-> SF
    SF -.-> OBJ["Target integration: object-backed / decentralized SliceFS"]
```

| Component | Responsibility and invariant |
| --- | --- |
| `CliRunner` and Jujutsu graph | Reuse upstream commit/change IDs, ordered parents, operation history, repo view and bookmarks, merge/replay vocabulary; qualify actual semantics separately ([#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#10](https://github.com/o2alexanderfedin/slicevcs/issues/10), [#11](https://github.com/o2alexanderfedin/slicevcs/issues/11)). |
| `SliceBackend` | Implements Jujutsu `Backend` via pinned SliceFS `content::Stream`, `content::Reader`, `ChunkStore`, `ObjectKey`; content sync precedes returned file manifest ID. Under the current implementation, SimpleBackend owns commit/symlink/conflict metadata; tree records may use a binary packed arena. Not a production metadata/durability proof. |
| Projection and mounted path | `project-add` and WorkingCopy factory register persistent native projected root state. Range reads use the file manifest rather than a materialized checkout; normal application file operations use FUSE. Writable mode is opt-in, staged immutable roots, not a general POSIX writable store. |
| Native store and pooling | Explicit marker and backend name `slicevcs-content-v1`; versions 1/4 standalone simple/packed trees, 5/6 pooled simple/packed trees. Distinct repo/root graph and metadata; common immutable chunk pool. Markers and member registry fail closed on invalid inputs, not an authorization guard against malicious hosts. |
| Ref publication and policy | Trusted-local operation-generation/bookmark CAS, separate signed-proposal mechanism, later one mediated authorization/publication boundary. |
| Git adapter | `git_source.rs`, `git_import.rs` preserve original object/ref mappings. Import to new native store, verify independently; qualified development exact imported-history-only export. `native_git.rs` maps a configured published bookmark, persists mappings and refuses divergent refs; local worker and scoped remote are develop features. The [Git-ignore projection](design/source-mirror-projection.md) uses committed rules/parent tracking, exact force-add intents and versioned cache identity; explicit full mode retains all Git-representable files. Actual endpoint qualification remains distinct. |

Detailed local boundaries: [writable staging](design/writable-projection-staging.md), [writable callbacks](design/writable-fuse-callbacks.md), [packed trees](design/packed-tree-metadata.md), [trusted pool](design/trusted-local-pool.md), [conditional refs](design/conditional-ref-publication.md), [retention inventory](design/history-retention-inventory.md).

### Storage schema and identities

| Data | Current placement / future boundary |
| --- | --- |
| File content | Immutable content-addressed SliceFS chunks and SFM1 manifests; chunk identity is not access authority. |
| VCS metadata | Repository-local Jujutsu commit records, operations, view/index, tree metadata (simple or binary packed), conflicts and symlinks. No shared DAG when two roots dedup chunks. Production metadata/index and crash-consistent publication are design gates. |
| Working copy | Native `.jj` control directory and persistent bounded projection state, v1 read-only / v2 writable staged root, operation ID. A root switch does not rewrite a whole checkout. |
| Git compatibility | Original SHA-1 identity and sidecar raw metadata/ref mapping for captured imports; ordinary Git pack format is not SliceFS chunk format. |
| Multi-root | Stable random repository/pool identities and matched member bindings (canonical paths); all ordinary pooled commands take nonblocking exclusive lease; only specialized immutable views use shared admission with private scratch. Not a hostile-process security boundary. |
| Policies | Trust-domain/session/current-generation scope, not part of content hash. Current evaluator and proposal checkpoint are local primitives. Durable policy authority, ACLs, audit and credentials belong to a future control plane. |

Unknown/missing/incomplete store markers fail before chunk-store opens; no overwrite or automatic cleanup/reinitialization of unsafe state. Sync on write alone does not imply atomic multi-component commit, power-loss recovery, compatibility with arbitrary filesystem metadata, or full POSIX support.

## View 2 — process (runtime, synchronization and failure)

### Native automatic capture and ignore policy

The native local-disk policy and final-owner pool lease correction were qualified on develop in #90 and #92. The v0.3.2 release path requires genuine Linux FUSE in both tree layouts and all optimized mirror fixtures against the same binary that is packaged; the feature does not alter the explicit staged/mounted capture model or legacy migration boundary.

New local native workspaces use a versioned local Jujutsu working-copy factory,
`slice-local-ignore-v1`, not the legacy `local` factory. Its existing
directory snapshot traversal uses the Git-compatible matcher with the
per-directory name `.slicevcsignore`, not `.gitignore` or global Git ignore
patterns. Tracking, sparse fallback, explicit force tracking, filesystem
monitor subtree invalidation and immutable commit storage retain upstream
semantics. The native factory removes only the implicit JJ 1 MiB size
default and honors explicit user size settings. The policy is workspace
metadata, not a new SliceFS storage format or a reason to rewrite history.

Legacy workspace migration locks the working copy, resets its old filesystem
monitor clock and atomically records the new working-copy type without a
snapshot. Older binaries refuse the unknown type; migration must be done
with other clients stopped. Explicit staged or mounted projected writes
continue to publish the exact selected immutable root; ignore rules do not
silently discard an explicit staged edit. Native capture and Git projection
are distinct. See [native ignore design](design/native-ignore.md) for scope,
dependency provenance and acceptance tests.

### Scenario A: lazy view and immutable generations

```mermaid
sequenceDiagram
    participant A as Application
    participant F as FUSE
    participant W as WorkingCopy / root
    participant B as SliceBackend
    participant C as SliceFS
    A->>F: open path
    F->>W: resolve current immutable tree
    W-->>F: pinned generation and file ID
    A->>F: read range
    F->>B: read specific file ID and range
    B->>C: verified manifest / necessary chunks
    C-->>A: exact requested bytes (via backend and FUSE)
    Note over W,F: Later root switch does not rebind old open read handles
```

Immutable read handles pin their root; a valid new open sees the selected current root. Native projection is not Git index materialization. Standalone writable roots may observe an independent CLI publication that added chunks visible only on a fresh read inventory. The integrated `#55` correction allows fallback **only after typed Missing** through private `read_only_dir` front, preserving original writer/lock/CAS and pooled lease; corruption and generic I/O fail. No fallback across pooled admission.

### Scenario B: bounded local file edit and stage

```mermaid
sequenceDiagram
    participant E as Editor
    participant F as Writable FUSE / CLI staging
    participant W as Workspace mutation lock
    participant S as SliceFS and metadata
    participant J as Jujutsu
    E->>F: edit with opened generation
    F->>W: validate expected root and operation ID
    alt Stale generation
        W-->>E: ESTALE / explicit refusal (reopen)
    else Valid regular-file edit
        W->>S: write touched file, sync content and tree
        S-->>W: candidate immutable tree
        W->>W: CAS and sync projection state
        W-->>E: staged callback success
        Note over W,J: Overlay remains until snapshot / commit finish
        J->>W: snapshot staged root under lock
        J->>J: publish normal Jujutsu operation
        J->>W: finish projection state against operation
    end
```

Bounded regular files only: current callback stages the complete touched file, maximum 64 MiB touched file / 8 MiB individual write request, includes create, append, truncate, unlink and zero extension. Require `FUSE_ATOMIC_O_TRUNC` for writable mounts, fail unsupported rather than rebinding stale writer. Explicit read-only mounts reject writes; unsupported metadata/namespace operations refuse. `#61` adds same-directory regular-file rename/replace (editor safe-save), not arbitrary directory/cross-directory rename, symlink, chmod/chown, mmap writeback, ACL/xattr, hardlink or special-file support. Old handles remain pinned; stale writes fail even after unrelated generation changes. The qualified path is a bounded staging correctness path, **not** optimized random-write amplification or power-loss-atomic filesystem. A crash after Jujutsu operation publication but before projection state finish remains a separate recovery boundary ([#3](https://github.com/o2alexanderfedin/slicevcs/issues/3), [#12](https://github.com/o2alexanderfedin/slicevcs/issues/12), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15)). Preserve staged data, refuse unknown/conflicting state.

### Scenario C: pooled staging, publish and recovery

```mermaid
flowchart LR
    RA["Repo A, independent history"] --> P["Trusted immutable chunk pool"]
    RB["Repo B, independent history"] --> P
    IA["Immutable view A: shared lease"] --> P
    IB["Immutable view B: shared lease"] --> P
    OA["Private overlay A"] --> IA
    OB["Private overlay B"] --> IB
    OA -.-> PUB["Conditional publisher: exclusive admission"]
    OB -.-> PUB
    PUB --> RA
    PUB --> RB
```

An immutable pooled mount holds shared admission for its lifetime, including detached streams; it cannot mutate the backend or enforce auth. Private independent stage directories retain edits without mutating the base. Pooled conditional publication in `#61` requires release of shared admission, exclusive ordinary open, exact base and expected ref/operation validation, and creates one child revision; conflicting/stale or busy publication fails and preserves the stage. Not simultaneous general writable and immutable pooled mounts, nor concurrency across hostile processes.

Local `ref-state` / `publish-ref` compare the full expected operation and head to prevent ABA. Qualify one winner; losing staged immutable objects are retained. Native ordinary Jujutsu operations may diverge from conditional interface, so remote service must mediate all publication. Existing receipt supports immediate idempotent retry of still-current publication, not a global retry index. If head replacement is interrupted, multiple heads fail closed; no implicit reconciliation or durability across metadata stores. See [local ref publication](design/conditional-ref-publication.md).

## View 3 — development (modules, owned responsibilities, verification)

```mermaid
flowchart TD
    MAIN["main.rs: executable / command dispatch"] --> BP["backend.rs, store_format.rs"]
    MAIN --> PROJ["projection.rs, projection_fuse.rs"]
    MAIN --> POOL["pool.rs, pooled_revision.rs, pooled_overlay.rs"]
    MAIN --> META["packed_trees.rs, metadata_diff.rs, retention.rs"]
    MAIN --> GITMOD["git_source.rs, git_import.rs, gitlink_tree.rs"]
    MAIN --> REF["ref_publication.rs"]
    POLICY["authorization.rs, signed_refs.rs, guarded_refs/"] -.-> REF
    BP --> DEP["Pinned Jujutsu + SliceFS APIs"]
    PROJ --> BP
    POOL --> BP
    GITMOD --> BP
    META --> BP
    REF --> DEP
    TEST["Locked tests, fixture scripts, real Linux FUSE"] -.-> MAIN
```

Existing crates and exact dependency pins are recorded in the root Cargo files and README; `scripts/bootstrap.sh` is the merged, qualified one-command bootstrap on develop; use it in tagged source only when that tag contains it. Capture current version and dependency provenance in package assets. No privileged system package install by bootstrap, no hidden resets to an unrelated sibling. Preserve tests and public-safe evidence; public untrusted PR code must not run on privileged private self-hosted hardware.

Use GitFlow and component contract fixtures:

- `scripts/release/verify-mounted.sh`, `tests/fixed_revision_mount.sh`, `tests/writable_projection.sh`, `tests/product_integration.sh` establish current local foundations.
- `tests/product_tranche2.sh` verifies pooled immutable readers, isolated staging, bounded writable callbacks in both formats; `tests/product_tranche3.sh` adds editor save/atomic rename and conditional stage publication for v5/v6.
- `tests/git_import_fixture.sh`, `tests/git_import_corpus.sh`, `tests/git_export_roundtrip.sh` qualify exact captured history, Git round-trip refusal/compatibility and real historical FUSE bytes; `tests/bootstrap.sh` checks offline setup refusal and real clean workspace build is separate.
- Unit tests plus actual cross-process signed-proposal checkpoint fixture cover strict wire parsing, OpenSSH signature, policy and durable local checkpoint behavior. Full deployment/authorization/crash gates remain open.

The initial application format uses the pinned SimpleBackend, with commit/operation state persisted separately. Future adapter work explicitly inventories and versions API and migration contracts ([#6](https://github.com/o2alexanderfedin/slicevcs/issues/6), [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#3](https://github.com/o2alexanderfedin/slicevcs/issues/3)). Avoid uncoordinated changes to SliceFS itself. The rules and the saved format table are in the [storage and VCS contract](design/storage-and-vcs-contract.md).

## View 4 — physical (deployment, storage and security)

```mermaid
flowchart TD
    subgraph Local["Current trusted Linux host / isolated container"]
      CLI["SliceVCS executable"]
      M["Kernel FUSE mount"]
      DB["Per-root Jujutsu metadata"]
      POOL["Standalone content store or trusted pool"]
      ST["Private staging / scratch"]
      M --> CLI
      CLI --> DB
      CLI --> POOL
      CLI --> ST
    end
    subgraph Remote["Target: separately qualified deployment"]
      CR["Authorized client + scoped cache"]
      GW["Authenticated VCS service / policy authority"]
      IDX["Durable ref, policy and audit authority"]
      ENG["SliceFS-backed authorized object path"]
      BACK["Object storage or future decentralized backend"]
      CR --> GW
      GW --> IDX
      GW --> ENG
      ENG --> BACK
    end
    CLI -. "Future authorized fetch/push/clone" .-> GW
```

Current product evidence is local Linux x86-64 with an actual FUSE-capable kernel. A container mock or CLI-only run is not mounted qualification. No shared multi-tenant server or safe destructive GC is shipped. SliceFS supports S3 already; decentralized storage is planned at that layer. A storage backend alone does not define authenticated remote VCS, transaction ordering, ref CAS, authorization/ACL or distributed retention. Qualify each supported end-to-end combination separately ([#6](https://github.com/o2alexanderfedin/slicevcs/issues/6), [#9](https://github.com/o2alexanderfedin/slicevcs/issues/9), [#7](https://github.com/o2alexanderfedin/slicevcs/issues/7), [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8)). Local cache eviction and authoritative retention are separate. Model cold/warm data transfer, failed/retried reads, explicit offline behavior and cache scope; do not extrapolate actual S3 traffic/cost from local disk footprint.

The target remote VCS is transport-neutral, initially a small authorized isolated-client test. Use Radicle-inspired signed immutable root/ref announcements and separate author/ref namespaces, not a dependency on IPFS or Git object storage. Existing signature primitives domain-separate canonical envelopes; bind repository/root/namespace/ref, next sequence, previous/new target, actor and trusted OpenSSH key; policy-guarded v2 adds tenant/generation. Deletion preserves tombstones. The durable local checkpoint syncs temporary record, rename and directory under an independent stable lock. **This is a proposal-state CAS, not atomic publication of a Jujutsu ref, nor encrypted transport.** A future publisher validates authoritative current policy, target and entire authorized closure, atomically commits publication and durable replay/receipt/audit state, then acknowledges. Document this protocol and recovery before exposure ([#9](https://github.com/o2alexanderfedin/slicevcs/issues/9), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14)). See [signed advertisements](design/signed-ref-advertisements.md), [guarded proposals](design/guarded-signed-ref-proposals.md), [durable checkpoints](design/durable-signed-proposals.md).

### Trust boundaries and threat model

| Threat | Current boundaries | Gate before remote/production |
| --- | --- | --- |
| Malicious client guesses digest, traverses another root or requests mixed-domain pack range | No current tenant isolation; one mutually trusted local pool; policy evaluator isn't an object gateway | Resolve stable identities server-side, current authorization for every ref/path/object and response, mediated/scoped credentials, trust-domain stores/keys as needed; no cross-domain plaintext reuse or dedup/existence oracle ([#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8)) |
| Replay, forged publication, stale ref/policy, delete/recreate | OpenSSH verification, domain binding, expected sequence/target, local CAS, tombstones and explicit stale errors | Durable authority and receipt, current-generation checks at all mutations, protected branch policies and audit; negative and interrupted two-client tests ([#9](https://github.com/o2alexanderfedin/slicevcs/issues/9), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15)) |
| Malicious host/storage administrator, rollback, corrupted or missing data | Immutable hash/format verification, fail-closed local state; trust cooperating local process and OS | Explicit host trust model; scoped/encrypted/mediated retrieval where required, key/rotation/revocation and anti-rollback/restore protocols; no unsupported claim |
| Sensitive historical bytes/credentials and extracted cache | Trusted local data; capture deliberately selected files; no cross-domain pool | Scoped identity, no secrets committed, explicit historical policy and revocation of future access; cannot retract already-disclosed bytes, independent backups and permitted audit ([#3](https://github.com/o2alexanderfedin/slicevcs/issues/3), [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14)) |
| Partial publication/crash, concurrent reader/writer or collector removes live history | Durable local staging, explicit rejection on divergent or unknown state; inventory, **GC/prune disabled** | Verified publication/recovery barriers, reachability and leases across all roots, active/detached readers and transfers; disaster/restore drill before any deletion ([#3](https://github.com/o2alexanderfedin/slicevcs/issues/3), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15), [#35](https://github.com/o2alexanderfedin/slicevcs/issues/35)) |

The read-only [retention inventory](design/history-retention-inventory.md) walks reachable operations/views/commits/trees, file manifests and chunks, verifies hashes and rejects head changes, corrupt objects and bounds violations. Its `gc_eligible:false` is deliberate. It does not prove complete reclaimable closure across races, pooled roots, imports, pending stages, reader pins or backups. Guarding only the Backend GC is insufficient because the upstream Jujutsu op-store GC may run first: native CLI blocks `util gc` and `operation abandon` while retention is not qualified. Future safe maintenance requires authenticated coordinated reachability, cache-policy separation, history pins and independently proven recovery—not interpreting absent inventory objects as disposable.

## View 5 (+1) — scenarios connecting requirements and evidence

| End-to-end scenario | Required evidence and boundary |
| --- | --- |
| Full native Git-history migration | Exact frozen SHA-1 SliceFS mirror, all 5,508 commits, 677 refs, 45,598 reachable objects verified; actual historical roots mounted and manifest/modes checked. Explicit imported-history-only export qualifies on fixtures with original Git object/ref identity, Git fsck and standard clone; absent opt-in, dirty-tree/nonrepresentable native history or corrupt metadata refused. No general Git compatibility. [#13](https://github.com/o2alexanderfedin/slicevcs/issues/13), [#26](https://github.com/o2alexanderfedin/slicevcs/issues/26). |
| Build workspace A→B→A | Save exact public source/build-input/output/executable revisions; run historical bytes and verify expected outputs without rebuilding. Offline fixture passed; matched real workflow/native restore remains [#26](https://github.com/o2alexanderfedin/slicevcs/issues/26). |
| Editor save and two isolated pooled stages | Actual kernel regular-file callbacks, stale handles, pinned reads, atomic same-directory saves and conditional stage publication both modes. Qualify explicit limits rather than infer POSIX conformance. [#12](https://github.com/o2alexanderfedin/slicevcs/issues/12), [#35](https://github.com/o2alexanderfedin/slicevcs/issues/35), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15). |
| Remote collaboration and immutable publication | A future authorized client uploads missing closure, policy/expected-ref CAS publishes one winner; second client fetches exact revision, conflicts/retries are explicit, revoked authority denied. Still a hard production gate ([#9](https://github.com/o2alexanderfedin/slicevcs/issues/9), [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14)). |
| Optional Git mirror and CI continuity | Default-enabled native commit projection with explicit opt-out; no automatic destination or transfer while unconfigured. Develop local workers persist mapped Git IDs and durable outbox; scoped remote has local/loopback qualification. Git-ignore projection honors committed .gitignore, tracked paths, deliberate force-add, imported identity and arbitrary selected binary/text data; legacy source mode is inert. A projected Git history is not native backup. Real external push-trigger and exact checkout remain separate gates. No silent reverse sync or force push. [#71](https://github.com/o2alexanderfedin/slicevcs/issues/71). |

### Evidence, limits and roadmap

- Initial v0.1.0 ships read-only Linux FUSE. Integrated native history, pool/CLI, metadata diff, retention inventory and workspace replay qualified [#49](https://github.com/o2alexanderfedin/slicevcs/pull/49); trust-local writable callbacks and pooled immutable reads/private stages plus durable signed proposals qualified and merged [#55](https://github.com/o2alexanderfedin/slicevcs/pull/55).
- The combined source tree for [#61](https://github.com/o2alexanderfedin/slicevcs/pull/61), [#69](https://github.com/o2alexanderfedin/slicevcs/pull/69), [#70](https://github.com/o2alexanderfedin/slicevcs/pull/70) passed pinned locked build and tests, real clean bootstrap, mounted editor saves and shared-stage publication, legacy/packed imported-history-only Git export fixtures, and the independently verified packed full frozen corpus. All three PRs merged; exact merged develop Git tree matches the combined qualified source. This is development qualification evidence, not a promise that all tags contain those changes; check the PRs and release assets.
- Keep unsupported guarantees explicit: full POSIX, unrestricted writable concurrency, cross-root tenant isolation, true production ACLs, destructive GC, authenticated remote synchronization and all-workload performance remain unqualified. See [roadmap](roadmap.md) and [PRD](prd.md) for dependencies, measurable gates and next milestones.
