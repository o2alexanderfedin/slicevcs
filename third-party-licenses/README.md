# License texts missing from published crates

Some crates do not include their license text in the archive on crates.io.
The release package must still contain it, so the exact upstream text is kept
here.

`SOURCES.json` names the repository, commit and path of each text. The commit
is the one recorded in the crate's own `.cargo_vcs_info.json`. Do not edit the
texts.

Packaging fails when a crate has no license text. To fix that, or after a
version change in `Cargo.lock`:

1. Check whether the new crate archive now contains a license file. If it
   does, delete the entry here.
2. Otherwise copy the text from the commit in `.cargo_vcs_info.json`, and add
   its entry and SHA-256 to `SOURCES.json`.
3. Run `python3 tests/release_notices.py`.
