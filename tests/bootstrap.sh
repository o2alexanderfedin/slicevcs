#!/usr/bin/env bash
# Offline fixture: real Git repositories, local-only fetches and mock Cargo.
set -euo pipefail
src=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_ALLOW_PROTOCOL=file
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=$GIT_AUTHOR_NAME GIT_COMMITTER_EMAIL=$GIT_AUTHOR_EMAIL
mkdir -p "$work/remotes" "$work/bin"
for name in jj slicefs; do
    git init -q --template= "$work/remotes/$name"
    printf '%s pinned\n' "$name" > "$work/remotes/$name/source"
    git -C "$work/remotes/$name" add source
    git -C "$work/remotes/$name" commit -qm pinned
done
jj_base_pin=$(git -C "$work/remotes/jj" rev-parse HEAD)
fs_pin=$(git -C "$work/remotes/slicefs" rev-parse HEAD)
printf 'patched native ignore\n' >> "$work/remotes/jj/source"
git -C "$work/remotes/jj" diff --binary > "$work/native-ignore.patch"
git -C "$work/remotes/jj" add source
jj_patch_tree=$(git -C "$work/remotes/jj" write-tree)
jj_pin=$(GIT_AUTHOR_NAME='SliceVCS dependency patch' GIT_AUTHOR_EMAIL='dependencies@slicevcs.invalid' \
    GIT_AUTHOR_DATE='@0 +0000' GIT_COMMITTER_NAME='SliceVCS dependency patch' \
    GIT_COMMITTER_EMAIL='dependencies@slicevcs.invalid' GIT_COMMITTER_DATE='@0 +0000' \
    git -C "$work/remotes/jj" -c i18n.commitEncoding=UTF-8 commit-tree --no-gpg-sign "$jj_patch_tree" \
    -p "$jj_base_pin" -m 'SliceVCS reproducible native ignore dependency patch')
git -C "$work/remotes/jj" reset --hard -q "$jj_base_pin"
printf 'moving remote branch\n' >> "$work/remotes/jj/source"
git -C "$work/remotes/jj" commit -qam newer
other=$(git -C "$work/remotes/jj" rev-parse HEAD)

# Only the fixture copy gets synthetic commit IDs. Git URL rewrites are local,
# network access is forbidden, and no production pin override is exposed.
export GIT_CONFIG_COUNT=2
export GIT_CONFIG_KEY_0="url.file://$work/remotes/jj.insteadOf"
export GIT_CONFIG_VALUE_0=https://github.com/jj-vcs/jj.git
export GIT_CONFIG_KEY_1="url.file://$work/remotes/slicefs.insteadOf"
export GIT_CONFIG_VALUE_1=https://github.com/o2alexanderfedin/slicefs.git
export CARGO_LOG="$work/cargo.log"
cat > "$work/bin/cargo" <<'MOCK'
#!/usr/bin/env bash
printf '%s|%s\n' "$PWD" "$*" >> "$CARGO_LOG"
MOCK
chmod +x "$work/bin/cargo"
export PATH="$work/bin:$PATH"
make_checkout() {
    local where="$work/$1/slicevcs"
    mkdir -p "$where/scripts" "$where/patches"
    cp "$work/native-ignore.patch" "$where/patches/jj-native-ignore.patch"
    git init -q --template= "$where"
    sed -e "s/^jj_base_pin=.*/jj_base_pin=$jj_base_pin/" \
        -e "s/^jj_patch_tree=.*/jj_patch_tree=$jj_patch_tree/" \
        -e "s/^jj_pin=.*/jj_pin=$jj_pin/" -e "s/^slicefs_pin=.*/slicefs_pin=$fs_pin/" \
        "$src/scripts/bootstrap.sh" > "$where/scripts/bootstrap.sh"
    chmod +x "$where/scripts/bootstrap.sh"
    touch "$where/Cargo.toml" "$where/Cargo.lock"
}
reject() {
    if "$@" >"$work/reject.log" 2>&1; then
        printf 'Unexpected success: %s\n' "$*" >&2; exit 1
    fi
}
make_checkout first
main="$work/first/slicevcs/scripts/bootstrap.sh"
# Call outside the checkout. Exact old pin must win over the moving branch.
(cd "$work"; "$main")
test "$(git -C "$work/first/jj" rev-parse HEAD)" = "$jj_pin"
test "$(git -C "$work/first/slicefs" rev-parse HEAD)" = "$fs_pin"
test "$(git -C "$work/first/jj" status --porcelain)" = ""
test "$(git -C "$work/first/jj" rev-parse HEAD^{tree})" = "$jj_patch_tree"
test "$(git -C "$work/first/jj" rev-parse HEAD^)" = "$jj_base_pin"
grep -Fx 'patched native ignore' "$work/first/jj/source"
# No silent modification of a previously prepared clean upstream sibling.
git -C "$work/first/jj" checkout -q --detach "$jj_base_pin"
reject "$main"
test "$(git -C "$work/first/jj" rev-parse HEAD)" = "$jj_base_pin"
git -C "$work/first/jj" checkout -q --detach "$jj_pin"
grep -Fx "$work/first/slicevcs|build --locked -p slicevcs" "$CARGO_LOG"
"$main" --test --release
grep -Fx "$work/first/slicevcs|test --locked -p slicevcs --release" "$CARGO_LOG"
"$main" --prepare-only
test "$(wc -l < "$CARGO_LOG")" = 2
make_checkout second
GIT_AUTHOR_NAME='Different user' GIT_AUTHOR_EMAIL='another@example.invalid' \
    GIT_COMMITTER_NAME='Different committer' GIT_COMMITTER_EMAIL='other@example.invalid' \
    GIT_AUTHOR_DATE='2001-01-01T12:00:00+02:00' GIT_COMMITTER_DATE='2002-02-03T15:00:00-07:00' \
    "$work/second/slicevcs/scripts/bootstrap.sh" --prepare-only
