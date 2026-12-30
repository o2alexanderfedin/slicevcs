#!/usr/bin/env bash
# Exact-binary qualification for the three intentionally separate boundaries.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
test -c /dev/fuse
here=$(cd "$(dirname "$0")" && pwd)
root="$WORKROOT/product-tranche2"
mkdir "$root"
# These shared-pool cases include immutable real mounts across members,
# concurrent private overlay updates over a common mounted base, independent
# reads, unchanged base bytes AND an unchanged pool/metadata inventory.
WORKROOT="$root" bash "$here/pooled_immutable.sh"
WORKROOT="$root" bash "$here/pooled_overlay.sh"
# Separate exclusive workspace FUSE callbacks, including actual POSIX
# read/write, stale handles, fsync, unmount and commit of mounted edits.
for packed in 0 1; do
    WORKROOT="$root" PACKED_TREES="$packed" bash "$here/writable_fuse_callbacks.sh"
done
echo PRODUCT_TRANCHE2_FUSE_PASS
