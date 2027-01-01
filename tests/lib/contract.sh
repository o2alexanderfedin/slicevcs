# Shared setup and observation helpers for tests/contract_*.sh. Source it.
# Needs BIN and WORKROOT. Output is public: synthetic data only.
: "${BIN:?}" "${WORKROOT:?}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
mkdir -p "$WORKROOT/config" "$WORKROOT/logs"
WORKROOT=$(realpath "$WORKROOT")
export JJ_CONFIG_DIR="$WORKROOT/config"
contract_name=${0##*/contract_}
contract_name=${contract_name%.sh}

# observe LABEL COMMAND...: run the command and print its output and exit code.
# It never stops the script. The output and code stay in observed_out/observed_rc.
# Output is indented, so that it cannot look like a RESULT or pass line.
observe() {
    local label=$1
    shift
    observed_rc=0
    observed_out=$("$@" 2>&1) || observed_rc=$?
    printf -- '--- %s\n' "$label"
    [[ -z "$observed_out" ]] ||
        printf '%s\n' "${observed_out//"$WORKROOT"/[work]}" | sed 's/^/  /'
    printf '  [exit %s]\n' "$observed_rc"
}

# result KEY VALUE: one saved line. Values must be the same in every run:
# short words and exit codes, no IDs, times or paths.
result() { printf 'RESULT %s %s %s\n' "$contract_name" "$1" "$2"; }

finish() { printf 'CONTRACT_PASS %s\n' "$1"; }
