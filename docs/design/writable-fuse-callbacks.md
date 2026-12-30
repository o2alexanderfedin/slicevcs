# Writable FUSE callback experiment (stacked on #46)

This is deliberately **not** a general writable POSIX filesystem. It adds an
opt-in mounted editing path, using the same overlay publication as CLI staging.

```sh
slicevcs project-add path-to-control --writable
cd path-to-control
slicevcs project-mount /empty/mount --writable
```

Ordinary project mounts and exact revision mounts remain immutable. A version
1 workspace rejects the writable mount flag. No `.git` or eager checkout is
created. Only a regular file is staged, never the full directory tree.

## Supported subset and consistency

* Regular-file read, create (0644 or 0755 effective mode), overwrite at offsets,
  append, truncate, and unlink. Offset growth fills zeros. The later sibling
  [atomic rename/replace experiment](writable-fuse-rename.md) extends this subset.
* Each successful callback stages the complete touched file via a temporary
  file, streaming the unchanged prefix in 1 MiB chunks. Maximum resulting or
  preserved file size is 64 MiB; one write request is limited to 8 MiB.
  This is a conservative correctness path, **not** the production random-write
  algorithm. No claim of write amplification or performance improvement.
* Each modification publishes a CAS on immutable root and Jujutsu operation
  ID under the same workspace mutation lock as explicit staging. The mount
  serializes its own modifying callbacks. A writer with a stale generation
  fails ESTALE and must reopen; even unrelated root changes can invalidate it.
  Reads opened earlier remain pinned to their immutable tree. A successful
  writer sees its own updated root. Same-root ABA within an operation is not
  a POSIX inode-identity model.
* A completed callback has passed the overlay sync path (file content/tree,
  projection state and state directory). Flush and fsync have no deferred
  dirty data to publish. They never retry a stale edit. Error after publication,
  process interruption, and operation/overlay transaction boundaries retain
  #46's limitations; no power-loss test or stronger durability claim.
* No cross-directory or directory rename, mkdir, chmod/chown, hard links,
  symlink creation/removal,
  xattrs, mmap writeback, or arbitrary permission/time metadata. Empty directory
  preservation, multiple concurrent writers, full POSIX inode/open-unlinked
  writer behavior, and stale nested directory handle refresh are future work.
  Existing read-only FUSE behavior is retained; writable mounts synthesize
  ordinary owner permissions, and do not opt into allow_other.
* No GC enablement or remote synchronization.

## Qualification

`tests/writable_fuse_callbacks.sh` is a required-device mounted Linux fixture.
Run for PACKED_TREES=0 and =1 with an absolute BIN and isolated WORKROOT on the
Mac Pro runner's FUSE-capable Linux container. Checks offset writes, append,
truncation, sparse zeros, bounded-write rejection, create/unlink, held-reader
generation, stale writer rejection after mounted and independent CLI edits,
fsync, reopen and commit bytes versus original history. It does not claim
full POSIX conformance or power-loss validation. No heavy runner dispatch was
made in this stacked development PR.
