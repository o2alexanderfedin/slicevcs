# Build SliceVCS from source

The source bootstrap replaces the manual three-repository setup with one
command after cloning SliceVCS. It is intended for Linux x86-64, the current
qualification platform, with Git, Bash, GNU coreutils, and Rustup/Cargo
available. Rust 1.100.0 is selected by the committed `rust-toolchain.toml`.
Use your distribution's usual Rust/native-build dependencies (C compiler,
linker, pkg-config and FUSE3 development/runtime packages as applicable).
No system packages are installed or privileged commands run by the script.
Cargo/Rustup may download the declared toolchain and locked crate sources.

```sh
git clone https://github.com/o2alexanderfedin/slicevcs.git
cd slicevcs
./scripts/bootstrap.sh
# Or build optimized binaries / run the locked Rust test suite:
./scripts/bootstrap.sh --release
./scripts/bootstrap.sh --test
# Fetch/check dependencies only:
./scripts/bootstrap.sh --prepare-only
```

Check out the desired SliceVCS branch or tag first (only revisions containing
this script support this command). It resolves the checkout location from
its own path, so calling it from a different working directory works.

## Source pins and existing checkouts

Cargo's path dependencies require the following sibling layout:

```text
parent/
  slicevcs/
  jj/       e43d9bb7724924d43be726e4f1d673f5f692e4cc (derived clean commit)
  slicefs/  b09850e4621a3a94cf9fba5961dbd458a0e74359
```

The exact commits are pinned by the script and correspond to the current
locked source configuration. For native-ignore support, bootstrap fetches the
upstream JJ base `7c41378fabc3603d72c4b77fc3ab77cc0aab1412`, applies the
checked-in Apache-2.0-compatible [patch](../patches/jj-native-ignore.patch)
only in a fresh private checkout, then checks the derived tree
`54e66329a697f4289cbe6f7c12e477ca9da7d559` and deterministic commit
`e43d9bb7724924d43be726e4f1d673f5f692e4cc`. The commit uses a fixed
author, committer, date, message and parent, without signing or relying on
user identity; a patch mismatch fails closed. It is not an upstream Git tag
or a separately downloaded fork. Cargo lockfile and SliceFS pin are unchanged.
The script validates all existing siblings before
network transfers. An existing sibling is accepted only when it is an
independent Git worktree at the exact commit with no modified, staged,
untracked or dirty-submodule files (Git-ignored generated files are not
counted). It also refuses hidden/sparse index entries, symlinks, non-Git
directories, wrong pins and Git environment variables redirecting repository state. It never
fetches into, resets, cleans, stashes, switches or overwrites them. Their
configured Git remotes need not match because the full commit ID is checked.

Missing dependencies are fetched by exact upstream SHA into private temporary
sibling directories, checked out detached, and (for JJ) derived as above,
verified clean at the required pin, then moved without clobbering a destination.
A previous unmodified JJ sibling at the original upstream pin is deliberately
refused unchanged; use a new parent directory for this revision, rather than
resetting or modifying an existing checkout. Direct Cargo builds of the new
SliceVCS require the derived JJ API: run `bootstrap.sh --prepare-only` first.
If the fetch fails, no incomplete public checkout is installed.
If the second fetch fails after the first succeeds, the already-complete first
dependency remains available on retry. A checkout modified concurrently is
not supported; Git and Cargo should have exclusive use of the checkout during
the build.

If a sibling already contains your work, use a new parent directory and clone
SliceVCS there, rather than resetting your working tree. The final command is
`cargo build --locked -p slicevcs`, or the locked test equivalent. The debug
binary is normally `target/debug/slicevcs`; release is normally
`target/release/slicevcs` (Cargo target directory configuration can override
these paths).

## FUSE qualification vs compilation

A successful compile alone does not qualify mounted behavior. To exercise
real FUSE mounts, use a Linux host/container with an actual `/dev/fuse` device
and appropriate FUSE permissions, `fusermount3`, and the required test tools
(e.g. Python 3 and Git). A container without the device or permission cannot
substitute mock checks for a mounted test. Use only disposable repositories
while SliceVCS remains pre-alpha.

The bootstrap's offline synthetic repository fixture is
`bash tests/bootstrap.sh`. It blocks network connections, uses local Git
repositories with synthetic pins, and mocks Cargo to verify arguments. It
does not establish that the real upstream pins compile or that FUSE works.
The release/CI gate remains a fresh real dependency bootstrap, locked build
and tests, and the existing applicable real mounted qualification.

## Why not Cargo Git dependencies immediately?

Pinned Cargo Git dependencies could remove even the sibling checkout
requirement in the future. Their commit IDs can be part of Cargo.lock, and
Cargo manages checkout/cache isolation. That is preferable to manually
mutating developer checkouts. However, this workspace depends on several
crates within the Jujutsu and SliceFS monorepos, and its root Cargo.toml also
patches crates.io's fuser to SliceFS's modified vendor/fuser. Moving only the
top-level dependencies risks duplicate source identities, mismatched
transitive path crates, or silently using the wrong FUSE implementation.
Cargo Git resolution must reproduce the vendored fuser patch and use coherent
source IDs across the complete dependency graph, with a freshly reviewed and
locked dependency graph. Keep the present exact path-based lock unchanged
until that separate migration passes clean-build and mounted qualification.
