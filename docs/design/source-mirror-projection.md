# Git-standard ignore projection (#71)

New explicitly configured mirrors default to **gitignore**, not an application-defined
source/binary/secret filter. Mirroring is enabled by default but inert without an
explicit local destination and, separately, an authorized exact remote destination
and ref. The user decides what to track, including binary files, generated data,
dependencies, configuration, file names that resemble credentials, executables,
symlinks and opaque Gitlinks. Local policy never analyzes or judges file contents.
Native revisions and their payloads are unchanged.

```sh
# New configuration: Git-ignore behavior by default
slicevcs mirror configure /local/mirror.git --bookmark main
slicevcs mirror worker --once
# Complete Git-representable committed snapshot, ignoring all ignore rules
slicevcs mirror configure /local/separate-full.git --bookmark main --mode full
```

## Git semantics and exact committed input

- Evaluate each newly authored native commit parent-first, on its committed
  regular .gitignore files from root and nested directories, with Git's actual
  `check-ignore --no-index --stdin -z`. Directory pruning, negation and pattern
  precedence follow Git, not a second glob syntax. Git ignores symlinked
  .gitignore files. No uncommitted file, inherited Git environment, user-global
  excludes, destination info/exclude, mutable worktree rules or hooks are
  consulted. Machine-specific unversioned excludes would make replay
  nondeterministic; express portable rules in committed .gitignore files.
- Git-tracked paths remain tracked regardless of a later matching ignore rule.
  The tracked set is the union of the actual projected Git parent trees (a
  declared merge policy); a missing path in the current commit is removed.
  Re-adding a deleted path makes it untracked until selected by the then-current
  rules or force-added. Imported Git commits are already tracked history and
  preserve their exact original SHA-1 objects/signatures, not re-filtered history.
- There is no hardwired file-type, extension, filename, content, secret-marker
  or per-file size rejection policy. Git-readable file bytes stream intact,
  including executable mode, opaque Gitlink IDs and symlink targets (not
  dereferenced). Native unrepresentable path/metadata limitations and the Git
  receiver's actual policy/size limitations remain; resource safety limits on
  staging/metadata fail the whole attempt instead of silently omitting files.
- The projection does **not** guarantee confidentiality or sanitize commit
  messages; normal Git history, author metadata and selected content can be
  sensitive. Review what is tracked before authorizing any remote. A Git-ignore
  rule does not erase already committed Git history; use a deliberately scoped
  distinct repository for a new policy, never a silent rewrite.

## Explicit force-add and replay

Native file capture and projection tracking are separate operations. New native
local working copies use committed or uncommitted `.slicevcsignore` for native
automatic capture, not `.gitignore`. Existing legacy workspaces retain their
previous `.gitignore` policy until the explicit `native-ignore-enable` migration.
Native `file track --include-ignored` deliberately captures an ignored file.
Explicit staged/projected revisions capture exactly what was supplied. See
[native ignore design](native-ignore.md) and [#87](https://github.com/o2alexanderfedin/slicevcs/issues/87).

Git-style force-add for an already captured native file is recorded explicitly
against its full **unprojected** immutable commit ID and exact repo-relative
path; no custom glob or content allowlist. Before an automatic worker can
project the commit, disable the mirror, commit the relevant native revision,
record the force-add and re-enable:

```sh
slicevcs mirror disable
# Capture the file in native history if the working-copy rules ignore it.
slicevcs file track --include-ignored exact/path.bin
slicevcs commit -m "Track the native artifact"
REV=$(slicevcs log -r '@-' --no-graph -T commit_id)
slicevcs bookmark set main -r "$REV"
slicevcs mirror add -f --commit "$REV" -- exact/path.bin
slicevcs mirror enable
slicevcs mirror worker --once
```

Multiple explicit paths may be supplied after `--`. The command verifies an
indexed non-working-copy native revision and the presence of each exact file,
symlink or gitlink before atomically persisting the root-bound intent. Already
projected revision IDs cannot gain a different force-add meaning; if a worker
won the race, publish a new native commit and record the decision before it is
projected. Imported Git revisions are already tracked. The same root and its
durable force-add intents reproduce the same projection on a fresh mirror;
retain the policy as part of the projection configuration backup. A copied
policy must be explicitly reauthorized for the new root, and force-add intents
are never implicitly adopted there. A Git-ignore mirror read from a different
root or policy is not a native backup. A separate mirror-only `rm --cached`
operation (keep native data while removing tracking in future Git commits)
is tracked in [#89](https://github.com/o2alexanderfedin/slicevcs/issues/89);
changing .gitignore alone does not untrack a Git path.

## Identity, migration and performance

The policy fingerprint is versioned independently of full mode. Older full
policies with a missing ID retain their original meaning; existing full maps
are unchanged. The old `--mode source --include/--exclude/--max-file-bytes`
configuration is retired and remains decode-only. It reports
`needs_reconfigure` and performs no local or outbound effects; configure a
**new distinct local destination** in gitignore or full mode and separately
authorize any remote. Existing full/source object databases and ref history
are not purged, reused as an alternate for the new projection, or rewritten.

A force-add increments the policy generation, fencing old staged work; the
destination map records exact applied commit/path decisions and refuses a
mismatch against already mapped history. Tree cache identity binds native tree
ID to the actual selected relative paths (including parent tracking), so the
same native subtree in a different ignore context cannot leak a wrong cached
tree. Blob/symlink caches remain content addressed; ignored data payload bytes
are never loaded merely because a matching ignored path exists. Committed regular
`.gitignore` rule files needed to evaluate Git rules are read even when ignored;
identical content explicitly selected elsewhere is read for that selected path.
Git rules are evaluated by scratch directory skeleton + committed ignore files;
no full file checkout. Mapped commits prune old ancestry, but each new
commit currently scans metadata and Git parent path inventories: no constant
time, large-monorepo or throughput claim.

## Qualification scope

The real CLI fixture compares each projected tree with an independent real Git
index using `git add -A` and `git add -f`, exercises standalone/pooled and
legacy/packed, nested rules, negation, tracked-rule changes, deletion and
recreation, forced path validity and replay, ordinary arbitrary binary and
large files, symlink/mode/name preservation, imported original history, legacy
inert policy, new-destination migration fence, and ignored historical object
absence. The independent local remote fixture retains existing authenticated
transport and exact-SHA build closure checks with the Git-ignore projection.
Passing hosted runs must be linked from the PR; this document specifies the
qualification, not a claim that the new candidate already passed all gates.
No real external endpoint, Mac Pro, native GC or general production claim.
