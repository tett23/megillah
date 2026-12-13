#!/usr/bin/env sh
set -eu

root=$(CDPATH='' cd -- "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

sh "$root/scripts/ci/test-fuzz-local.sh"

check() {
  name=$1 expected=$2
  shift 2
  actual=$("$@") || {
    printf 'FAIL %s: command exited unsuccessfully\n' "$name" >&2
    exit 1
  }
  if [ "$actual" != "$expected" ]; then
    printf 'FAIL %s: expected %s, got %s\n' "$name" "$expected" "$actual" >&2
    exit 1
  fi
  printf 'PASS %s\n' "$name"
}

cid() {
  ruby -ryaml -e '
    ci, budget = ARGV.map { |file| YAML.load_file(file) }
    [ci, budget].each do |workflow|
      events = workflow.fetch("on") { workflow.fetch(true) }
      abort "missing event" unless events.keys.sort == %w[pull_request push]
      abort "wrong branches" unless events.values.all? { |event| event.fetch("branches") == ["main"] }
    end
    ci_jobs = ci.fetch("jobs")
    abort "ADR checks are conditional" if ci_jobs.fetch("adr").key?("if")
    abort "build does not wait for ADR" unless ci_jobs.fetch("build").fetch("needs") == "adr"
    abort "build is unconditional" unless ci_jobs.fetch("build").fetch("if").include?("docs_only")
    budget_jobs = budget.fetch("jobs")
    abort "measurement is conditional" if budget_jobs.fetch("measure").key?("if")
    abort "measurement can write" unless budget.dig("permissions", "contents") == "read" &&
      budget.fetch("permissions").values.all? { |permission| permission == "read" } &&
      !budget_jobs.fetch("measure").key?("permissions")
    abort "report can run on a PR" unless budget_jobs.fetch("report").fetch("if").include?("github.event_name == '\''push'\''")
    puts "verified"
  ' "$root/.github/workflows/ci.yml" "$root/.github/workflows/budget.yml"
}

check 'ADR 0002 I1: both workflows run on main pushes and PRs' verified cid

git init -q "$tmp/repo"
cd "$tmp/repo"
git config user.name 'CI Test'
git config user.email 'ci-test@example.invalid'
mkdir -p src docs/research/fixtures
touch README.md README.ja.md docs/budgets.md docs/specifications.ja.md src/lib.rs docs/research/fixtures/book.md
git add .
git commit -qm initial
base=$(git rev-parse HEAD)

change() {
  printf 'change\n' >> "$1"
  git add "$1"
  git commit -qm change
  git rev-parse HEAD
}

docs_only() {
  bash "$root/scripts/ci/docs-only.sh" pull_request "$1" "$2"
}

check 'ADR 0002 I2: English README only' true docs_only "$base" "$(change README.md)"
check 'ADR 0002 I2: Japanese README only' true docs_only "$base" "$(change README.ja.md)"
docs_head=$(change docs/budgets.md)
check 'ADR 0002 I2: budget document only' true docs_only "$base" "$docs_head"
check "ADR 0002 I2: Japanese specification only" true docs_only "$docs_head" "$(change docs/specifications.ja.md)"
mixed_head=$(change src/lib.rs)
check 'ADR 0002 I2: mixed Rust and documentation changes' false docs_only "$base" "$mixed_head"
check 'ADR 0002 I2: Markdown fixture under docs' false docs_only "$mixed_head" "$(change docs/research/fixtures/book.md)"
git mv src/lib.rs docs/research/example.md
git commit -qm rename
check 'ADR 0002 I2: source rename into docs' false docs_only "$(git rev-parse HEAD^)" "$(git rev-parse HEAD)"
check 'ADR 0002 I2: unknown base' false docs_only 0000000000000000000000000000000000000000 "$docs_head"
check 'ADR 0002 I2: empty diff' false docs_only "$base" "$base"
check 'ADR 0002 I2: main push uses before and after' true env GITHUB_REF=refs/heads/main \
  bash "$root/scripts/ci/docs-only.sh" push "$base" "$docs_head"

mkdir -p "$tmp/bin" "$tmp/api"
cat > "$tmp/bin/curl" <<'EOF'
#!/bin/sh
for arg; do url=$arg; done
case $url in
  *'/actions/runs?'*) cat "$FIXTURES/runs.json" ;;
  *'/attempts/'*'/jobs?per_page=100')
    run=$(printf '%s' "$url" | cut -d / -f 9)
    attempt=$(printf '%s' "$url" | cut -d / -f 11)
    cat "$FIXTURES/$run-$attempt.json"
    ;;
  *) exit 22 ;;
esac
EOF
chmod +x "$tmp/bin/curl"
export PATH="$tmp/bin:$PATH" FIXTURES="$tmp/api"
unset MEGILLAH_CI_DURATION_FILE

measure() {
  sh "$root/scripts/ci/measure-pr-ci.sh"
}

cat > "$FIXTURES/runs.json" <<'EOF'
{
  "workflow_runs": [
    {"id": 9, "run_attempt": 1, "path": ".github/workflows/budget.yml"},
    {"id": 3, "run_attempt": 1, "path": ".github/workflows/ci.yml"},
    {"id": 2, "run_attempt": 2, "path": ".github/workflows/ci.yml"},
    {"id": 1, "run_attempt": 1, "path": ".github/workflows/ci.yml"}
  ]
}
EOF

jobs() {
  cat <<EOF
{"jobs":[
  {"name":"adr","conclusion":"success","started_at":"2026-12-13T00:00:00Z","completed_at":"2026-12-13T00:00:10Z"},
  {"name":"build","conclusion":"$1","started_at":"2026-12-13T01:00:00Z","completed_at":"$2"}
]}
EOF
}
jobs success '2026-12-13T01:04:49Z' > "$FIXTURES/1-1.json"
jobs success '2026-12-13T01:04:51Z' | jq '.jobs |= map(select(.name == "build"))' > "$FIXTURES/2-2.json"
jobs success '2026-12-13T01:06:00Z' > "$FIXTURES/2-1.json"
jobs skipped '2026-12-13T01:00:00Z' > "$FIXTURES/3-1.json"
check 'ADR 0002 I3: median excludes queue time and docs-only runs' 300 measure
printf '%s\n' '{"workflow_runs":[{"id":2,"run_attempt":2,"path":".github/workflows/ci.yml"}]}' > "$FIXTURES/runs.json"
check 'ADR 0002 I3: budget exceeded by one second' 301 measure
printf '%s\n' '{"workflow_runs":[]}' > "$FIXTURES/runs.json"
status=0
measure > "$tmp/empty" || status=$?
check 'ADR 0002 I3: empty history status' 3 printf '%s' "$status"
check 'ADR 0002 I3: empty history has no number' '' cat "$tmp/empty"
printf '%s\n' '{"unexpected":"missing runs"}' > "$FIXTURES/runs.json"
status=0
measure > "$tmp/malformed" 2>/dev/null || status=$?
check 'ADR 0002 I3: malformed API response fails' 1 printf '%s' "$status"
