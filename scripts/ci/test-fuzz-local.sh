#!/bin/sh
set -eu

root=$(CDPATH='' cd -- "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/bin"
export MEGILLAH_TEST_CALLS="$tmp/calls" MEGILLAH_TEST_TOOLCHAIN="$(cat "$root/fuzz/nightly.txt")"
export PATH="$tmp/bin:$PATH"

cat > "$tmp/bin/rustc" <<'MOCK'
#!/bin/sh
set -eu
[ "$#" -eq 2 ] && [ "$1" = "+$MEGILLAH_TEST_TOOLCHAIN" ] && [ "$2" = --version ]
printf 'rustc fixture\n'
MOCK
cat > "$tmp/bin/cargo" <<'MOCK'
#!/bin/sh
set -eu
[ "$1" = "+$MEGILLAH_TEST_TOOLCHAIN" ] && [ "$2" = fuzz ]
if [ "$3" = --version ]; then
    printf '%s\n' "${MEGILLAH_TEST_CARGO_VERSION:-cargo-fuzz 0.13.2}"
    exit
fi
[ "$3" = run ] && [ "$4" = -a ] && [ "$5" = -s ] && [ "$6" = address ]
target=$7 corpus=$8
cmp "fuzz/seeds/$target/"* "$corpus/"*
shift 8
max_time= runs= seed= artifacts=
for option do
    case "$option" in
        -max_total_time=*) max_time=${option#*=} ;;
        -runs=*) runs=${option#*=} ;;
        -seed=*) seed=${option#*=} ;;
        -artifact_prefix=*) artifacts=${option#*=} ;;
    esac
done
printf '%s %s %s %s\n' "$target" "$max_time" "${runs:--}" "$seed" >> "$MEGILLAH_TEST_CALLS"
printf 'stat::number_of_executed_units: 14\n' >&2
if [ "${MEGILLAH_TEST_FAIL_TARGET:-}" = "$target" ]; then
    printf 'ERROR: libFuzzer: timeout\nprivate input data\n' >&2
    printf 'fixture' > "$artifacts/timeout-input"
    exit 9
fi
MOCK
chmod +x "$tmp/bin/rustc" "$tmp/bin/cargo"

status=0
run_local() {
    status=0
    : > "$MEGILLAH_TEST_CALLS"
    run_tmp=$(mktemp -d "$tmp/runs.XXXXXX")
    TMPDIR="$run_tmp" GITHUB_ACTIONS=true sh "$root/fuzz/local.sh" "$@" \
        > "$tmp/out" 2> "$tmp/err" || status=$?
}

check() {
    name=$1
    shift
    if (set -e; "$@"); then
        printf 'PASS %s\n' "$name"
    else
        printf 'FAIL %s\n' "$name" >&2
        cat "$tmp/out" "$tmp/err" >&2
        exit 1
    fi
}

target_and_bounds() {
    run_local
    [ "$status" -eq 0 ] || return 1
    expected=$(printf 'open_epub 30 -\nrender_epub_chapter 30 -')
    [ "$(cut -d ' ' -f 1-3 "$MEGILLAH_TEST_CALLS")" = "$expected" ] || return 1
    awk 'NF != 4 || $4 !~ /^[1-9][0-9]*$/ { exit 1 }' "$MEGILLAH_TEST_CALLS" || return 1
    [ "$(grep -c '^rustc fixture$' "$tmp/out")" -eq 2 ] || return 1
    [ "$(grep -c '^cargo-fuzz 0.13.2$' "$tmp/out")" -eq 2 ] || return 1

    run_local open_epub --seconds 600 --seed 42
    [ "$status" -eq 0 ] || return 1
    [ "$(cat "$MEGILLAH_TEST_CALLS")" = "open_epub 600 - 42" ] || return 1

    run_local render_epub_chapter --runs 1 --seed 42
    [ "$status" -eq 0 ] || return 1
    [ "$(cat "$MEGILLAH_TEST_CALLS")" = "render_epub_chapter 600 1 42" ]
}

exit_status_matches() {
    for invalid in 0 601 9999999999999999999999999; do
        run_local --seconds "$invalid"
        [ "$status" -eq 2 ] && [ ! -s "$MEGILLAH_TEST_CALLS" ] || return 1
    done
    for invalid in 0 2147483648; do
        run_local --runs "$invalid"
        [ "$status" -eq 2 ] && [ ! -s "$MEGILLAH_TEST_CALLS" ] || return 1
    done
    for invalid in 0 4294967296; do
        run_local --seed "$invalid"
        [ "$status" -eq 2 ] && [ ! -s "$MEGILLAH_TEST_CALLS" ] || return 1
    done
    run_local --seconds 30 --runs 1
    [ "$status" -eq 2 ] && [ ! -s "$MEGILLAH_TEST_CALLS" ] || return 1
    run_local --help
    [ "$status" -eq 0 ] && [ ! -s "$MEGILLAH_TEST_CALLS" ] || return 1
    grep -Fxq 'Usage: sh fuzz/local.sh [all|open_epub|render_epub_chapter] [OPTIONS]' "$tmp/out" || return 1

    export MEGILLAH_TEST_FAIL_TARGET=open_epub
    run_local all --runs 1000 --seed 42
    unset MEGILLAH_TEST_FAIL_TARGET
    [ "$status" -eq 1 ] || return 1
    expected=$(printf 'open_epub 600 1000 42\nrender_epub_chapter 600 1000 42')
    [ "$(cat "$MEGILLAH_TEST_CALLS")" = "$expected" ] || return 1
    grep -q '^result=failed runs=14 reason=timeout status=9$' "$tmp/out" || return 1
    grep -q '^result=passed runs=14$' "$tmp/out"
}

private_failure_data_is_kept() {
    export MEGILLAH_TEST_FAIL_TARGET=open_epub
    run_local all --runs 1000 --seed 42
    unset MEGILLAH_TEST_FAIL_TARGET
    set -- "$run_tmp/"*
    [ -d "$1" ] || return 1
    [ "$#" -eq 1 ] || return 1
    log=$1/fuzz.log
    grep -Fxq "Local failure log: $log" "$tmp/out" || return 1
    grep -Fxq 'private input data' "$log" || return 1
    grep -Fxq 'fixture' "$1/artifacts/timeout-input" || return 1
    [ ! -s "$tmp/err" ] && ! grep -q 'private input data' "$tmp/out" || return 1
    rm -rf "$1"

    export MEGILLAH_TEST_CARGO_VERSION='cargo-fuzz 0.0.0'
    run_local open_epub
    unset MEGILLAH_TEST_CARGO_VERSION
    [ "$status" -eq 1 ] && [ ! -s "$MEGILLAH_TEST_CALLS" ] || return 1
    set -- "$run_tmp/"*
    [ "$#" -eq 1 ] && grep -q 'expected cargo-fuzz 0.13.2' "$1/fuzz.log"
}

check 'ADR 0008 I1: 対象と探索条件が一致する' target_and_bounds
check 'ADR 0008 I2: 終了コードが結果に一致する' exit_status_matches
check 'ADR 0008 I3: 一時ファイルが規則どおり残る' private_failure_data_is_kept
