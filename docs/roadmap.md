# SliceVCS — Delivery roadmap

[Product requirements](prd.md) · [Technical architecture (4+1)](architecture.md) · [Adoption and compatibility](adoption.md) · [Project epic #1](https://github.com/o2alexanderfedin/slicevcs/issues/1)

**Planning baseline:** Dec 30, 2026. Status changes are tracked by linked GitHub issues and PRs. Work proceeds by dependencies and demonstrated gates, not calendar promises. Do not infer a shipped release from a completed test or merged branch.

## Milestones

| Gate | Current state | Requirements before advancement |
| --- | --- | --- |
| M0 — Native local prototype | Initial v0.1.0 tagged pre-alpha | Native storage/format, historical read-only projection and real Linux FUSE package qualified. |
| M1 — Integrated local exploration | Qualified development; later release promotion independently verified | Complete Git-history import+independent verification, immutable mounts, staged CLI edits, local ref CAS, metadata-diff/retention audit, whole workspace replay, trusted local pool ([#49](https://github.com/o2alexanderfedin/slicevcs/pull/49)); bounded writable regular-file callbacks, concurrent immutable pooled views, private stages and durable signed-proposal checkpoint ([#55](https://github.com/o2alexanderfedin/slicevcs/pull/55)). |
| M2 — Practical local pre-alpha workflows | [#61](https://github.com/o2alexanderfedin/slicevcs/pull/61), [#69](https://github.com/o2alexanderfedin/slicevcs/pull/69), [#70](https://github.com/o2alexanderfedin/slicevcs/pull/70) exact combined integrated source qualified and merged; check [releases](https://github.com/o2alexanderfedin/slicevcs/releases) for promoted binaries | Real editor safe-save regular-file rename and conditional private pooled stage publication both native modes; imported-history-only exact Git export fixtures; clean exact-pin bootstrap and locked build/tests, actual mounted qualification, full packed frozen history. Packaging, exact tag and asset verification separate. No general POSIX or production claim. |
| M3 — Daily local evaluation | Planned; several prerequisite features exist | Defined supported editing/merge/replay/ref recovery; independent backup/export+restore; end-to-end representative binary/monorepo workloads; measured resource bounds and onboarding, no irreplaceable data until gates pass. Native-new-to-Git bridge and opt-in mirroring are a practical adoption path, not required remote architecture. |
| M4 — Authorized multi-client collaboration | Planned; local proposal/policy primitives exist | Authenticated remote, durable authority/ref/checkpoint/receipt integration, protected branches, authorized closure fetch/transfer, independent workspace concurrency, object/cache trust enforcement and revocation/audit. |
| M5 — Operational and large-scale production readiness | Planned, no production claim | Cross-root retention and safe GC including active readers/writers/transfers and interrupted operations, backup/restore, relevant scale and cost evidence, security and recovery under configured backends, documented support boundaries. |

### Verified M2 qualification snapshot

Exact combined source tree `fc26d0efbc02d3f0537d87c6939df28d1a15bfea` (source `2593ef11cdd46b547a941a5d98bae2a2c7ebc653` and exact merged develop `eda545a58513548e213bd9b7c155529d81e72d65`). Matching immutable Git tree proves all source paths, modes and bytes match; release version metadata and packaging are a separate gate. The pinned trusted isolated Linux run reported:

- `REAL_BOOTSTRAP_LOCKED_TEST_PASS`: fresh real pinned dependency fetch + locked optimized build and tests; offline bootstrap safety fixture.
- `COMBINED_TRANCHE3_PASS`: all prior mounted local gates, ordinary bounded writable FUSE, editor-safe atomic regular-file rename twice, conditional pooled publication in two independent members/formats.
- `GIT_EXPORT_BOTH_MODES_PASS`: standard Git clone/checkout and independent object/ref verification including unsupported-state/corruption refusals in both simple and packed native modes.
- `PACKED_FULL_CORPUS_PASS`: entire frozen SliceFS history, 5,508 commits / 677 refs / 45,598 reachable objects; independent verification and historical FUSE checks after import.
- `RELEASE_NEXT_COMBINED_GATE_PASS`: exact-source combined qualification, not a power-loss, untrusted tenant, remote service, full Git mirroring or production readiness claim.

Qualification test entry points are in [architecture](architecture.md); the evidence uses public/synthetic fixture data. Do not expose credentials, runner configuration, internal/private project data or raw private infrastructure logs in the public docs.

## Trackable backlog by dependency

Every row links an existing issue (open at baseline; even if a scoped feature passed, the broader acceptance remains open). Use these issues rather than creating duplicate work.

| Milestone | Issue / scope | Dependencies | Definition of done (remaining where applicable) |
| --- | --- | --- | --- |
| M0–M3 | [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6) Versioned storage/VCS adapter and contract | Epic [#1](https://github.com/o2alexanderfedin/slicevcs/issues/1) | ADR, stable pinned API and capability/version negotiation; invalid/unknown store refusal; format compatibility, explicit migration/rollback and contract tests. |
| M1–M3 | [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2) Native commit DAG and exact ancestry | [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6); SliceFS [history #679](https://github.com/o2alexanderfedin/slicefs/issues/679), [refs #669](https://github.com/o2alexanderfedin/slicefs/issues/669) | Ordered parents and conflict ancestry; exact history queries and malformed/missing/cycle refusal; complexity, RAM and query counts. |
| M1–M3 | [#4](https://github.com/o2alexanderfedin/slicevcs/issues/4) Metadata diff, status, path history | [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6) | Exact path/type/mode/conflict oracle, rename semantics; prune equal trees, bounded changed-path work and deterministic output. Current immutable metadata diff is only a slice. |
| M1–M4 | [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15) Conditional/ref publication, concurrency, protected branches | [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6); remote [#9](https://github.com/o2alexanderfedin/slicevcs/issues/9), policy [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14) | One winner with current expected generation, verified durable closure, stale/unknown-outcome recovery, durable receipt and protected mediation of all mutations; local and remote gates separate. |
| M1–M5 | [#35](https://github.com/o2alexanderfedin/slicevcs/issues/35) Independent multi-root pooling | [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#3](https://github.com/o2alexanderfedin/slicevcs/issues/3), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15), [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14) | Independent histories/lifecycle, chunk sharing, isolated readers/stages, safe conditional publication; full writable concurrency, cross-root retention and negative access tests before production. |
| M2–M3 | [#12](https://github.com/o2alexanderfedin/slicevcs/issues/12) CLI, SDK and mounted workflow | [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6), [#4](https://github.com/o2alexanderfedin/slicevcs/issues/4), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15), [#65](https://github.com/o2alexanderfedin/slicevcs/issues/65) | Actual Linux FUSE ordinary edit/save/commit/reopen and historical mount; explicitly supported command/syscall/metadata set; coherent tool/SDK contract, no silent checkout or state loss. |
| M2–M3 | [#65](https://github.com/o2alexanderfedin/slicevcs/issues/65) One-command build and contributor onboarding | [#12](https://github.com/o2alexanderfedin/slicevcs/issues/12), [#7](https://github.com/o2alexanderfedin/slicevcs/issues/7) | Fresh/repeat/mismatched/dirty setup refusal and locked builds validated (combined gate); package exact binaries with test and checksum/third-party provenance, supported environments and reproducible contributors path. |
| M2–M3 | [#13](https://github.com/o2alexanderfedin/slicevcs/issues/13) Git history migration/compatibility | [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6), [#12](https://github.com/o2alexanderfedin/slicevcs/issues/12), [#26](https://github.com/o2alexanderfedin/slicevcs/issues/26) | Full import and explicit original imported-history-only export qualified; settle additional Git representability and compatibility boundaries, standard tools/IDE and actual native→Git mapping next. |
| M3 | [#11](https://github.com/o2alexanderfedin/slicevcs/issues/11) Three-way merge / explicit conflicts | [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#4](https://github.com/o2alexanderfedin/slicevcs/issues/4), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15) | Deterministic ancestry/base, text/binary, delete/rename/type conflicts, unresolved cases explicit; exact expected post-merge contents/parents. |
| M3 | [#10](https://github.com/o2alexanderfedin/slicevcs/issues/10) Rebase, cherry-pick, revert and recovery | [#11](https://github.com/o2alexanderfedin/slicevcs/issues/11), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15) | No silent history rewrite/drop; authorized operation policy, conflict/abort/undo, interrupted restoration; binary/namespace tests. |
| M3–M5 | [#3](https://github.com/o2alexanderfedin/slicevcs/issues/3) History retention, cache eviction and authoritative GC | [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15), [#35](https://github.com/o2alexanderfedin/slicevcs/issues/35); SliceFS [#679](https://github.com/o2alexanderfedin/slicefs/issues/679) | Read-only inventory exists; prove full cross-root, operations, pending/reader and transfer reachability with active publication, restore and safe prunes, independent cache/retention. Keep GC/prune blocked until qualified. |
| M3 | [#26](https://github.com/o2alexanderfedin/slicevcs/issues/26) Public full history and whole-workspace replay | [#13](https://github.com/o2alexanderfedin/slicevcs/issues/13), [#12](https://github.com/o2alexanderfedin/slicevcs/issues/12), [#7](https://github.com/o2alexanderfedin/slicevcs/issues/7), [#3](https://github.com/o2alexanderfedin/slicevcs/issues/3) | Frozen full history preserved in tests; real two-build binary-inclusive snapshots with matched mode-preserving Git/artifact baseline, mounted competitor arm, A→B→A and independent backup/restore. Controlled ingest performance (not unmatched latency comparison). |
| M3–M5 | [#7](https://github.com/o2alexanderfedin/slicevcs/issues/7) Budget-bounded correctness, performance and economics | All relevant product, security and retention gates | Separate measured versus estimated results; exact code/backends/configuration and cache/retention/order; validate data parity, adverse results, resource bounds and failure behavior. M3 local and M5 remote/TCO distinct. |
| M3 | [#71](https://github.com/o2alexanderfedin/slicevcs/issues/71) Optional incremental Git mirror and CI continuity | [#13](https://github.com/o2alexanderfedin/slicevcs/issues/13) ([#69](https://github.com/o2alexanderfedin/slicevcs/pull/69) qualifies imported unchanged only), [#12](https://github.com/o2alexanderfedin/slicevcs/issues/12), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15), [#35](https://github.com/o2alexanderfedin/slicevcs/issues/35) | Deterministic native→Git objects and mapping; named per-root full/source projection, durable retry/outbox, divergence/ref lease, verified disposable remote and actual CI checkout of mapped SHA. Off by default, source-only lossy, no unauthorized pushes or reverse-sync assumption. |
| M4 | [#9](https://github.com/o2alexanderfedin/slicevcs/issues/9) Authenticated remote and missing-content sync | [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6), [#2](https://github.com/o2alexanderfedin/slicevcs/issues/2), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15), [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14), [#3](https://github.com/o2alexanderfedin/slicevcs/issues/3) | Two clean trusted-client fetch/push/clone, protocol capability/version negotiation, authorized closure, resume/transfer bounds and retries, invalid/revoked negative tests; local proposal checkpoint not published ref. Remote S3 backend support through SliceFS must be qualified separately. |
| M4 | [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5) Repository/root identity and projection ACL integration | [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6), [#35](https://github.com/o2alexanderfedin/slicevcs/issues/35), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14); SliceFS [ACL #704](https://github.com/o2alexanderfedin/slicefs/issues/704) | Current policy, stable identity, operation and path scopes, exact POSIX mapping, direct API/mount equivalence, no protected-mount fallback and negative tests. |
| M4 | [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8) Object/cache authorization and trust domains | [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#9](https://github.com/o2alexanderfedin/slicevcs/issues/9), [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14), [#35](https://github.com/o2alexanderfedin/slicevcs/issues/35) | No guessed-hash lookup, mixed-tenant pack/range or dedup-existence leak; scoped credentials and cache; audited trust model, revocation, integrity and confidentiality tests. No invented cryptography. |
| M4 | [#14](https://github.com/o2alexanderfedin/slicevcs/issues/14) Access revocation, historical policy and audit | [#5](https://github.com/o2alexanderfedin/slicevcs/issues/5), [#8](https://github.com/o2alexanderfedin/slicevcs/issues/8), [#15](https://github.com/o2alexanderfedin/slicevcs/issues/15), [#9](https://github.com/o2alexanderfedin/slicevcs/issues/9) | Durable current-generation authority, access to historical roots by current policy, revocation sessions/cache validity, audit receipts with minimized data, restart and cross-client races. |

The pool, retention, remote and security issues have reciprocal production acceptance dependencies; deliver partial implementations as staged local fixtures (GC off, no remote exposure), then qualify the combined production behavior. This is not a requirement to complete a circular issue before any implementation starts.

Epic umbrella [#1](https://github.com/o2alexanderfedin/slicevcs/issues/1) tracks the full roadmap. Each capability uses its owning issue as the authoritative acceptance checklist. Upstream storage concerns are linked in those issues; SliceFS's S3 support and planned decentralized backend do not substitute for VCS-level policy, remote correctness or benchmark qualification. Log new uncovered scope as a new issue only after checking the existing tracker.

## Dependency sketch

```mermaid
flowchart TD
    A["#6 Adapter and format"] --> H["#2 Graph / #4 diff"]
    H --> W["#12 Workspace / #15 local ref CAS / #35 pools"]
    W --> LOCAL["#11 merge / #10 replay"]
    W --> GIT["#13 Git migration / #71 optional mirror"]
    W --> B["#65 builds and onboarding"]
    LOCAL --> V["#7, #26 actual workloads and recovery"]
    GIT --> V
    B --> V
    H --> R["#3 retention and cache policy"]
    W --> R
    W --> S["#5, #8, #14 identity, object authorization, revocation"]
    S --> N["#9 authenticated remote"]
    W --> N
    R --> N
    V --> PROD["Production gates: actual security, recovery, scale"]
    N --> PROD
    R --> PROD
```

## Measurement and release path

1. Use source and fixtures pinned to exact hashes. Run locked unit and real runtime tests; capture receipt/log/test assertions; if dependencies or tree differ, requalify relevant code. Release exact build with verified checksum, dependency and license provenance. See [initial release gate](release.md) and [#65](https://github.com/o2alexanderfedin/slicevcs/issues/65).
2. Separate native correctness, feature subset, observed outcomes and broader hypotheses. No unsupported "fully Git-compatible", "production-ready", cloud/dedup cost or scale claim.
3. Record full source-only history and byte baseline separately from binary-augmented matched snapshots. Actual FUSE vs comparable FUSE, and Git plus the exact same mode-preserving artifacts where appropriate; not FS versus archive. [Full history benchmark](benchmarks/full-slicefs-history.md), [whole-workspace replay](benchmarks/whole-workspace-replay.md), [#26](https://github.com/o2alexanderfedin/slicevcs/issues/26).
4. Measure independence of workspaces, strong recovery and preserved binaries, then test representative concurrency, S3 traffic and the target remote trust boundary before broad adoption. Publish reproducible adverse results too.
5. At each completed gate, update this roadmap, [PRD](prd.md), [technical architecture](architecture.md), [adoption](adoption.md) and relevant README/release notes; close an issue only on its full acceptance, not when one feature slice passes.

No production deployment, paid infrastructure, external data publication, untrusted privileged runner execution or destructive maintenance is implied by this roadmap.
