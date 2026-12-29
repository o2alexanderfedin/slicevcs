# SliceVCS 0.1.0 pre-alpha release gate

The first release targets Linux x86-64 GNU. It is an early development
release, not a stable VCS or production filesystem.

1. Qualify and merge the product foundation and isolated experiment in develop.
2. Commit the actual resolved Cargo.lock and verify pinned dependency revisions.
3. Create release/0.1.0 from qualified develop, validate the GitFlow route
   and merge to main. No unverified functional code may be promoted.
4. Build the exact main commit with `cargo build --locked --release -p slicevcs`,
   run locked release-mode unit tests and actual read-only Linux FUSE integration
   checks (`scripts/release/verify-mounted.sh`) in the trusted isolated
   self-hosted environment. The public repository does not run untrusted
   pull-request code on a personal runner. Release qualification is orchestrated
   separately by the maintainers in a trusted runner repository; no credentials
   or infrastructure logs are published here.
5. Run `cargo metadata --locked --format-version 1` and the packaging
   script `scripts/release/package.py` with the exact source commit,
   qualified binary, metadata, and FUSE_PASS log. The archive includes
   licenses, exact dependency inventory/notice files and build information;
   verify the SHA-256 and review license obligations before distribution.
6. Publish the actual verified candidate as GitHub prerelease v0.1.0 with
   matching commit and assets; do not overwrite a version or publish an
   empty/source-only release as a qualified binary. Backmerge main to develop.

The previous private-repository release-dispatch workflow is intentionally
not active in this public repository. The same test and packaging scripts are
used by the trusted release runner rather than opening a personal self-hosted
runner to public repository jobs.
