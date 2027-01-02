#!/usr/bin/env bash
# Bootstrap the exact sibling source dependencies of this SliceVCS checkout.
set -euo pipefail
die() { printf 'slicevcs bootstrap: %s\n' "$*" >&2; exit 1; }
usage() {
    cat <<'HELP'
Usage: scripts/bootstrap.sh [--release] [--test | --prepare-only]
  Default: prepare pinned siblings and cargo build --locked -p slicevcs.
  --release        Build/test the release profile.
  --test           Run cargo test --locked instead of build.
  --prepare-only   Check/fetch dependencies without running cargo.
Existing sibling directories must be clean Git worktrees at the exact pins.
JJ is prepared from its upstream pin plus the checked-in, verified native-ignore patch.
See docs/build.md for prerequisites, paths and safety details.
HELP
}
mode=build
release=()
for option in "$@"; do
    case "$option" in
        --release) release=(--release) ;;
        --test) [[ "$mode" == build ]] || die "choose only one mode"; mode=test ;;
        --prepare-only) [[ "$mode" == build ]] || die "choose only one mode"; mode=prepare ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; die "unknown option: $option" ;;
    esac
done
[[ "$mode" != prepare || "${#release[@]}" == 0 ]] || die "--release requires build or test"
[[ "$(uname -s)" == Linux ]] || die "this bootstrap targets Linux; see docs/build.md"
command -v git >/dev/null || die "Git is required"
# Repository-routing overrides could direct an otherwise local Git command at
# unrelated state. Reject them instead of changing their meaning silently.
for var in GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_QUARANTINE_PATH; do
    [[ ! -v "$var" ]] || die "unset $var before running the bootstrap"
done
if [[ "$mode" != prepare ]]; then
    command -v cargo >/dev/null || die "Cargo/Rustup is required; see docs/build.md"
fi
# Resolve the checkout independently of the caller's working directory.
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
parent=$(dirname -- "$root")
[[ -f "$root/Cargo.toml" && -f "$root/Cargo.lock" ]] || die "run from the SliceVCS checkout"
git_root=$(git -C "$root" rev-parse --show-toplevel) || die "not a Git checkout"
[[ "$(cd -- "$git_root" && pwd -P)" == "$root" ]] || die "not the root of a Git checkout"
# Exact source pins used by the locked workspace and qualification. Update
# together with the README/CI pins when deliberately changing dependencies.
jj_base_pin=7c41378fabc3603d72c4b77fc3ab77cc0aab1412
jj_patch_tree=77379f62671fc943976749e449d3849d8c7d78c4
jj_pin=52ef94d4a9df4da33e41792db5bc4746bf89d6a6
slicefs_pin=b09850e4621a3a94cf9fba5961dbd458a0e74359

