#!/bin/sh
set -eu

usage() {
    printf 'Usage: sh fuzz/run.sh <open_epub|render_epub_chapter> [-runs=COUNT|-max_total_time=SECONDS]\n' >&2
    exit 2
}

keep_failure_log=false
if [ "${1-}" = --local ]; then
    keep_failure_log=true
    shift
elif [ "${GITHUB_ACTIONS:-false}" != true ]; then
    keep_failure_log=true
fi

[ "$#" -ge 1 ] && [ "$#" -le 2 ] || usage
target=$1
case "$target" in
    open_epub|render_epub_chapter) ;;
    *) usage ;;
esac
shift
search=-max_total_time=600
if [ "$#" -eq 1 ]; then
    value=${1#*=}
    case "$value" in ''|*[!0-9]*) usage ;; esac
    [ "$value" -gt 0 ] 2>/dev/null || usage
    case "$1" in
        -runs=*) [ "$value" -le 2147483647 ] 2>/dev/null || usage ;;
        -max_total_time=*)
            [ "$value" -le 600 ] 2>/dev/null || usage
            search=$1
            shift
            ;;
        *) usage ;;
    esac
fi

CDPATH='' cd "$(dirname "$0")/.."
toolchain=$(cat fuzz/nightly.txt)
seed=${MEGILLAH_FUZZ_SEED:-$(date +%s)}
case "$seed" in ''|*[!0-9]*) usage ;; esac

run_dir=$(mktemp -d "${TMPDIR:-/tmp}/megillah-fuzz.XXXXXX")
log="$run_dir/fuzz.log"
keep_run=false
cleanup() {
    if [ "$keep_run" = false ]; then
        rm -rf "$run_dir"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

check_cargo_fuzz() {
    version=$(cargo "+$toolchain" fuzz --version) || return "$?"
    if [ "$version" != 'cargo-fuzz 0.13.2' ]; then
        printf 'expected cargo-fuzz 0.13.2, got %s\n' "$version" >&2
        return 1
    fi
    printf '%s\n' "$version"
}

run() {
    mkdir "$run_dir/corpus" "$run_dir/artifacts" &&
    cp fuzz/seeds/"$target"/* "$run_dir/corpus/" &&
    rustc "+$toolchain" --version &&
    check_cargo_fuzz &&
    cargo "+$toolchain" fuzz run -a -s address "$target" "$run_dir/corpus" -- \
        -max_len=65536 "$search" -timeout=5 -rss_limit_mb=2048 -print_final_stats=1 \
        "-seed=$seed" "-artifact_prefix=$run_dir/artifacts/" "$@" >>"$log" 2>&1
}

printf 'target=%s seed=%s toolchain=%s\n' "$target" "$seed" "$toolchain"
status=0
run "$@" 2>"$log" || status=$?

runs=$(awk '/^stat::number_of_executed_units:[[:space:]]+[0-9]+$/ { count = $2 }
           /^Done [0-9]+ runs/ { count = $2 }
           END { print (count == "" ? "unknown" : count) }' "$log")
if [ "$status" -eq 0 ]; then
    printf 'result=passed runs=%s\n' "$runs"
else
    if grep -Eq 'AddressSanitizer|LeakSanitizer' "$log"; then
        reason=sanitizer
    elif grep -Eq 'panicked at' "$log"; then
        reason=panic
    elif grep -Eq 'ERROR: libFuzzer: timeout' "$log"; then
        reason=timeout
    elif grep -Eq 'ERROR: libFuzzer: out-of-memory' "$log"; then
        reason=memory-limit
    else
        reason=other
    fi
    printf 'result=failed runs=%s reason=%s status=%s\n' "$runs" "$reason" "$status"
    if [ "$keep_failure_log" = true ]; then
        keep_run=true
        printf 'Local failure log: %s\n' "$log"
    fi
fi
exit "$status"
