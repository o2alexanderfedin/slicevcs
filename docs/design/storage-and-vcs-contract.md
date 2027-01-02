# Storage and VCS contract

The decision record for [#6](https://github.com/o2alexanderfedin/slicevcs/issues/6).
SliceVCS is pre-alpha. This record does not claim that it is ready for
production, or that data is safe after power loss.

Each rule has one of two marks:

- **Today**: the code does this now. The evidence is a test, an observed
  [result](contract-linux-results.md), or "read in the code, not tested".
- **Phase N**: decided, and not implemented yet.

Contents: [Revision](#revision), [Workspace](#workspace),
[Conflicts](#conflicts), [Publication and mirror](#publication-and-mirror),
[Durability](#durability),
[File model limits](#what-the-file-model-cannot-store),
[Content tests](#content-contract-tests), [Saved formats](#saved-formats),
[Open questions](#open-questions).

## Revision

- **Today**: a rewrite makes new commits or hides old ones. It does not change
  a saved commit. A hidden commit stays available by its ID: a bookmark could
  be put on it again
  ([result](contract-linux-results.md#overlay-after-its-base-is-rewritten-or-hidden)).
- **Today**: overlays and pooled immutable mounts refuse a commit that is not
  reachable from the current heads
  ([pools](trusted-local-pool.md), same result).

## Workspace

An on-disk workspace (`init-slice`) has its files on disk. A projected
workspace (`project-add`) has only `.jj`; it is read-only, or writable with
staged edits ([staging design](writable-projection-staging.md)).

- **Today**: a command publishes its operation first and updates the working
  copy second. If the second step stops or fails, the operation stays and the
  workspace is stale
  ([result](contract-linux-results.md#interrupted-rebase)).
- **Today**: the code has a guard that refuses to select another commit while a
  projection has staged edits (read in the code, not tested). It did not stop
  `workspace update-stale`: see step 2 below.
- **Today**: in a writable projection, `status` and `diff` show staged edits and
  leave them staged. They write no operation. Every other command that takes a
  snapshot saves the edits (`tests/writable_projection.sh`,
  [staged edits](writable-projection-staging.md#staged-edits-in-status-and-diff)).

### After an interrupted rebase

Observed in [Interrupted rebase](contract-linux-results.md#interrupted-rebase),
on store format 1:

1. `status` says that the workspace is stale. Run `workspace update-stale`. It
   brought each case back to a working state, and no committed file was lost.
2. It can save what it finds in the old working copy as a second, divergent
   commit: a staged edit in a projection, or files on disk that were updated
   only in part. Look at `log -r 'divergent()'` before you abandon anything.
3. A staged edit then is not in `@`. `file show -r <that commit> <path>` shows
   it, and `restore --from <that commit> <path>` brings it back. `@` was still
   divergent after that.
4. A kill between the two writes of the operation head left two heads.
   `ref-state` refused, and `status` merged them in an on-disk workspace. A
   writable projection refuses there instead: `status` and `diff` name
   `log --ignore-working-copy`, which joins the heads
   (`tests/writable_projection.sh`).

### Projected workspace with a conflict

- **Today**: a command that makes `@` conflicted publishes the operation and
  leaves the workspace stale. The projection still shows the old files.
  `update-stale` and `undo` there do not fix it
  ([result, with the ways out that worked](contract-linux-results.md#conflict-in-a-projected-workspace)).
- **Phase 3**: `projection.json` has version 3 only while the workspace has an
  open conflict. It returns to version 1 or 2 when the conflict is resolved or
  the merge is undone.

## Conflicts

- **Today**: conflicts are stored in commits
  ([result](contract-linux-results.md#conflict-in-a-projected-workspace)).
- **Today**: `publish-ref` checks only the commit that it publishes, and
  `overlay-publish` only the base (read in the code, not tested). `mirror sync`
  refuses a conflicted commit anywhere in the history that it converts (read in
  the code, not tested).
- **Phase 3**: publishing and mirroring are refused when the head, or any
  commit in its history, holds a conflict, even if a later commit resolves it.
  The user moves the fix into the conflicted commit first.

Merge rules. What SliceVCS does today is in
[Five merge cases](contract-linux-results.md#five-merge-cases).

- **Phase 3**: a NUL byte on any side makes two different edits of a file a
  conflict, also in rebase and revert. This needs a patch to the pinned
  Jujutsu. Today such edits are joined without a conflict when they change
  separate lines.
- **Phase 3**: rename/delete and rename/rename are conflicts when the content
  did not change. Today they are not.
- **Today**: the rule for a rename with the same content is in
  [Renames](immutable-metadata-diff.md#renames) (`tests/renames.sh`). Phase 3
  merge uses the same rule.
- **Phase 3**: the user's own version of a binary file is the first side: the
  first parent in a merge, the destination in a rebase.
- **Phase 3**: `merge.hunk-level=line` and `merge.same-change=accept` are
  fixed. Today they come from the user's settings (read in the code).

These checks miss a binary file without a NUL byte, and a file that was renamed
and edited ([#100](https://github.com/o2alexanderfedin/slicevcs/issues/100)).

Conflict markers in projected workspaces:

- **Today**: `mount-revision` refuses a conflicted commit (read in the code).
- **Phase 3**: a projected workspace opens a conflicted commit. Text files show
  conflict markers, and binary files show the user's own version.
- [Verdict](contract-linux-results.md#conflict-markers-in-a-projected-mount):
  **markers are practical**. Scope: a throwaway prototype of a fixed read-only
  mount only.
- Phase 3 must still prove: a projected workspace whose `@` is conflicted;
  markers in a writable mount, with a refresh when the operation changes; and
  that a staged edit of a file with markers becomes a resolved file or stays a
  conflict, and is not lost.

## Publication and mirror

- **Today**: `publish-ref` needs the exact current operation ID and head
  ([design](conditional-ref-publication.md)). It moves a bookmark only forward,
  with no forced update (read in the code; `tests/ref_publication.sh` is in no
  hosted workflow).
- **Today**: any later operation stops the publication of an overlay. The
  staged bytes stay. The way that worked was to make a hidden base visible
  again, copy each file out and stage it on a new overlay. No command lists
  staged paths
  ([result](contract-linux-results.md#overlay-after-its-base-is-rewritten-or-hidden)).
- **Today**: Git history is never force-pushed. The local mirror refuses a
  rewrite (observed), and the remote transport uses a normal push (read in the
  code). See [mirror design](native-git-mirror.md).
- **Today**: after `undo` of a mirrored bookmark move, `mirror sync` and the
  worker refuse, and the Git ref does not move. `mirror status` shows no
  failure. To recover, run `redo`; or keep the undo and use `mirror disable`,
  `configure` a new destination, `enable`, `sync`. Observed with mode `full` and
  a local destination ([result](contract-linux-results.md#mirror-after-undo)).
- **Today**: a rewrite of a bookmarked commit gives no refusal
  ([result](contract-linux-results.md#five-merge-cases)).
- **Phase 4**: local rewrites are allowed with a warning. Publishing and
  mirroring are guarded.

## Durability

- **Today**: file content is synced before its ID is returned (`finish` in
  `backend.rs`; read in the code, no test proves the sync).
- **Today**: process interruption was tested in the cases of
  [Interrupted rebase](contract-linux-results.md#interrupted-rebase). The
  results of the real process kills are not compared with the saved results on
  later runs. Power loss was not run.
- **Today**: `util gc` and `operation abandon` are refused (read in the code).
  They stay blocked until retention is proven
  ([retention inventory](history-retention-inventory.md)).

## What the file model cannot store

These come from Jujutsu's tree model. The issues give the evidence, from
upstream Jujutsu or its source; SliceVCS itself was not run for them.

| Not stored | What happens | Issue |
| --- | --- | --- |
| Hard links | Saved as separate files | [#96](https://github.com/o2alexanderfedin/slicevcs/issues/96) |
| ACLs and extended attributes | Lost without a message | [#97](https://github.com/o2alexanderfedin/slicevcs/issues/97) |
| Full permissions | Only the executable bit is kept. Mode `600` comes back as `644`. Saving and restoring permissions is Phase 2.1 | [#95](https://github.com/o2alexanderfedin/slicevcs/issues/95) |
| Empty folders and special files | Skipped without a message | [#98](https://github.com/o2alexanderfedin/slicevcs/issues/98) |
| File names and symlink targets that are not valid UTF-8 | Cannot be stored | [#99](https://github.com/o2alexanderfedin/slicevcs/issues/99) |

## Content contract tests

**Today**: one suite in `crates/slicevcs-cli/src/backend.rs`
(`content_contract`) runs on an in-memory fake, with plain and packed trees, and
on real SliceFS with store formats 1, 4, 5 and 6
([run](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53169968872)).
Formats 5 and 6 have no fake variant, because they differ only in pool location
and lease. The suite does not prove the sync, or behavior after a crash or power
loss.

## Saved formats

General rule (**Today**, except where the table says otherwise): there is no
automatic upgrade. One explicit migration exists
today, `native-ignore-enable` for an on-disk workspace. An unknown version is refused and
left unchanged. A new version needs a written failure, migration and rollback
rule first. Known exceptions today: an unknown publication receipt name, an
extra field in two mirror projection modes are ignored, and a plain tree file
with another first byte is read without a check of its content hash (see the
table). An extra field in a receipt or in the import manifest is also accepted
(read in the code, not tested).

The Failure column is what the code does today. "The writing version" means the
SliceVCS version that wrote the data.

Evidence: `contract_refusal` names inputs of
[the refusal script](../../tests/contract_refusal.sh)
([run](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53181579399)).
Other names are Rust tests
([run](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53172390696)).

| Format and path | Known versions | Failure | Migration | Rollback |
| --- | --- | --- | --- | --- |
| Store marker `store/slicevcs-format` | Versions 1, 4, 5, 6, matched on the whole file | Refused. `contract_refusal` `marker_*`, formats 1, 4, 5, 6 | None. | Use the writing version; never edit the marker. |
| Backend name `store/type` | `slicevcs-content-v1` | Refused by Jujutsu. `contract_refusal` `store_type` | None. | Use the writing version. |
| Working copy name `.jj/working_copy/type`, on-disk workspace | `slice-local-ignore-v1` (default), `local` (older, or `init-slice --legacy-git-ignore`) | An unknown name is refused by Jujutsu. `contract_refusal` `workspace_type` shows this for a projected workspace; not run for an on-disk one | Explicit only: `native-ignore-enable` changes `local` to `slice-local-ignore-v1`. It takes no snapshot and changes no history, but later snapshots can add files that only `.gitignore` excluded ([design](native-ignore.md), [`NATIVE_IGNORE_EXPLICIT_MIGRATION_PASS`](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53181579218)). | No way back to `local`. Use the writing version; older versions do not support the new name. |
| Working copy name `.jj/working_copy/type`, projected workspace | `slice-projected-readonly-v1`, `slice-projected-writable-v1` | Refused by Jujutsu. `contract_refusal` `workspace_type` | None. | Use the writing version. |
| Projection state `.jj/working_copy/projection.json` | 1 (read-only), 2 (writable) | Refused: version, extra field, wrong mode. `contract_refusal` `projection_*`; `refuses_unknown_state_version_and_fields`. Size limit: not verified | None. | Use the writing version. |
| Pool link `store/slicevcs-pool-link` and member `<pool>/members/<repo ID>` | 1 | Refused. `contract_refusal` `pool_link`, `pool_member`; `refuses_unknown_member_link_version`, `refuses_unknown_member_entry` | None. | Use the writing version; never edit the files. |
| Pool marker `<pool>/slicevcs-pool` | 1, domain `trusted-local` | Refused. `contract_refusal` `pool_marker`; `refuses_unknown_pool_marker_version` | None. | Use the writing version; never edit the marker. |
| Chunk store `slice-chunks/`, manifests `SFM1` | `SFM1`, named by the store marker | SliceFS code gives "damaged data: manifest node"; not verified | None. | Use the writing version. |
| Packed tree arena `store/packed-tree-index`, `packed-tree-data` | Headers `SVCS-TREE-ARENA-INDEX-V2`, `SVCS-TREE-ARENA-DATA-V2` | Refused. `contract_refusal` `tree_*_magic`; `refuses_unknown_arena_magic` | None. | Use the writing version. |
| Extended trees, after a `0xff` byte: `SLICE-GITLINK-TREE-V1` in `store/trees/` (formats 1, 5), `SLICE-PACKED-BINARY-TREE-V1` in `packed-tree-data` (formats 4, 6) | V1 | Unknown Gitlink tree name refused: `refuses_unknown_extended_tree_magic`. Unknown packed record name: not verified. A `store/trees/` file whose first byte is not `0xff` goes to Jujutsu's reader, which does not compare the content hash (read in the code, not tested) | None. | Use the writing version. |
| Commits, trees, symlinks, conflicts, operation store, operation heads, index, and the `checkout` and `tree_state` files of an on-disk workspace | Those of the pinned Jujutsu; no SliceVCS version | not verified | None. | Use the writing version. |
| Overlay marker `<overlay>/overlay.json` | 1 | Refused; staged bytes stay. `contract_refusal` `overlay_version` | None. | Use the writing version. |
| Overlay entry `<overlay>/records/**/entry` | 2-byte header, no version | Refused. `contract_refusal` `overlay_record` | None. | Use the writing version. |
| Mirror projection identity: `projection`, `projection_id` in mirror policy, map and outbox | Modes `full`, `gitignore`, `source` (retired) | Unknown mode refused: `refuses_unknown_mirror_projection_mode`. An extra field next to `full` or `gitignore` is ignored and dropped at the next write: `extra_projection_field_is_ignored_today` | None; a new field there needs a new mode name or `schema` number. | Use the writing version. |
| Publication receipt: operation attribute `slicevcs.ref-publication.v1` | `v1` | An unknown name is ignored, not refused; the retry ends as "Stale publication operation". `contract_refusal` `receipt_name` | None; a new name must also still read `v1`. | Older versions do not see newer receipts, so they do not recognize a retry. |
| Mirror policy `.jj/repo/git-mirror-policy-v1.json` | schema 1 | Refused. `refuses_unknown_mirror_policy_schema` | None. | Use the writing version. |
| Mirror map `<destination>/SLICEVCS_MIRROR_MAP_V1.json` | schema 1 | Refused. `refuses_unknown_mirror_map_schema` | None. | Use the writing version, or configure a new destination. |
| Mirror outbox `.jj/repo/git-mirror-outbox-v1.json` | schema 1 | Refused; `mirror sync` stops before the mirror changes. `refuses_unknown_outbox_schema`, `contract_refusal` `mirror_outbox` | None. | Use the writing version. |
| Remote policy `.jj/repo/git-mirror-remote-policy-v1.json` | schema 1 | Refused. `refuses_unknown_remote_policy_schema` | None. | Use the writing version. |
| Remote journal `.jj/repo/git-mirror-remote-journal-v1.json` | schema 1 | Refused. `refuses_unknown_remote_journal_schema` | None. | Use the writing version. |
| Worker scratch `.jj/repo/git-mirror-worker-v1/owner.json` | schema 1 | Refused. `refuses_unknown_worker_scratch` | None. | Use the writing version; never adopt or delete unknown scratch. |
| Transport scratch `.jj/repo/git-mirror-remote-worker-v1/owner.json` | No version; must equal the root binding | Refused. `refuses_unknown_transport_scratch` | None. | Use the writing version; never adopt or delete unknown scratch. |
| Mirror pack pin `.slicevcs-mirror-pack-pin-v1/owner.json`, beside the chunk store | schema 1 | Refused. `refuses_unknown_pin_owner` | None. | Use the writing version; never adopt or delete unknown scratch. |
| Import record `store/git-import-v1/manifest.json`, with `metadata.bin` and `INCOMPLETE` | schema 1 | Unknown schema refused: `contract_refusal` `import_schema`. The other two files: not verified | None. | Use the writing version. |
| Guarded ref `checkpoint.json` (library only) | 1 | Refused. `refuses_unknown_checkpoint_version` | None. | Use the writing version. |
| Signed ref advertisement bytes `ref-advertisement` (library only) | `v1`, `v2` | Changed domain bytes refused: `canonical_wire_roundtrip_and_every_truncation` | None. | Use the writing version. |

`projection.json` version 3 (**Phase 3**): older versions refuse it, as version
3 is refused today. There is no migration; it is written only while a conflict
is open. To go back to an older SliceVCS, first resolve or undo the conflict
with the newer version.

## Open questions

| Question | Phase |
| --- | --- |
| Which marker style does a projected workspace use? The bytes depend on it. | 3 |
| After an interrupted rebase, `workspace update-stale` can move a staged edit into a second, divergent commit without naming the file. Should it name the file and the way back? | 4 |
| Store refusals begin with Jujutsu's general text "The repository appears broken or inaccessible", and the cause line names the real reason. Some state messages name no file or version. Should the text be clearer? | Not assigned |
| Should the known exceptions in [Saved formats](#saved-formats) be refused? | Not assigned |
