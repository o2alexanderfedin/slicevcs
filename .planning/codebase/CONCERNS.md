---
last_mapped_commit: b8811db42b13066a831991f71a5695b61939aec9
last_mapped_at: 2027-01-01
---
# Codebase Concerns

**Analysis Date:** 2027-01-01

<!-- refreshed: 2027-01-01 -->

**Scope and method:** Read-only review of the tracked repository (Rust workspace `crates/slicevcs-cli`, `experiments/jj-backend`, `scripts/`, `tests/`, `.github/workflows/`, `docs/`). `graphify-out/`, `.serena/` and `mempalace.yaml` were excluded. No build, test run or branch change was performed. Every item below is tagged:

- **[Confirmed]** verified in code at the cited line.
- **[Documented]** stated as a limitation in `README.md`, `docs/roadmap.md` or `docs/design/*.md`; not a defect, but a boundary to respect.
- **[Suspicion]** plausible risk from reading; not reproduced.

Line numbers refer to the files as present in the working tree on the analysis date.

## Tech Debt

**Duplicated FUSE implementation in the experiments crate:**
- Issue: `experiments/jj-backend/src/projection_fuse.rs` (172 lines) is a separate copy of `crates/slicevcs-cli/src/projection_fuse.rs` (406 lines) and the two already differ. [Confirmed]
- Files: `experiments/jj-backend/src/projection_fuse.rs`, `crates/slicevcs-cli/src/projection_fuse.rs`, `experiments/jj-backend/src/projection.rs`, `crates/slicevcs-cli/src/projection.rs`
- Impact: Fixes applied to the product FUSE layer will not reach the experiment, and the experiment may be mistaken for the reference behaviour.
- Fix approach: Either delete the experiment copy once its findings are recorded in `docs/design/`, or share one source. The projection modules belong to the binary target, not the `slicevcs` library (`lib.rs`), so sharing would first need them exported.

**Dense one-line style in core modules:**
- Issue: Several production modules pack multiple statements, guards and error paths onto single lines, which hides control flow in review. Examples: `crates/slicevcs-cli/src/native_git/worker.rs:160`, `crates/slicevcs-cli/src/native_git/remote.rs:406`, `crates/slicevcs-cli/src/projection_fuse.rs:146` and `:251`, `crates/slicevcs-cli/src/pooled_overlay.rs:17`. [Confirmed]
- Files: `crates/slicevcs-cli/src/native_git/remote.rs` (762 lines), `crates/slicevcs-cli/src/native_git.rs` (1005 lines, largest file), `crates/slicevcs-cli/src/git_import.rs` (676 lines)
- Impact: Higher review cost and higher risk of missed error paths in the most safety-sensitive code (ref publication, remote transport).
- Fix approach: Split `native_git.rs` by concern (tree conversion, commit conversion, Git process management, mirror lifecycle) and reformat the dense modules before adding features to them.

**Unreachable-arm panics in the CLI dispatcher:**
- Issue: Two inner dispatch blocks end in `_ => unreachable!()` (`crates/slicevcs-cli/src/main.rs:296`, `:312`), so a variant routed into them without its own arm would panic instead of returning a user error. The arms at `:335`-`:343` name their variants explicitly, so the compiler still flags a new, unhandled variant there. [Confirmed]
- Files: `crates/slicevcs-cli/src/main.rs`
- Impact: Low today; a CLI panic instead of a structured error if the enum grows.
- Fix approach: Replace with an explicit `Err` (for example `user_error("internal dispatch")`) or restructure the match so the compiler enforces exhaustiveness.

**Packaging depends on sibling checkouts:**
- Issue: `scripts/release/package.py` runs `git -C ../jj rev-parse HEAD` and `git -C ../slicefs rev-parse HEAD` (lines 102-103) and records those revisions in release provenance. A release cannot be packaged from a clone that lacks those sibling directories, and the paths are not configurable. [Confirmed]
- Files: `scripts/release/package.py`
- Impact: Release packaging is not reproducible on a clean machine or an isolated runner unless the layout is reproduced exactly.
- Fix approach: Take the upstream revisions as explicit arguments (or a lock file) and fail with a clear message when they are absent.

