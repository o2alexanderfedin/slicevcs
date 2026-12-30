# Frozen-history Git round-trip (SHA-1)

`slicevcs export-git --imported-history-only NEW_BARE_DIRECTORY` reconstructs a **completed imported
Git history**, not arbitrary new native history. It opens a single latest
operation without snapshotting the working copy or reconciling divergent
heads. The current mapped native refs must still match the manifest
from import, and any additional local bookmarks or tags are refused. New
imports retain the initial native infrastructure-head IDs, allowing export
to reject additional current published native heads without mistaking the
original empty workspace for user history. Older schema-1 imports lacking
that baseline explicitly report all unclassified non-imported heads; the
required flag acknowledges frozen imported scope only, not all native
history. Current native remote refs, workspaces and uncommitted worktree
contents are excluded; the command does not inspect or snapshot them and
always reports this limitation in `EXPORT_SCOPE` before creating output.
New native-only changes are not translated to Git and must not be inferred
from this command. There is no Git transport server, push/pull,
remote-helper, Git indexing plugin, IDE endpoint or projected `.git`.

Each blob is read by its native SliceFS file ID and streamed in 64 KiB
buffers through standard Git `hash-object -w --stdin`; raw trees, commits and
annotated tags stream from the original bounded metadata file. Each Git
object ID is compared to the frozen original SHA-1 digest. Restoring raw
objects preserves ordered parent headers, unknown/extended raw metadata,
tree modes, external gitlinks and original object IDs without synthesizing a
Git history from native metadata. All objects are written before direct and
symbolic refs and the recorded HEAD are installed. Symbolic refs must
resolve to captured refs and cannot cycle; only the topology captured by
the importer is restored. Inherited Git environment configuration that
could redirect repository/object paths is removed for Git commands.
The independent importer verifier reopens the output via Git fsck and
checks object identity/bytes, original metadata bytes, native tree entries,
native commit DAG, all recorded refs (including blob/tree/tag refs),
ordered ancestry and HEAD. Only after successful validation does export
remove the `EXPORT_INCOMPLETE` marker and report `EXPORT_COMPLETE`.

The destination must not already exist. A failure after creating it leaves
a disposable, incomplete marked directory; it is not resumed or overwritten.
The local implementation assumes a trusted Git binary, trusted filesystem
and unchanged imported store. It does not claim a power-loss-atomic Git
repository export, original pack byte identity, unreachable/reflog-only
objects, arbitrary invalid/non-UTF8 Git history beyond import support,
unrecorded/dangling symbolic refs, shallow or SHA-256 history, or Git
interoperability for new native-only commits. Git spawns one process per
object, so throughput of large exports requires measurement/optimization
before any performance claim. No original mirror is needed to run export.

## Qualification

Use the pinned locked release binary and regular Git. Run the full existing
suite and `BIN=/path/to/slicevcs WORKROOT=/isolated/path PACKED_TREES=0 bash tests/git_export_roundtrip.sh`;
repeat for `PACKED_TREES=1`. Each must report
`GIT_EXPORT_ROUNDTRIP_PASS`. Fixtures include merge DAG, executable/symlink,
gitlink, annotated/nested/blob/tree tags, nonstandard/symbolic refs,
symbolic and detached HEAD, external mirror verification, normal Git
clone/checkout, refusing an existing destination, rejecting corrupted
metadata, explicitly excluding dirty worktree bytes without a snapshot,
rejecting the command without imported-only opt-in, and refusing extra local
bookmarks, changed mapped refs and new anonymous published native heads.
