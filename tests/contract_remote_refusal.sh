#!/usr/bin/env bash
# The remote mirror worker when the outcome of a send is not known, when the
# receiver changes, and when its saved state is wrong. It never rewrites a
# reference of the receiver, and it never sends again what has arrived.
# The receiver is a local bare repository. No network is used.
# This script asserts: it prints no RESULT lines.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME='Original Author' GIT_AUTHOR_EMAIL=original@example.invalid
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"

# A program "git" in front of the real one. It gives the fault in the file
# "mode", and it counts the probes and sends of one worker run.
REAL_GIT=$(command -v git)
export FAULTS="$WORKROOT/faults" RECEIVER="$WORKROOT/receiver.git" REAL_GIT BIN
mkdir -p "$FAULTS/bin"
cat > "$FAULTS/bin/git" <<'SHIM'
#!/usr/bin/env bash
mode=$(cat "$FAULTS/mode")
case " $* " in
    *' ls-remote '*)
        printf 'probe\n' >> "$FAULTS/calls"
        case "$mode:$(grep -c '^probe$' "$FAULTS/calls")" in
            probe_down:1 | verify_down:2) echo 'connection reset' >&2; exit 1 ;;
            probe_auth:1 | verify_auth:2) echo 'Authentication failed' >&2; exit 1 ;;
            disable:1) "$BIN" mirror remote disable > /dev/null; sleep 30; exit 1 ;;
            receiver_changed:1)
                "$REAL_GIT" "$@" || exit
                mkdir -p "$RECEIVER/hooks"
                printf '#!/bin/sh\nexit 0\n' > "$RECEIVER/hooks/update"
                exit 0
                ;;
        esac
        ;;
    *' push '*)
        printf 'push\n' >> "$FAULTS/calls"
        if [[ $mode == lost ]]; then
            # The connection ends after the check of this side.
            for argument in "$@"; do
                case $argument in core.hooksPath=*) hooks=${argument#*=} ;; esac
            done
            old=$("$REAL_GIT" --git-dir="$RECEIVER" rev-parse --verify "${argument#*:}")
            printf 'x %s %s %s\n' "${argument%%:*}" "${argument#*:}" "$old" | "$hooks/pre-push" || exit
            exit 1
        fi
        ;;
esac
exec "$REAL_GIT" "$@"
SHIM
chmod 700 "$FAULTS/bin/git"
echo normal > "$FAULTS/mode"
: > "$FAULTS/calls"
export PATH="$FAULTS/bin:$PATH"

reference=refs/heads/mirrored
mirror="$WORKROOT/mirror.git"
received() { "$REAL_GIT" --git-dir="$RECEIVER" rev-parse --verify --quiet "$reference" || echo absent; }
move_receiver() { "$REAL_GIT" --git-dir="$RECEIVER" update-ref "$reference" "$1"; }
# edit_json FILE STATEMENT: run a Python statement on the JSON value "m".
edit_json() {
    python3 -I -c '
import json, sys
path = sys.argv[1]
m = json.load(open(path))
exec(sys.argv[2])
with open(path, "w") as file:
    json.dump(m, file)
' "$1" "$2"
}
# publish TEXT: a new native commit, and the local mirror on it. Sets oid.
publish() {
    printf '%s\n' "$1" > f.txt
    "$BIN" commit -m "$1"
    "$BIN" bookmark set main -r '@-'
    "$BIN" mirror sync
    oid=$("$REAL_GIT" --git-dir="$mirror" rev-parse main)
}
# sends LABEL MODE STATE REASON RECEIVED PUSHES [OPTION...]: one worker run with
# this fault. Checks the outcome, the reference in the receiver, and how often
# the worker sent.
sends() {
    local label=$1 mode=$2 state=$3 reason=$4 after=$5 pushes=$6
    shift 6
    echo "$mode" > "$FAULTS/mode"
    : > "$FAULTS/calls"
    accepted "$label" "$BIN" mirror remote worker --once "$@"
    echo normal > "$FAULTS/mode"
    field_is "$label" state "$state"
    field_is "$label" reason "$reason"
    equal "$label: the receiver" "$(received)" "$after"
    equal "$label: the number of sends" "$(grep -c '^push$' "$FAULTS/calls" || true)" "$pushes"
}

mkdir "$WORKROOT/native"
cd "$WORKROOT/native"
"$BIN" init-slice
"$BIN" bookmark create main -r @
"$BIN" mirror configure "$mirror" --bookmark main --mode full
publish a
GIT_A=$oid
git init -q --bare --object-format=sha1 --template= "$RECEIVER"
policy="$PWD/.jj/repo/git-mirror-remote-policy-v1.json"
journal="$PWD/.jj/repo/git-mirror-remote-journal-v1.json"
scratch="$PWD/.jj/repo/git-mirror-remote-worker-v1"

echo '=== configuration'
watched=("$PWD/.jj/repo" "$RECEIVER")
configure=("$BIN" mirror remote configure --ref "$reference")
refused 'no endpoint' 'configure requires exactly one HTTPS/SSH URL or explicit local bare receiver' "${configure[@]}"
refused 'two endpoints' 'configure requires exactly one HTTPS/SSH URL or explicit local bare receiver' \
    "${configure[@]}" --url https://example.invalid/r.git --local-path "$RECEIVER"
refused 'a reserved branch name' 'invalid remote branch ref' \
    "$BIN" mirror remote configure --ref refs/heads/x.lock --url https://example.invalid/r.git
printf '#!/bin/sh\nexit 0\n' > "$WORKROOT/helper with arguments"
printf '#!/bin/sh\nexit 0\n' > "$WORKROOT/helper"
chmod 700 "$WORKROOT/helper with arguments" "$WORKROOT/helper"
refused 'a helper path with a space' 'credential helper must be a canonical safe executable pathname' \
    "${configure[@]}" --url https://example.invalid/r.git --credential-helper "$WORKROOT/helper with arguments"
git init -q --bare --object-format=sha1 --template= "$WORKROOT/a receiver.git"
refused 'a receiver path with a space' 'local receiver path must be canonical and unambiguous' \
    "${configure[@]}" --local-path "$WORKROOT/a receiver.git"
printf 'x' > "$RECEIVER/hooks"
refused 'a file as the hooks folder' 'invalid local receiver hooks path' "${configure[@]}" --local-path "$RECEIVER"
rm "$RECEIVER/hooks"
mkdir "$RECEIVER/hooks"
printf '#!/bin/sh\nexit 0\n' > "$RECEIVER/hooks/update"
refused 'a receiver with a hook' 'custom local receiver hooks are not supported' "${configure[@]}" --local-path "$RECEIVER"
mv "$RECEIVER/hooks/update" "$RECEIVER/hooks/update.sample"
refused 'a short worker interval' 'Remote worker interval 100..60000 ms' "$BIN" mirror remote worker --interval-ms 1
refused 'retry without once' '--retry requires --once' "$BIN" mirror remote worker --retry

# A saved policy with a wrong endpoint is refused. Nothing connects to this URL.
accepted 'a helper' "${configure[@]}" --url https://example.invalid/r.git --credential-helper "$WORKROOT/helper"
cp "$policy" "$WORKROOT/policy"
edit_json "$policy" "m['config']['endpoint']['helper']['path'] = '/bin/helper with arguments'"
refused 'a changed helper in the policy' 'invalid recorded credential helper' "$BIN" mirror remote status
cp "$WORKROOT/policy" "$policy"
accepted 'the receiver' "${configure[@]}" --local-path "$RECEIVER"
generation=$(json_field generation)
accepted 'the receiver again' "${configure[@]}" --local-path "$RECEIVER"
field_is 'the receiver again' generation "$generation"
cp "$policy" "$WORKROOT/policy"
edit_json "$policy" "m['config']['endpoint']['binding']['inode'] = None"
refused 'a receiver without an identity in the policy' 'invalid recorded local receiver' "$BIN" mirror remote status
cp "$WORKROOT/policy" "$policy"

echo '=== refusals of the receiver'
# The receiver rejects the update, so its reference does not exist.
: > "$RECEIVER/$reference.lock"
sends 'a rejected update' normal permanent remote_ref_or_server_policy absent 1
field_is 'a rejected update' hook_verified True
sends 'a rejected update, again' normal permanent remote_ref_or_server_policy absent 0
rm "$RECEIVER/$reference.lock"
sends 'after the rejection' normal delivered null "$GIT_A" 1 --retry
# Without the journal the worker sees that the commit is there.
rm "$journal"
sends 'a lost journal' normal delivered null "$GIT_A" 0
field_is 'a lost journal' hook_verified False
# A commit that is not an ancestor is never replaced.
tree=$("$REAL_GIT" --git-dir="$RECEIVER" rev-parse "$reference^{tree}")
other=$(echo other | "$REAL_GIT" --git-dir="$RECEIVER" commit-tree "$tree")
move_receiver "$other"
rm "$journal"
sends 'another history' normal permanent remote_not_ancestor_of_local_target "$other" 0
move_receiver "$GIT_A"
sends 'the history is back' normal delivered null "$GIT_A" 0 --retry
mv "$RECEIVER/hooks/update.sample" "$RECEIVER/hooks/update"
rm "$journal"
sends 'a hook in the receiver' normal permanent remote_configuration_unavailable "$GIT_A" 0
mv "$RECEIVER/hooks/update" "$RECEIVER/hooks/update.sample"

echo '=== an unknown outcome'
publish b
GIT_B=$oid
# The receiver gets a hook between the probe and the send.
sends 'the receiver changes before the send' receiver_changed uncertain remote_send_outcome_unknown "$GIT_A" 0
sends 'unknown, with the hook' normal uncertain remote_configuration_unavailable_pending_reconcile "$GIT_A" 0 --retry
sends 'unknown, no retry' normal uncertain remote_configuration_unavailable_pending_reconcile "$GIT_A" 0
rm "$RECEIVER/hooks/update"
sends 'unknown, no connection' probe_down uncertain remote_probe_unavailable "$GIT_A" 0 --retry
sends 'unknown, no access' probe_auth uncertain remote_reconcile_blocked "$GIT_A" 0 --retry
sends 'unknown, then sent' normal delivered null "$GIT_B" 1 --retry
# The send of b arrived, but its receipt was lost. Then c is published.
edit_json "$journal" "m['active']['state'] = 'uncertain'"
publish c
GIT_C=$oid
sends 'an old send had arrived' normal delivered null "$GIT_C" 1 --retry
# The send of c is not known, and another program moved the reference.
edit_json "$journal" "m['active']['state'] = 'uncertain'"
move_receiver "$GIT_A"
sends 'another program moved the reference' normal permanent remote_changed_during_uncertain_send "$GIT_A" 0 --retry
accepted 'the old receipt is kept' "$BIN" mirror remote outbox
equal 'the old receipt is kept' "$(python3 -I -c '
import json, sys
for r in json.loads(sys.argv[1])["journal"]["retired_uncertain"]: print(r["state"], r["target"])' "$observed_out")" \
    "superseded_uncertain $GIT_C"
sends 'after a review' normal delivered null "$GIT_C" 1 --retry

echo '=== the check after a send'
publish d
sends 'no access after the send' verify_auth uncertain remote_reconcile_blocked "$oid" 1
sends 'no access after the send, retry' normal delivered null "$oid" 0 --retry
publish e
sends 'no connection after the send' verify_down uncertain remote_probe_unavailable "$oid" 1
sends 'no connection after the send, retry' normal delivered null "$oid" 0 --retry
before=$oid
publish f
sends 'a lost connection' lost retry remote_update_not_observed "$before" 1
sends 'a lost connection, retry' normal delivered null "$oid" 1 --retry
before=$oid
publish g
sends 'disabled during the probe' disable superseded null "$before" 0
accepted 'enable' "$BIN" mirror remote enable
sends 'enabled again' normal delivered null "$oid" 1

echo '=== the local state'
before=$oid
publish h
echo normal > "$FAULTS/mode"
accepted 'another worker is active' flock "$scratch/lease" "$BIN" mirror remote worker --once
field_is 'another worker is active' state busy
equal 'another worker is active' "$(received)" "$before"
printf 'keep' > "$scratch/active"
unavailable=local_configuration_or_receipt_unavailable
sends 'a file as the scratch folder' normal remote_worker_error "$unavailable" "$before" 0
equal 'the unknown scratch file' "$(cat "$scratch/active")" keep
rm "$scratch/active"
cp "$journal" "$WORKROOT/journal"
edit_json "$journal" "m['active']['attempts'] = 0"
watched=("$PWD/.jj/repo" "$RECEIVER")
refused 'a wrong receipt' 'invalid remote receipt' "$BIN" mirror remote outbox
sends 'a wrong receipt' normal remote_worker_error "$unavailable" "$before" 0
cp "$WORKROOT/journal" "$journal"
# The local mirror is not on the commit of the last sync.
"$REAL_GIT" --git-dir="$mirror" update-ref refs/heads/main "$GIT_A"
sends 'the local mirror moved' normal local_pending null "$before" 0
"$REAL_GIT" --git-dir="$mirror" update-ref refs/heads/main "$oid"
sends 'the last commit' normal delivered null "$oid" 1

finish_checked remote_refusal
