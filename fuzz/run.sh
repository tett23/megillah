#!/bin/sh
set -eu

usage() {
    printf 'Usage: sh fuzz/run.sh <open_epub|render_epub_chapter> [-runs=COUNT]\n' >&2
    exit 2
}

[ "$#" -ge 1 ] && [ "$#" -le 2 ] || usage
target=$1
case "$target" in
    open_epub|render_epub_chapter) ;;
    *) usage ;;
esac
shift
if [ "$#" -eq 1 ]; then
    case "$1" in -runs=*) runs=${1#-runs=} ;; *) usage ;; esac
    case "$runs" in ''|0*|*[!0-9]*) usage ;; esac
fi

cd "$(dirname "$0")/.."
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

mkdir "$run_dir/corpus" "$run_dir/artifacts"
cp fuzz/seeds/"$target"/* "$run_dir/corpus/"
printf 'target=%s seed=%s toolchain=%s\n' "$target" "$seed" "$toolchain"
rustc "+$toolchain" --version
cargo "+$toolchain" fuzz --version

status=0
cargo "+$toolchain" fuzz run -a -s address "$target" "$run_dir/corpus" -- \
    -max_len=65536 -max_total_time=600 -timeout=5 -rss_limit_mb=2048 -print_final_stats=1 \
    "-seed=$seed" "-artifact_prefix=$run_dir/artifacts/" "$@" >"$log" 2>&1 || status=$?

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
    if [ "${GITHUB_ACTIONS:-false}" != true ]; then
        keep_run=true
        printf 'Local failure log: %s\n' "$log"
    fi
fi
exit "$status"