**Test-only hard-coded binary path:**
- Issue: Signature tests call `/usr/bin/ssh-keygen` directly and use `expect`, so they fail with a panic where OpenSSH is installed elsewhere. `crates/slicevcs-cli/src/signed_refs.rs:523` and `:532`; `crates/slicevcs-cli/src/guarded_refs/durable.rs:224`. Production code is correctly configurable (`crates/slicevcs-cli/src/guarded_refs.rs:80`, `:106-107` require an absolute path). [Confirmed]
- Files: `crates/slicevcs-cli/src/signed_refs.rs`, `crates/slicevcs-cli/src/guarded_refs/durable.rs`, `crates/slicevcs-cli/src/guarded_refs.rs`
- Impact: Test portability only.
- Fix approach: Resolve the binary through an environment variable or `which` in test helpers and skip with a message when it is missing.

## Known Bugs

**Confirmed code-level defects: none that break documented behaviour.** The items below are robustness gaps found in code, not reproduced failures.

**Mutex poisoning turns one panic into daemon-wide failure in the FUSE layer:**
- Symptoms: If a callback panics while holding `index` or `mutations`, every later FUSE request that locks them also panics. `crates/slicevcs-cli/src/projection_fuse.rs:59`, `:63`, `:105`, `:109`, `:323` (`self.mutations.lock().unwrap()`) show the pattern, which repeats through the file. `pooled_overlay.rs` does not share it: it uses a file lock and maps the error (`:82`). [Confirmed for the pattern; the trigger is not reproduced.]
- Files: `crates/slicevcs-cli/src/projection_fuse.rs`
- Trigger: Any panic inside a locked section (for example the `unwrap`s on `:59`-`:63` path).
- Workaround: Remount. Unmount and remount is the only recovery path documented.
- Fix approach: Map `PoisonError` to `Errno::EIO` and log, or use `lock().unwrap_or_else(|e| e.into_inner())` only where the protected state is proven consistent.

**Wall-clock retry scheduling:**
- Symptoms: Retry deadlines are stored as `now_ms()` values derived from `SystemTime` (`crates/slicevcs-cli/src/native_git/remote.rs:289`, `:361`, `:630`; `crates/slicevcs-cli/src/native_git/worker.rs:40`, `:357`, `:366`, `:370`). A backward clock step makes `retry_wait` last until the clock catches up, and a forward step releases retries early. [Suspicion, not reproduced]
- Files: `crates/slicevcs-cli/src/native_git/remote.rs`, `crates/slicevcs-cli/src/native_git/worker.rs`
- Trigger: NTP correction or manual clock change during a pending mirror retry.
- Workaround: None in code.
- Fix approach: Persist retry as elapsed-monotonic or attempt counters for in-process waits; keep wall time only for audit records.

## Security Considerations

**Authorization and signed-ref trust are the central risk surface:**
- Risk: The ref publication path trusts an SSH signature, an `allowed_signers` file, and a current ACL grant. Misconfiguration of those trust inputs, or a weakened check, would allow unauthorized ref moves.
- Files: `crates/slicevcs-cli/src/guarded_refs.rs` (accept path at `:127`-`:160`), `crates/slicevcs-cli/src/signed_refs.rs` (`verify_ssh_transition` at `:379`), `crates/slicevcs-cli/src/authorization.rs`
- Current mitigation: Paths must be absolute (`guarded_refs.rs:106-107`, `signed_refs.rs:358`, `:388`); tests cover revocation, regrant, replay, wrong key and foreign scope (`guarded_refs.rs:266`-`:335`). Signing is delegated to OpenSSH rather than custom cryptography.
- Recommendations: Add a negative test for an `allowed_signers` file that is world-writable or owned by another user. Document the required ownership of the trust files.

