# Repository authorization foundation

Refs #5, #14, and [SliceFS #704](https://github.com/o2alexanderfedin/slicefs/issues/704).
This is a first **trusted-process policy evaluator**, not a production
authentication or access-enforcement feature.

## Contract

- A request context contains a globally resolved human/service/agent identity
  and the currently authorized policy generation. The trusted service, **not
  a client or a historical commit**, constructs that context after authenticating
  the caller. Equal textual IDs in different principal kinds are distinct.
- The scope is the pair of stable canonical repository and root IDs supplied
  by the authoritative repository registry. They are opaque ASCII identifiers,
  not tags, object digests, ref names, paths or ambiguous normalized names.
  No root name may be re-used as a stable ID after deletion and recreation.
- An action is explicit: Read, List, Write, Fork, Merge, Publish, Admin, or
  Audit. No action implicitly grants another. For cross-root operations, the
  eventual caller must authorize **every** participating scope/action.
  Root enumeration must filter each candidate scope using List.
- Group membership is a complete authoritative policy input; no caller
  supplies groups, and this first step has no nested groups or wildcards.
- Matching deny overrides all allows regardless of rule order. No matching
  allow, stale generation, or unavailable policy authority denies access.
  The client-facing failure text is uniform; any internal audit may distinguish
  decisions but must not disclose inaccessible names or contents.
- Authorization is evaluated against the current policy independently of the
  selected revision. Replacing a policy uses an expected-generation CAS and
  increments the generation; old contexts fail even if their old rules allowed
  access. A failed or exhausted update must not be treated as a successful
  revocation. A fresh context for a removed member is also denied.

The process-local `PolicyStore::with_authorized` entry point holds the read
lock through a short synchronous trusted operation, serializing it against
a local policy replacement. `check` is only a preflight, not a reusable
capability. Never return an unchecked long-lived stream, mount, descriptor
or future from the callback. Recheck at suitable disclosure/publication
boundaries. This lock is not a repository reference-publication lock; the
reference transaction/CAS must be independent and integrated. Revocation
cannot retract bytes already disclosed.

## Integration still required

1. Persist authoritative repository/root identity, rules, monotonic policy
   generation, and group membership in trusted control-plane storage; recover
   fail-closed on missing/stale state. Bind request contexts to the same
   authority/session across restarts and replicas; this in-memory store
   alone is neither durable nor a distributed revocation mechanism.
2. Introduce authentication and server-side mapping of principals, then
   check resolved repository/root/revision/path and branch/ref policy on
   every relevant API, tree/object traversal, publication, diff and list.
   Add branch/ref/path restrictions and inheritance; the current root-only
   grants are not sufficient for protected branches. No existing CLI entry point
   or FUSE callback is protected by this module yet.
3. Connect projection-local UID/GID and POSIX ACL semantics to SliceFS's
   planned AccessPolicy/AclSource/PrincipalMap/ProjectionContext (#704), with
   no protected-mount fallback to NoAcl. Keep ACLs outside chunk identities.
4. Authorize historical object reachability, mediate raw pack/cache access
   across trust domains and prevent hash/deduplication existence side channels
   (#8). This is not encryption or an object authorization gateway.
5. Persist privacy-safe, access-controlled audit events and integrate
   expiry, invalidation of active sessions/streams, retries, and distributed
   revocation (#14). Audit is an explicit action here, not yet an audit log.

This code adds a dependency-free library target in the existing CLI crate with
unit tests for exact permissions, identity kinds, wrong repository/root,
group deny resolution, stale policy revocation, callback exclusion, generation
overflow, poisoned authority, and invalid identity strings. The usual
`cargo test --locked -p slicevcs` includes these tests (the separate upstream
dependencies are still needed for the full crate). The evaluator alone can
also be checked using `rustc --edition=2024 --test crates/slicevcs-cli/src/authorization.rs -o /tmp/slicevcs-authorization-test && /tmp/slicevcs-authorization-test`.

No store-format change, no FUSE/mount behavior change, no persistent grants,
and no changes to GC. Multi-tenant isolation is not qualified by this step.