test "$(git -C "$work/second/jj" rev-parse HEAD)" = "$jj_pin"
test "$(git -C "$work/second/jj" status --porcelain)" = ""
# Refuse mismatched and dirty checkouts, without altering files or invoking Cargo.
git -C "$work/first/jj" fetch -q --depth 1 origin "$other"
git -C "$work/first/jj" checkout -q --detach "$other"
reject "$main"
test "$(git -C "$work/first/jj" rev-parse HEAD)" = "$other"
git -C "$work/first/jj" checkout -q --detach "$jj_pin"
printf 'preserve dirty edit\n' > "$work/first/jj/source"
reject "$main"
test "$(cat "$work/first/jj/source")" = 'preserve dirty edit'
git -C "$work/first/jj" restore source
git -C "$work/first/jj" update-index --assume-unchanged source
reject "$main"
git -C "$work/first/jj" update-index --no-assume-unchanged source
printf untracked > "$work/first/slicefs/local.txt"
reject "$main"
test "$(cat "$work/first/slicefs/local.txt")" = untracked
test "$(wc -l < "$CARGO_LOG")" = 2
# Preflight both: if the second is unsafe, the first must not be fetched.
make_checkout collision
mkdir "$work/collision/slicefs"
printf 'do not clobber' > "$work/collision/slicefs/keep"
reject "$work/collision/slicevcs/scripts/bootstrap.sh"
test ! -e "$work/collision/jj"
test "$(cat "$work/collision/slicefs/keep")" = 'do not clobber'
make_checkout symlink
ln -s "$work/remotes/jj" "$work/symlink/jj"
reject "$work/symlink/slicevcs/scripts/bootstrap.sh"
test -L "$work/symlink/jj"
test ! -e "$work/symlink/slicefs"
make_checkout override
reject env GIT_DIR="$work/remotes/jj/.git" "$work/override/slicevcs/scripts/bootstrap.sh"
test ! -e "$work/override/jj"
test ! -e "$work/override/slicefs"
# Fetch failure cannot leave a partially cloned public dependency or scratch.
make_checkout failed
sed -i 's/^jj_base_pin=.*/jj_base_pin=0000000000000000000000000000000000000001/' "$work/failed/slicevcs/scripts/bootstrap.sh"
reject "$work/failed/slicevcs/scripts/bootstrap.sh"
test ! -e "$work/failed/jj"
test ! -e "$work/failed/slicefs"
test -z "$(find "$work/failed" -maxdepth 1 -name '.slicevcs-bootstrap-*' -print -quit)"
test "$(wc -l < "$CARGO_LOG")" = 2
# Tampered derived tree / pin fails closed, prior sibling left absent.
make_checkout badtree
sed -i 's/^jj_patch_tree=.*/jj_patch_tree=0000000000000000000000000000000000000001/' "$work/badtree/slicevcs/scripts/bootstrap.sh"
reject "$work/badtree/slicevcs/scripts/bootstrap.sh"
test ! -e "$work/badtree/jj"
make_checkout badpin
sed -i 's/^jj_pin=.*/jj_pin=0000000000000000000000000000000000000001/' "$work/badpin/slicevcs/scripts/bootstrap.sh"
reject "$work/badpin/slicevcs/scripts/bootstrap.sh"
test ! -e "$work/badpin/jj"
test "$(wc -l < "$CARGO_LOG")" = 2
echo BOOTSTRAP_OFFLINE_PASS
