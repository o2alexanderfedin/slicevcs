#!/usr/bin/env bash
# Exact-binary combined qualification, including tranche 2 regression gates.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
test -c /dev/fuse
here=$(cd "$(dirname "$0")" && pwd)
root="$WORKROOT/product-tranche3"
mkdir "$root"
# Includes #59's corrected previous callback fixture (cross-directory
# rename rejection, not same-directory rename rejection).
WORKROOT="$root" bash "$here/product_tranche2.sh"
for packed in 0 1; do
    WORKROOT="$root" PACKED_TREES="$packed" bash "$here/writable_fuse_rename.sh"
done
# Runs both legacy v5 alpha and packed v6 beta members, each with blocked
# publication while a shared immutable reader is live, then safe publish
# and stale-stage refusal after the shared reader is released.
WORKROOT="$root" bash "$here/pooled_overlay_publication.sh"
echo PRODUCT_TRANCHE3_FUSE_PASS
