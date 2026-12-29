# <img src="docs/assets/slicevcs-logo.svg" alt="SliceVCS" width="480">

General-purpose version control for source code, binaries, datasets and entire
workspaces, using SliceFS as the native content store and Jujutsu as the VCS
engine. This private project is under implementation, not production-ready.

- [Architecture and delivery gates](docs/architecture.md)
- [Implementation epic #1](https://github.com/o2alexanderfedin/slicevcs/issues/1)

## Development

The first product crate uses pinned sibling source checkouts rather than
forking either upstream. Check out Jujutsu at
`7c41378fabc3603d72c4b77fc3ab77cc0aab1412` in `../jj` and SliceFS at
`b09850e4621a3a94cf9fba5961dbd458a0e74359` in `../slicefs`.
Build/test on Rust 1.100.0 (Linux x86_64 first). The runner resolves dependencies,
records Cargo.lock and runs the test gates on an isolated Mac Pro Linux
container. The committed lock file and release packaging are still pending.

```sh
cargo build -p slicevcs
cargo test -p slicevcs
```

The binary offers Jujutsu commands and SliceVCS-specific `init-slice`,
`project-add`, `project-read` and `project-mount` commands. Use disposable
repositories only; this milestone has no network service, writable projection,
cross-client guarantee or supported migration from the experiment.
