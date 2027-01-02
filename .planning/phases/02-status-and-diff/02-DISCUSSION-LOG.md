# Phase 2: Status and diff - Discussion Log

> **Audit trail only.** Do not use as input to planning, research, or execution agents.
> Decisions are captured in CONTEXT.md — this log preserves the alternatives considered.

**Date:** 2027-01-01
**Phase:** 2-Status and diff
**Areas discussed:** Renames, Script format, Staged edits, Permissions

---

## Renames

| Option | Description | Selected |
|--------|-------------|----------|
| Like Git (Recommended) | Same file name first, then path order; each removed file used once; no empty files | ✓ |
| Only clear pairs | A rename only when exactly one removed and one added file share the content | |

**User's choice:** Like Git

## Script format

| Option | Description | Selected |
|--------|-------------|----------|
| New v2 format only (Recommended) | A rename is one record; v1 readers must be updated | ✓ |
| v1 default, v2 by option | Existing scripts keep working; two formats to maintain | |

**User's choice:** New v2 format only

## Staged edits

| Option | Description | Selected |
|--------|-------------|----------|
| New command (Recommended) | Add `project-diff`; `status` and `diff` keep saving staged edits | |
| Change status and diff | `status` and `diff` leave staged edits alone; larger Jujutsu patch | ✓ |

**User's choice:** Change status and diff

## Permissions

| Option | Description | Selected |
|--------|-------------|----------|
| Warn now, fix next (Recommended) | Warning in v0.4.0, fix after it | |
| Fix it in v0.4.0 | New phase for the permission bits only | |
| Fix it, with everything | New phase for permissions, owner, group, times, extended attributes and ACLs | ✓ |

**User's choice:** Fix it, with everything
**Notes:** The user first asked why `600` comes back as `644`, then pointed out that SliceFS stores all of this. Checked: it does, but SliceVCS passes it only file contents. The work became Phase 2.1, and PERM-01 moved there.

## Decided autonomously

See "Decided autonomously" in 02-CONTEXT.md.

## Deferred Ideas

None beyond 02-CONTEXT.md.
