# Shared setup and observation helpers for tests/contract_*.sh. Source it.
# Needs BIN and WORKROOT. Output is public: synthetic data only.
: "${BIN:?}" "${WORKROOT:?}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
# Operation records hold a user and a host name. Keep the real ones out.
export JJ_OP_USERNAME=user JJ_OP_HOSTNAME=host JJ_EDITOR=true
mkdir -p "$WORKROOT/config" "$WORKROOT/logs"
WORKROOT=$(realpath "$WORKROOT")
# No user settings: the results must not depend on them.
export XDG_CONFIG_HOME="$WORKROOT/config"
unset JJ_CONFIG
contract_name=${0##*/contract_}
contract_name=${contract_name%.sh}

# observe LABEL COMMAND...: run the command and print its output and exit code.
# It never stops the script. The output and code stay in observed_out/observed_rc.
# A program (not a shell function) is stopped after 60 s, with exit 124.
# Output is indented, so that it cannot look like a RESULT or pass line.
observe() {
    local label=$1
    shift
    if [[ $(type -t "$1") == file ]]; then set -- timeout -k 5 60 "$@"; fi
    observed_rc=0
    observed_out=$("$@" 2>&1 < /dev/null) || observed_rc=$?
    printf -- '--- %s\n' "$label"
    [[ -z "$observed_out" ]] ||
        printf '%s\n' "${observed_out//"$WORKROOT"/[work]}" | sed 's/^/  /'
    printf '  [exit %s]\n' "$observed_rc"
}

# result KEY VALUE: one saved line. Values must be the same in every run:
# short words and exit codes, no IDs, times or paths.
result() { printf 'RESULT %s %s %s\n' "$contract_name" "$1" "$2"; }

finish() { printf 'CONTRACT_PASS %s\n' "$1"; }

# run KEY COMMAND...: observe the command and save its exit code.
run() {
    local key=$1
    shift
    observe "$key" "$@"
    result "${key}_exit" "$observed_rc"
}

# message_result KEY: a short word for the message of the last observed command.
message_result() {
    local word=other
    if [[ $observed_rc == 0 ]]; then word=ok; fi
    case "$observed_out" in
        *'unresolved root: projection supports resolved trees only'*) word=unresolved_root ;;
        *'was performed in workspace'*) word=other_workspace ;;
        *'Concurrent working copy operation'*) word=concurrent_operation ;;
        *'pending overlay'*) word=pending_overlay ;;
        *'sibling of the working copy'*) word=sibling_operation ;;
        *'working copy is stale'*) word=stale ;;
        *'not reachable from this repository'*) word=not_reachable ;;
        *'Stale publication operation'*) word=stale_operation ;;
        *'Stale publication bookmark head'*) word=stale_head ;;
        *'would need a rewrite'*) word=needs_rewrite ;;
        *'multiple or missing operation heads'*) word=multiple_heads ;;
        *conflict*) word=mentions_conflict ;;
    esac
    result "$1" "$word"
}

# content_result KEY COMMAND...: save the exit code, and the output if it is
# one of the known one-word file contents.
content_result() {
    local key=$1 word=none
    shift
    observe "$key" "$@"
    if [[ $observed_rc == 0 ]]; then
        case "$observed_out" in
            base | left | right | resolved | staged | a | b | c | d) word=$observed_out ;;
            *) word=other ;;
        esac
    fi
    result "${key}_exit" "$observed_rc"
    result "${key}_content" "$word"
}

current_operation() { "$BIN" op log --ignore-working-copy --no-graph -n1 -T id; }

# conflict_result KEY REVSET: whether that commit holds a conflict.
conflict_result() {
    local word=other
    observe "$1" "$BIN" log --ignore-working-copy -r "$2" --no-graph -T 'if(conflict, "conflict", "clean")'
    case "$observed_out" in
        conflict | clean) word=$observed_out ;;
    esac
    result "$1" "$word"
}

# files_of REVSET: the files of that commit, sorted, with commas.
files_of() {
    local list
    list=$("$BIN" file list --ignore-working-copy -r "$1" | LC_ALL=C sort | paste -sd, -) || return
    printf '%s\n' "${list:-none}"
}
files_result() {
    observe "$1" files_of "$2"
    if [[ $observed_rc == 0 ]]; then result "$1" "$observed_out"; else result "$1" error; fi
}

# json_field NAME[.NAME]: a field of the JSON in the last observed command.
json_field() {
    python3 -I -c '
import json, sys
value = json.loads(sys.argv[1])
for name in sys.argv[2].split("."):
    value = value.get(name) if isinstance(value, dict) else None
print("null" if value is None else value)
' "$observed_out" "$1" 2>/dev/null || echo not_json
}

# For scripts that assert. They print no RESULT lines. A wrong result is counted,
# so that one run shows all of them. End such a script with finish_checked NAME.
check_failures=0
wrong() {
    printf 'FINDING %s\n' "$*"
    check_failures=$((check_failures + 1))
}
finish_checked() {
    if [[ $check_failures != 0 ]]; then
        printf 'FAILED %s: %s findings\n' "$1" "$check_failures"
        exit 1
    fi
    finish "$1"
}

# state_of PATH...: type, mode, link target and hash of each entry. The folders
# "store" and "index" are left out: both only grow, and a refused command can
# leave an unused object there.
state_of() {
    local path
    for path in "$@"; do
        printf 'PATH %s\n' "${path#"$WORKROOT"/}"
        if [[ -d $path ]]; then
            (cd "$path" &&
                find . \( -path ./store -o -path ./index \) -prune -o -printf '%y %m %p %l\n' | LC_ALL=C sort &&
                find . \( -path ./store -o -path ./index \) -prune -o -type f -print0 |
                LC_ALL=C sort -z | xargs -0 -r sha256sum)
        elif [[ -f $path ]]; then
            sha256sum < "$path"
        else
            echo absent
        fi
    done
}

# refused LABEL TEXT COMMAND...: the command must fail with TEXT, and the state
# of each path in the array "watched" must stay equal.
watched=()
refused() {
    local label=$1 text=$2
    shift 2
    state_of "${watched[@]}" > "$WORKROOT/state.before"
    observe "$label" "$@"
    state_of "${watched[@]}" > "$WORKROOT/state.after"
    if [[ $observed_rc == 0 || $observed_rc == 124 || $observed_out != *"$text"* ]]; then
        wrong "$label: expected a refusal with: $text"
    fi
    if ! cmp -s "$WORKROOT/state.before" "$WORKROOT/state.after"; then
        wrong "$label: a refused command changed the state"
        diff "$WORKROOT/state.before" "$WORKROOT/state.after" | sed 's/^/  /' || true
    fi
}
# accepted LABEL COMMAND...: the command must succeed.
accepted() {
    observe "$@"
    if [[ $observed_rc != 0 ]]; then wrong "$1: the command failed"; fi
}
# equal LABEL ACTUAL EXPECTED
equal() {
    if [[ $2 != "$3" ]]; then wrong "$1: expected $3, got $2"; fi
}
# field_is LABEL NAME EXPECTED: a JSON field of the last observed command.
field_is() { equal "$1 $2" "$(json_field "$2")" "$3"; }
