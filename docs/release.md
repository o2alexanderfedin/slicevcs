# SliceVCS pre-alpha release gates

Linux x86-64 GNU only. Release qualification is performed in a trusted,
isolated runner repository, not by exposing a personal self-hosted runner to
untrusted public pull-request code.

1. Qualify and merge product changes into develop. Create release/vX.Y.Z from
   an exact verified develop commit, update the package manifest and Cargo.lock
   consistently and write versioned release notes. Keep unmerged features out.
2. Pin exact source revision and dependency revisions, bootstrap fresh, verify
   the lockfile and run `cargo build --locked --release -p slicevcs`,
   all locked release-mode unit tests (explicit serial harness for v0.3.0 due to [#91](https://github.com/o2alexanderfedin/slicevcs/issues/91); do not skip tests or omit real concurrent-process fixtures), and actual Linux FUSE/runtime qualification
   in the trusted isolated runner. Keep all historical regression gates.
3. For releases containing the native Git mirror, additionally run actual CLI
   mirror fixtures with that optimized binary in both tree layouts, including
   scoped remote/loopback and supervisor. For v0.3.0, the explicit
   GitHub/Dispatcher pilot is a separate required check. Do not claim a fixture
   is the external pilot or bypass a failed/incomplete gate.
4. Run `cargo metadata --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu`
   (only crates for the released platform) and
   `scripts/release/package.py` with the exact qualified source commit,
   executable, metadata, real FUSE test log and successful runtime gate log.
   Verify the archive checksum, extracted executable hash and version, included
   release notes, supervisor script, dependency inventory, licenses and BUILD-INFO provenance.
   Packaging stops when a third-party crate has no license text. See
   [third-party-licenses](../third-party-licenses/README.md).
5. Review qualification and verify the release PR GitFlow route. Only merge
   to main after the exact candidate passes; verify the resulting main tree
   exactly matches that qualified candidate. Do not fabricate build provenance:
   BUILD-INFO records the actual compilation commit and tree, which need not
   be the later GitFlow merge commit.
6. Publish the verified candidate as a GitHub prerelease with a tag pointing
   to that matching main commit and all three package assets. Never overwrite
   a version or publish an empty/source-only release as a qualified binary.
   Verify published tag/assets and backmerge main to develop.

See the versioned notes under [releases](releases/) for actual evidence and
limitations. Credentials and private infrastructure logs stay private.
