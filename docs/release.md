# First release gate

SliceVCS 0.1.0 is planned as the first **private pre-alpha** release,
Linux x86-64 GNU only. It is not a stable VCS or production release.

Before publishing:
1. Qualify and merge the product foundation and isolated experiment to develop.
2. Commit the actual resolved Cargo.lock from the successful foundation run;
   verify all pinned dependency revisions and the declared dual license.
3. Open a release/0.1.0 PR to main, check GitFlow and exact qualified code.
   Do not promote unverified implementation.
4. Run the manual release candidate workflow on main with the exact main commit,
   version 0.1.0, and publish=false. The release build uses --locked, actual
   Linux FUSE tests and immutable source pins, then produces archive, SHA256SUMS,
   build information and dependency notice inventory. Review dependency notices
   and the raw test artifact; resolve any missing license obligations before
   distribution. This inventory is not by itself a legal compliance audit.
5. With the exact tested main commit and candidate provenance, run the workflow
   with publish=true (it repeats all release qualification). It creates an
   explicitly private GitHub prerelease and refuses to overwrite an existing
   version. Verify GitHub assets and checksum; backmerge main into develop.

The workflow requires the Mac Pro dispatcher job-local nested Docker daemon,
device access and the FUSE mount gate. No fallback to CLI-only validation.
