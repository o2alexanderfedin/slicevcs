# Editor-style sibling rename/replace in writable projections

This narrow tranche allows an editor to create a sibling temporary regular
file, write and sync it, then atomically replace the existing regular file
in the opt-in writable mount. Plain rename into an absent sibling name and
validated same-path rename are also allowed.

## One staged state transition

The FUSE callback accepts only the same parent inode and empty rename flags.
Under the mount mutation mutex it captures the immutable active root and
Jujutsu operation ID. The projection layer then locks the same cross-process
workspace mutation lock used by regular-file staging, reloads state, and
compares both values. It validates both names, all ancestors, and source/target
types against the locked root. Neither name is changed on validation or stale
generation failure. Missing source, reserved components (`.jj`, `.git`),
conflicted values, directories, symlinks, and Gitlinks cannot become rename
targets or sources under this contract.

The backend uses one MergedTreeBuilder to remove the old source path and put
the source's existing TreeValue at the sibling destination. The content ID,
executable bit and copy ID travel unchanged; committed former target revisions remain
reachable through historic roots; prior staged roots remain readable while GC
is disabled. No payload is read or written by rename.
The changed ancestor metadata is synchronized through the existing
`publish_changed_tree` helper, then a **single** overlay state replacement
publishes both names. The Jujutsu operation remains unchanged until ordinary
snapshot/commit.

The mounted source inode follows the new name for new open operations;
already-open file handles keep their captured immutable generation, including
the former destination. Held writable handles become stale after the rename
and fail rather than overwrite a newer generation. A same-root/operation ABA
is still outside full POSIX inode semantics. This is not general open-unlinked
writer support, directory moves, exchange, whiteout, or RENAME_NOREPLACE.
No data is reclaimed and neither native store format nor GC policy changes.

Atomic visibility of the staged root is not a power-loss guarantee. The
existing publication helper can report an error after the atomic state-file
replacement (e.g. during the directory sync). A failure before that replacement
leaves the old state authoritative, although unused immutable metadata may
remain. No destructive rollback or power-loss claim is made. Existing
immutability and locking remain unchanged.

## Qualification

Run `tests/writable_fuse_rename.sh` with a real Linux FUSE device, absolute
BIN and isolated WORKROOT, with PACKED_TREES=0 and again =1. The script checks:

* executable binary temporary sibling; explicit flush/fsync; atomic replace;
  old held target descriptor reads A while the new target and held source read B;
* new target retains source mode; removed temporary name and unchanged baseline
  operation, with one new staged root;
* stale directory FD and stale writer, wrong target/source type, reserved path,
  cross-directory operation, and Linux exchange flag (when libc exports it)
  are rejected without changing the projection state;
* metadata-only nested sibling rename, and earlier immutable A and new
  committed B are replayed with exact contents and executable bits.

Ordinary legacy/packed backend loads hold a writer lease, even when using
`mount-revision`. The test therefore mounts A before and again after the
writable mount, then mounts B separately. It does not bypass the writer lease
or claim concurrent immutable/writable mount support. The simultaneous held
descriptor assertion is independent of that lease limitation. The earlier
writable-callback fixture still tests an out-of-scope cross-directory rename.

No Mac Pro run was dispatched for this stacked development change.
