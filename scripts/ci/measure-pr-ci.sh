#!/usr/bin/env sh
# Print the median of the latest 20 eligible runs. Exit 3 when none exist.
set -eu

if [ -n "${MEGILLAH_CI_DURATION_FILE:-}" ]; then
  # The budget workflow collects the timing once before calling budget-check.
  exec cat "$MEGILLAH_CI_DURATION_FILE"
fi

api=https://api.github.com/repos/tett23/megillah/actions/runs
times=$(mktemp)
trap 'rm -f "$times"' EXIT

get() {
  curl --fail --silent --show-error --location --max-time 20 --retry 2 \
    -H 'Accept: application/vnd.github+json' "$1"
}

duration() {
  jq -r '
    def job($name):
      [.jobs[] | select(.name == $name)] |
      if length == 1 then .[0] else error("expected one job named " + $name) end;
    def seconds:
      if .conclusion != "success" then error("expected a successful job: " + .name)
      else (.completed_at | fromdateiso8601) - (.started_at | fromdateiso8601)
      end |
      if . < 0 then error("negative job duration") else . end;
    job("adr") as $adr | job("build") as $build |
    if $build.conclusion == "skipped" then empty
    else ($adr | seconds) + ($build | seconds)
    end'
}

run_jobs() {
  run_id=$1
  attempt=$2
  selected='[]'
  while [ "$attempt" -gt 0 ]; do
    jobs=$(get "$api/$run_id/attempts/$attempt/jobs?per_page=100") || return 1
    selected=$(printf '%s\n' "$jobs" | jq -c --argjson selected "$selected" '
      if (.jobs | type) != "array" then error("expected jobs array") else .jobs end |
      [.[] | select(.name == "adr" or .name == "build") |
        . as $job | select(all($selected[]; .name != $job.name))] |
      $selected + .') || return 1
    if [ "$(printf '%s\n' "$selected" | jq 'length')" -ge 2 ]; then
      break
    fi
    # GitHub can rerun just a subset of failed jobs.
    attempt=$((attempt - 1))
  done
  printf '{"jobs":%s}\n' "$selected"
}

count=0
page=1
while [ "$count" -lt 20 ]; do
  response=$(get "$api?event=pull_request&status=success&per_page=100&page=$page") || exit 1
  page_size=$(printf '%s\n' "$response" | jq -r '
    if (.workflow_runs | type) == "array" then .workflow_runs | length
    else error("expected workflow_runs array") end') || exit 1
  runs=$(printf '%s\n' "$response" | jq -r '
    def positive_integer: type == "number" and . > 0 and (floor == .);
    .workflow_runs[] |
    select(.path == ".github/workflows/ci.yml") |
    if (.id | positive_integer) and (.run_attempt | positive_integer)
    then "\(.id)/\(.run_attempt)" else error("invalid workflow run ID or attempt") end') || exit 1

  for run in $runs; do
    jobs=$(run_jobs "${run%/*}" "${run#*/}") || exit 1
    seconds=$(printf '%s\n' "$jobs" | duration) || exit 1
    [ -n "$seconds" ] || continue
    printf '%s\n' "$seconds" >> "$times"
    count=$((count + 1))
    [ "$count" -lt 20 ] || break
  done
  [ "$page_size" -ge 100 ] || break
  page=$((page + 1))
done

if [ "$count" -eq 0 ]; then
  printf 'CI duration is unmeasured (no eligible PR runs).\n' >&2
  exit 3
fi

jq -s '
  sort | (length / 2 | floor) as $middle |
  if length % 2 == 1 then .[$middle] else (.[$middle - 1] + .[$middle]) / 2 end
' "$times"
