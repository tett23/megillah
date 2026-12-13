#!/usr/bin/env bash
# Print true only for a verified, nonempty documentation-only diff.
set -u

event=${1-}
base=${2-}
head=${3-}

build_required() {
  printf 'false\n'
  exit 0
}

[[ "$base" =~ ^[0-9a-f]{40}$ && "$head" =~ ^[0-9a-f]{40}$ ]] || build_required
case "$event" in
  pull_request)
    base=$(git merge-base "$base" "$head" 2>/dev/null) || build_required
    ;;
  push)
    [[ ${GITHUB_REF-} == refs/heads/* ]] || build_required
    ;;
  *) build_required ;;
esac

paths=$(mktemp) || build_required
trap 'rm -f "$paths"' EXIT
git diff --no-renames --name-only -z "$base" "$head" -- > "$paths" 2>/dev/null || build_required
[[ -s "$paths" ]] || build_required

while IFS= read -r -d '' path; do
  case "/$path/" in
    */fixtures/*|*/testdata/*) build_required ;;
  esac
  case "$path" in
    README|CONTRIBUTING) continue ;;
  esac
  if [[ "$path" =~ ^(README|CONTRIBUTING)(\.[a-zA-Z]{2,3}(-[a-zA-Z0-9]+)*)?\.(md|rst|adoc|txt)$ ||
        "$path" =~ ^docs/(adr|audit|audits|benchmark|benchmarks|research)/.*\.md$ ||
        "$path" =~ ^docs/(budgets|specifications|roadmap|glossary)(\.[a-zA-Z]{2,3}(-[a-zA-Z0-9]+)*)?\.md$ ]]; then
    continue
  fi
  build_required
done < "$paths"

printf 'true\n'