**Remote transport URL parsing:**
- Risk: Remote URLs are parsed by hand. The code explicitly rejects percent-encoding, SCP-style forms, unusual IPv6 and Unicode aliases (`crates/slicevcs-cli/src/native_git/remote.rs:52`-`:54`). Any accepted form that resolves differently in the downstream Git process is a possible confusion bug.
- Files: `crates/slicevcs-cli/src/native_git/remote.rs`
- Current mitigation: Rejection of ambiguous forms; only explicit local or scoped transports. [Confirmed]
- Recommendations: Fuzz the URL accepter against the Git-side parser, and keep the allow-list narrow.

**Ambient `git` binary:**
- Risk: `crates/slicevcs-cli/src/git_source.rs:10` invokes `Command::new("git")`, resolved through `PATH`. Environment variables beginning with `GIT_` are removed and global/system config is disabled (`git_source.rs:10`-`:16`), which mitigates most redirection. A hostile `git` earlier in `PATH` is not addressed. [Confirmed the lookup; impact Suspicion]
- Files: `crates/slicevcs-cli/src/git_source.rs`
- Recommendations: Resolve `git` once to an absolute path at startup and record it in provenance output.

**CI supply chain is pinned by mutable tags:**
- Risk: `.github/workflows/native-git-mirror.yml:44` uses `actions/checkout@v4`, not a commit SHA. The job runs `bash scripts/bootstrap.sh --test` from the PR head (`:35`-`:60`), guarded by a same-repository check (`if: github.event.pull_request.head.repo.full_name == github.repository`). [Confirmed]
- Files: `.github/workflows/native-git-mirror.yml`, `.github/workflows/gitflow.yml`
- Current mitigation: `permissions: contents: read`, `persist-credentials: false`, and a fork guard.
- Recommendations: Pin actions by SHA. Keep the fork guard and read-only token.

**Secrets handling:** No credential values were found in tracked source during this review. [Confirmed by search for token-like and key-like patterns; `.env` content was not read.] Keep `AGENTS.md` rules on runner configuration and private infrastructure logs.

## Performance Bottlenecks

**All writable FUSE mutations are serialized:**
- Problem: A single `mutations` mutex is held for the full rename and write sequence. `crates/slicevcs-cli/src/projection_fuse.rs:252`, `:323`.
- Cause: Correctness-first design; the docs state no performance claim is made (`docs/design/writable-fuse-callbacks.md`).
- Improvement path: Measure on the qualified runner before changing. Partition locking by directory or use per-inode locks only after the atomicity tests are extended.

**Bounded file and request sizes for writable callbacks:**
- Problem: Edited regular files are capped at 64 MiB (`crates/slicevcs-cli/src/projection_fuse.rs:11`, enforced at `:146`) and one write request at 8 MiB (`:12`, `:251`). Reads over 8 MiB are refused (`:94`). [Confirmed]
- Cause: Deliberate bounds for the experimental writable path. [Documented in `docs/design/writable-fuse-callbacks.md:23`]
- Improvement path: Raise only after a measured memory-bound test; keep `EFBIG` behaviour for oversize requests.

**Large traversal limits:** `docs/design/trusted-local-pool.md:59`-`:60` bounds traversal with `--max-commits` (default 100,000, maximum 1,000,000). Repositories beyond this bound are refused rather than scanned. [Documented]

## Fragile Areas

**Ref publication and conditional CAS:**
- Files: `crates/slicevcs-cli/src/ref_publication.rs` (372 lines), `crates/slicevcs-cli/src/guarded_refs/durable.rs` (333 lines), `crates/slicevcs-cli/src/native_git/worker.rs`
- Why fragile: Correctness depends on ordering of durable receipts, policy-lock revalidation and Git ref CAS across processes. `docs/design/local-mirror-worker.md:17`-`:21` describes a multi-step recheck that must not be reordered.
- Safe modification: Change only with the corresponding test in `tests/ref_publication.sh` and `tests/git_mirror_worker.sh`, run on the isolated runner.
- Test coverage: The Rust unit tests in `durable.rs` use `expect` and real `ssh-keygen`; crash-between-steps behaviour is covered by the documented fixture only, not by power-loss tests.

