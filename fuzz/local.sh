#!/bin/sh
set -eu

help() {
    cat <<'HELP'
Usage: sh fuzz/local.sh [all|open_epub|render_epub_chapter] [OPTIONS]

Options:
  --seconds <N>  Search time per target, 1–600 seconds [default: 30]
  --runs <N>     Limit executions per target instead of the default time
  --seed <N>     Use this libFuzzer seed
  -h, --help     Show this help
HELP
}

usage() {
    help >&2
    exit 2
}

positive_integer_at_most() {
    case "$1" in ''|*[!0-9]*) return 1 ;; esac
    [ "$1" -gt 0 ] 2>/dev/null && [ "$1" -le "$2" ] 2>/dev/null
}

target=all
case "${1-}" in
    all|open_epub|render_epub_chapter) target=$1; shift ;;
esac
search=
seed=
while [ "$#" -gt 0 ]; do
    case "$1" in
        -h|--help) help; exit 0 ;;
        --seconds)
            [ -z "$search" ] && positive_integer_at_most "${2-}" 600 || usage
            search=-max_total_time=$2
            ;;
        --runs)
            [ -z "$search" ] && positive_integer_at_most "${2-}" 2147483647 || usage
            search=-runs=$2
            ;;
        --seed)
            [ -z "$seed" ] && positive_integer_at_most "${2-}" 4294967295 || usage
            seed=$2
            ;;
        *) usage ;;
    esac
    shift 2
done

runner=$(dirname "$0")/run.sh
if [ "$target" = all ]; then
    set -- open_epub render_epub_chapter
else
    set -- "$target"
fi
status=0
for target do
    MEGILLAH_FUZZ_SEED=$seed sh "$runner" --local "$target" "${search:--max_total_time=30}" || status=1
done
exit "$status"
