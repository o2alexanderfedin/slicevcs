# Phase 2: Status and diff - Context

**Gathered:** 2027-01-01
**Status:** Ready for planning

<domain>
## Phase Boundary

Show exactly what changed between revisions and in staged work (#4): exact-content renames in `status`, `diff` and `diff-revisions`, all change types checked against an independent result, a staged comparison that changes nothing, a versioned script format, path history, and measured proof that equal trees cost no content reads. Permissions and other file metadata are Phase 2.1. Merge use of the renames is Phase 3.

</domain>

<decisions>
## Implementation Decisions

### Renames
- Match Git for files that share the same content: go through the added files in path order (byte order of the full path); each takes an unused removed file with the same content, preferring one with the same file name, else the first in path order. Each removed file is used once; leftovers stay added or removed. Empty files are never paired (`git diff --no-rename-empty`). Git's limit of 100 candidates is not copied. (Corrected on 2027-01-01: the question to the user described "same names first across all files", which is not what Git does. The user chose "Like Git", and a run of Git 2.50.1 confirmed this order. This is Option A in 02-RESEARCH.md.) The result is always the same for the same two trees — **Reversibility:** costly — Phase 3 merge uses the same rule (user, 2027-01-01).

### Script format
- `diff-revisions` prints only a new format, `slicevcs-metadata-diff-v2`. A rename is one record with the old and the new path. v1 is removed, with no option to get it back — **Reversibility:** costly — scripts read it (user, 2027-01-01).

### Staged edits in a projected workspace
- `status` and `diff` show staged edits and leave them staged: no snapshot, no new operation, no change to the overlay. The user chose this over a new `project-diff` command, knowing that it differs from Jujutsu elsewhere and needs a larger patch to it — **Reversibility:** costly — it changes what two everyday commands do (user, 2027-01-01).

### Moved out
- The permissions warning (PERM-01) moved to Phase 2.1, where the full metadata is saved and restored.

### Decided autonomously
- [Renames] Q: "Where does rename detection live?" → Selected: "One function over two trees, used by `SliceBackend::get_copy_records`, `diff-revisions` and later by merge" — private code
- [Renames] Q: "Is rename data stored?" → Selected: "No. It is computed on read from content IDs; no copy IDs are written, because the mirror and the retention inventory refuse them" — nothing saved
- [Renames] Q: "Does a rename with a changed executable bit count?" → Selected: "Yes, as in Git: equal content is enough, and the record also shows the mode change" — follows the Git rule
- [Script format] Q: "How does v2 order its records and handle `--max-changes`?" → Selected: "Path order of the new path; collect all changes before printing, and fail without any change records when the limit is passed, because a partial list can show a rename as an add" — decided with the new format, before anyone uses it
- [Staged edits] Q: "Which other commands stop saving staged edits?" → Selected: "None. Every other command saves them as today" — keeps the user's choice narrow
- [Staged edits] Q: "Do ordinary workspaces change?" → Selected: "No" — same reason
- [Path history] Q: "Is a new command needed?" → Selected: "No, if `log` with a path already gives the right commits on SliceVCS stores; test and document it" — smallest change
- [Measurement] Q: "How are content reads proved?" → Selected: "Count reads at the content interface in the real command, and replace the constant `file_payload_reads:0` with the measured number" — test and report code

</decisions>

<code_context>
## Existing Code Insights

### Reusable Assets
- `crates/slicevcs-cli/src/metadata_diff.rs`: tree walk that skips equal subtrees, limits, JSON Lines output (v1).
- `crates/slicevcs-cli/src/backend.rs`: `get_copy_records` delegates to `SimpleBackend`, which returns none. `Content` is the single place where file content is read.
- `crates/slicevcs-cli/src/projection.rs`: `overlay_roots()` gives the baseline and the staged root without changing anything. `snapshot()` moves the staged root into the working-copy tree.
- `crates/slicevcs-cli/src/main.rs`: `project-overlay-status` already reads the staged state without a snapshot; `guard_native_maintenance` runs before every Jujutsu command.

### Established Patterns
- Equal bytes give an equal `FileId`, so renames need no content reads.
- The Jujutsu patch is `patches/jj-native-ignore.patch`, applied and pinned by `scripts/bootstrap.sh`. Any new Jujutsu change builds on it and changes the pinned commit and tree.
- Shell tests need `BIN` and `WORKROOT` and print a `PASS` line.

### Integration Points
- Jujutsu `status` and `diff` read copy records through the store, so renames appear there when the backend returns them.
- Snapshot decision in Jujutsu: `cli/src/cli_util.rs` (`may_snapshot_working_copy`, `maybe_snapshot`).
- `tests/metadata_diff.sh` and `docs/design/immutable-metadata-diff.md` describe v1 and expect a rename as add and remove; both change.
- `docs/design/writable-projection-staging.md` and `tests/writable_projection.sh` describe `status` as saving staged edits; both change.

</code_context>

<specifics>
## Specific Ideas

- "git behavior" is the user's standing answer for conflict, rename and protection questions.
- Git itself (`git diff -M100%`) on the same trees is a good independent result for the change types and renames.

</specifics>

<deferred>
## Deferred Ideas

- Full file metadata: Phase 2.1.
- Renames with changed content (DIFF-F2), history that follows renames (DIFF-F1, #101), pagination (DIFF-F3).

</deferred>