**Pool lease and lock files:**
- Files: `crates/slicevcs-cli/src/pool.rs` (303 lines), `crates/slicevcs-cli/src/pooled_overlay.rs` (291 lines)
- Why fragile: Admission is decided by `try_lock` / `try_lock_shared` on a file named `lease` (`pool.rs:12`, `:78`-`:83`). Missing engine lock files are recreated under the lease (`pool.rs:195`-`:201`), and a test confirms that immutable open does not repair them (`pool.rs:277`-`:281`). All `unwrap`s in `pool.rs` are inside its test module (`pool.rs:245` onward); the production paths propagate errors. [Confirmed]
- Safe modification: Preserve the lease-then-chunk-lock ordering. Never upgrade a shared lease in place (`pooled_overlay.rs:84`-`:85`).
- Test coverage: `tests/multi_root_pool.sh`, `tests/pooled_overlay_publication.sh` exist but run outside the in-repo CI (see Test Coverage Gaps).

**Git object conversion fixed to SHA-1:**
- Files: `crates/slicevcs-cli/src/native_git.rs:350` (rejects any repo whose `rev-parse --show-object-format` is not `sha1`), `:366` (`init --object-format=sha1`), `crates/slicevcs-cli/src/git_import.rs:501`.
- Why fragile: Any upstream Git repository created with SHA-256 objects is refused. [Confirmed]
- Status: [Documented] as an interoperability boundary in `README.md:104` ("stock Git is not a drop-in native client").
- Safe modification: Keep the refusal explicit; add a version or capability check before any SHA-256 work.

**Writable FUSE file operations are deliberately narrow:**
- Files: `crates/slicevcs-cli/src/projection_fuse.rs:210`, `:219`, `:250`-`:271`, `:315`-`:322`, `:352`
- Why fragile: Rename is same-directory only; flags (`RENAME_EXCHANGE`, `RENAME_NOREPLACE`, whiteout) return `ENOTSUP` (`:315`-`:322`). Mkdir, chmod, hard links, cross-directory rename and directory handle refresh are absent. [Documented in `docs/design/writable-fuse-callbacks.md:38`-`:42` and `docs/design/writable-fuse-rename.md:17`, `:34`]
- Safe modification: Extend with an explicit `ENOTSUP` default and a negative test for each new operation, as the existing design docs require.

**Linux-only runtime:**
- Files: `crates/slicevcs-cli/src/projection_fuse.rs` (FUSE), `scripts/mirror-supervise.py:130` ("Verify procfs access before launching any subprocess")
- Why fragile: FUSE and procfs are Linux interfaces. The README qualification is Linux x86-64 GNU only. The local development machine used for this review is Darwin, so any Darwin build or test run will not exercise these paths. [Documented in `README.md:17`; the procfs dependency is Confirmed]

## Scaling Limits

**Garbage collection disabled:**
- Current capacity: No automatic or manual GC. `crates/slicevcs-cli/src/backend.rs:227`-`:229` returns `BackendError::Unsupported` by design.
- Limit: Store size grows with history and chunks; no reclamation.
- Scaling path: Cross-root retention, active-reader tracking and safe prune are roadmap item #3 and M5 (`docs/roadmap.md`). [Documented]

**Independent pools do not deduplicate staged payloads:** `docs/design/trusted-local-pool.md:139`-`:140`. [Documented]

**Full packed history qualification:** 5,508 commits / 677 refs / 45,598 reachable objects (`docs/roadmap.md`, M2 snapshot). Larger repositories have no measured bound. [Documented]

## Dependencies at Risk

**SHA-1 Git object format:** Hard-coded (`native_git.rs:366`, `git_import.rs:501`). SHA-1 is deprecated for Git object integrity in new work; the design depends on matching stock Git's format for the mirror. [Suspicion for long-term risk; Confirmed hard-coding]

