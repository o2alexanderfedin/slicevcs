#!/usr/bin/env bash
# RUSTC_WORKSPACE_WRAPPER: only the crates of this workspace are instrumented,
# not Jujutsu or SliceFS.
exec "$@" -C instrument-coverage
