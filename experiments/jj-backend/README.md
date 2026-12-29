# Jujutsu/SliceFS library bridge (experiment, not production)

## Gate 1: real native file content backend
- Jujutsu v0.48.0, exact commit `7c41378fabc3603d72c4b77fc3ab77cc0aab1412`.
- SliceFS v2.9.2, exact commit `b09850e4621a3a94cf9fba5961dbd458a0e74359`.
- `jj-cli::CliRunner` loads a custom `Backend` without modifying upstream.
- File IDs are tagged 33-byte SliceFS manifest IDs. Read/write use SliceFS's content stream directly; the bytes are not written to a Git object database or the Jujutsu SimpleBackend's file directory. Trees and commits are deliberately left in Jujutsu's simple test backend, not yet a production backend.
- Flush before returning a FileId. Refuse GC on this isolated test store. Never mix it with the normal SliceFS filesystem-format store. The experiment does not support concurrent writers, remote access, untrusted data, or long-running lease renewal.
- Repeated independent processes edit and read historical binary versions; compare exact bytes, report physical store bytes and verify absence of duplicate SimpleBackend file objects. A normal checkout still materializes files; this gate does not claim projected workspace performance.
- Pinned public source checkouts `jj` and `slicefs` must be siblings of this repository. The private dispatcher repository mirrors these three source files with exact SHA-256 verification. Builds run on `[self-hosted, alexs-mac-pro, rust-ci]` in a Linux container only. No credentials or internal company workloads.

## Gate 2: projected WorkingCopy
Implement `WorkingCopyFactory`, `WorkingCopy` and `LockedWorkingCopy`, keeping a single native SliceFS data representation. Evaluate whether the native subtree layout can map efficiently to Jujutsu TreeId without rebuilding all metadata. Snapshot only changed data and capture the correct WAL cut; identify ignored/untracked paths without whole-tree scan. Checkout should select an immutable root and establish a writable overlay, then invalidate kernel caches without breaking in-flight file handles. A live root switch is not yet proven; a remount is an explicit baseline, not a successful instant switch.

## Gate 3: durable history and interoperability
Use Jujutsu's commit/operation metadata without treating SliceFS native weak parent links as full permanent history. Implement retention and GC roots that include reachable commits, operation-log history, active leases and pending publications; cache eviction stays separate. Preserve per-branch authorization, fail closed, no raw-store bypass. Qualify Git export/read-only first: stock Git compares its visible ref OID and cannot distinguish two native revisions with the same projected Git ID, so mixed writes require explicit overlay semantics, distinct ref IDs or native-aware preconditions; operation-ID replay only applies when the client actually supplies an operation ID. Git-specific remote commands require the Git backend, so do not claim automatic compatibility of our backend.

Related: #6, #2, #3, #4, #15, #12, #13, #7. All measurements pending actual runner output; no speedup claim.