**External OpenSSH `ssh-keygen`:** Signature creation and verification shell out to OpenSSH (`signed_refs.rs:353`, `:379`). Output parsing and exit-status handling must track OpenSSH behaviour. [Confirmed dependency; parsing robustness Suspicion]

**External sibling repositories:** `../jj` and `../slicefs` are pinned to exact commits and verified by `scripts/bootstrap.sh:46`-`:59`. `scripts/release/package.py:102`-`:103` records the sibling revisions in `BUILD-INFO.json` but does not itself compare them with those pins. [Confirmed]

**Rust toolchain:** Pinned by `rust-toolchain.toml` and `Cargo.lock` (both present). Positive: `cargo build --locked` is used in CI (`.github/workflows/native-git-mirror.yml`).

## Missing Critical Features

**Authenticated multi-client remote (M4):** Not implemented. `docs/roadmap.md` marks issues #9, #5, #8, #14 as planned. No remote server, authenticated protocol or revocation audit exists in code beyond local signed-ref checks. [Documented]

**Three-way merge and rebase (M3):** Not implemented (`docs/roadmap.md`, issues #11 and #10). Editing is limited to staged regular-file changes. [Documented]

**Power-loss durability:** Not claimed. Fsync is used (for example `projection_fuse.rs:352`, `native_git.rs:151`-`:153`, `backend.rs:69`-`:79`), but `docs/design/writable-fuse-callbacks.md:34`-`:37` and `docs/design/writable-fuse-rename.md:38` state no power-loss test exists. [Documented]

**Isolation against hostile processes:** Not provided. `docs/design/trusted-local-pool.md:70`-`:80` states pooling is for cooperating local processes only.

**Default-enabled mirror:** Policy is on by default but inert until a destination is configured (`README.md:193`-`:196`, `docs/design/local-mirror-worker.md:13`). [Documented; noted so readers do not mistake inert defaults for live mirroring]

## Test Coverage Gaps

**Integration tests outside CI:**
- What's not tested in CI: The repository has one Rust-oriented workflow that runs the native Git mirror fixtures (`.github/workflows/native-git-mirror.yml`) and one PR-policy workflow (`.github/workflows/gitflow.yml`). The remaining shell suites (`tests/writable_fuse_callbacks.sh`, `tests/writable_fuse_rename.sh`, `tests/writable_projection.sh`, `tests/multi_root_pool.sh`, `tests/pooled_overlay_publication.sh`, `tests/product_tranche2.sh`, `tests/product_tranche3.sh`, `tests/whole_workspace_replay.sh`, `tests/retention_inventory.sh`, `tests/ref_publication.sh`, `tests/fixed_revision_mount.sh`, `tests/format_guard.sh`, `tests/git_import_corpus.sh`, `tests/git_import_fixture.sh`, `tests/metadata_diff.sh`, `tests/pooled_immutable.sh`, `tests/pooled_overlay.sh`, `tests/product_integration.sh`, `tests/projection_smoke.sh`, `tests/smoke.sh`) have no workflow in the repository. [Confirmed by workflow listing; the release gate in `docs/release.md` and `AGENTS.md` assigns them to an isolated runner.]
- Files: `tests/*.sh`, `.github/workflows/`
- Risk: Regressions in writable FUSE, pooling and ref publication surface only when the isolated runner is used.
- Priority: High for writable FUSE and ref publication.

**Sample of unwrap-heavy test setup:** Tests use `unwrap` and `expect` extensively (`guarded_refs.rs` 58 occurrences in the file, `packed_trees.rs` 49, `signed_refs.rs` 37). Failure messages are therefore often opaque. [Confirmed counts]
- Priority: Low.

**Power-loss and crash-between-steps:** Only fixture-level pause tests exist (`docs/design/local-mirror-worker.md:25`). No fault-injection suite for `ref_publication.rs` receipt ordering. [Documented]
- Priority: High before M4.

**Non-Linux paths:** Not exercised by any in-repo run on Darwin. [Documented]
- Priority: Medium.

---

*Concerns audit: 2027-01-01*