# These checks do not change existing refs, index or checkout. Ignore generated
# ignored files, but reject modified, staged, untracked and dirty submodule data.
verify() {
    local path=$1 pin=$2 actual top status marked
    [[ ! -L "$path" && -d "$path" ]] || die "not an ordinary directory: $path"
    top=$(GIT_OPTIONAL_LOCKS=0 git -C "$path" rev-parse --show-toplevel 2>/dev/null) ||
        die "not an independent Git worktree: $path"
    [[ "$(cd -- "$top" && pwd -P)" == "$(cd -- "$path" && pwd -P)" ]] ||
        die "not the root of an independent Git worktree: $path"
    actual=$(GIT_OPTIONAL_LOCKS=0 git -C "$path" rev-parse --verify HEAD) || die "no HEAD: $path"
    [[ "$actual" == "$pin" ]] || die "$path is at $actual; required $pin; no checkout changed"
    status=$(GIT_OPTIONAL_LOCKS=0 git -c core.fsmonitor=false -C "$path" status --porcelain=v1 --untracked-files=all --ignore-submodules=none) ||
        die "cannot inspect worktree: $path"
    [[ -z "$status" ]] || die "$path has local changes; no checkout changed"
    # Git status may hide files marked assume-unchanged or skip-worktree.
    # Refuse such index state (including sparse worktrees), rather than trust it.
    marked=$(GIT_OPTIONAL_LOCKS=0 git -C "$path" ls-files -v | awk '/^[a-zS] / {print}') ||
        die "cannot inspect index flags: $path"
    [[ -z "$marked" ]] || die "$path has hidden/sparse index entries; no checkout changed"
}
exists() { [[ -e "$1" || -L "$1" ]]; }
# Validate *all* existing dependencies before fetching anything.
if exists "$parent/jj"; then verify "$parent/jj" "$jj_pin"; fi
if exists "$parent/slicefs"; then verify "$parent/slicefs" "$slicefs_pin"; fi
stage=
cleanup() {
    if [[ -n "$stage" ]]; then rm -rf -- "$stage"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
prepare() {
    local name=$1 url=$2 pin=$3 target="$parent/$1"
    if exists "$target"; then verify "$target" "$pin"; return; fi
    # Construct only a private disposable checkout on the same filesystem.
    # A failed fetch leaves no incomplete dependency at its public path.
    stage=$(mktemp -d -- "$parent/.slicevcs-bootstrap-$name.XXXXXXXX")
    git -c core.hooksPath=/dev/null init -q --template= --object-format=sha1 "$stage/repo"
    git -C "$stage/repo" remote add origin "$url"
    local upstream="$pin"
    if [[ "$name" == jj ]]; then upstream="$jj_base_pin"; fi
    git -C "$stage/repo" -c core.hooksPath=/dev/null fetch --depth 1 --no-tags origin "$upstream"
    git -C "$stage/repo" -c core.hooksPath=/dev/null -c advice.detachedHead=false checkout --detach "$upstream"
    verify "$stage/repo" "$upstream"
    if [[ "$name" == jj ]]; then
        # Patch only this newly fetched private checkout. Never edit an existing
        # user checkout (even if it is the old, clean upstream pin).
        git -C "$stage/repo" apply --index --binary "$root/patches/jj-native-ignore.patch"
        local tree derived
        tree=$(git -C "$stage/repo" write-tree)
        [[ "$tree" == "$jj_patch_tree" ]] || die "derived JJ tree does not match the pinned patch"
        derived=$(GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
            GIT_AUTHOR_NAME='SliceVCS dependency patch' GIT_AUTHOR_EMAIL='dependencies@slicevcs.invalid' \
            GIT_AUTHOR_DATE='@0 +0000' GIT_COMMITTER_NAME='SliceVCS dependency patch' \
            GIT_COMMITTER_EMAIL='dependencies@slicevcs.invalid' GIT_COMMITTER_DATE='@0 +0000' \
            git -C "$stage/repo" -c i18n.commitEncoding=UTF-8 commit-tree --no-gpg-sign "$tree" \
            -p "$jj_base_pin" -m 'SliceVCS reproducible native ignore dependency patch')
        [[ "$derived" == "$jj_pin" ]] || die "derived JJ commit does not match the pin"
        git -C "$stage/repo" -c core.hooksPath=/dev/null -c advice.detachedHead=false checkout --detach "$derived"
    fi
    verify "$stage/repo" "$pin"
    # GNU mv -T -n never nests the checkout in an existing directory or
    # replaces it. Detect the no-op race even on versions returning success.
    mv -T -n -- "$stage/repo" "$target"
    [[ ! -e "$stage/repo" ]] || die "destination appeared during fetch: $target; left untouched"
    rm -rf -- "$stage"
    stage=
    verify "$target" "$pin"
}
prepare jj https://github.com/jj-vcs/jj.git "$jj_pin"
prepare slicefs https://github.com/o2alexanderfedin/slicefs.git "$slicefs_pin"
verify "$parent/jj" "$jj_pin"
verify "$parent/slicefs" "$slicefs_pin"
printf 'Pinned sibling dependencies ready: %s\n' "$parent"
if [[ "$mode" != prepare ]]; then
    cd -- "$root"
    cargo "$mode" --locked -p slicevcs "${release[@]}"
fi
