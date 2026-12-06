#!/usr/bin/env bash
# Classify the changes between two Git trees for CI (docs/adr/0056).
set -eu

if [ "$#" -ne 2 ]; then
  echo 'usage: classify-changes.sh <base> <head>' >&2
  exit 64
fi

if ! base=$(git rev-parse --verify --quiet --end-of-options "$1^{commit}") ||
   ! head=$(git rev-parse --verify --quiet --end-of-options "$2^{commit}"); then
  echo 'classify-changes: comparison unavailable, running all checks' >&2
  printf 'docs_only=false\nbudget_changed=true\n'
  exit 0
fi

paths=$(mktemp "${TMPDIR:-/tmp}/shem-ci-paths.XXXXXX")
trap 'rm -f "$paths"' EXIT
# A rename appears as a deletion and an addition, so both paths are checked.
git diff --no-renames --name-only -z "$base" "$head" -- > "$paths"

docs_only=false
budget_changed=false
if [ -s "$paths" ]; then
  docs_only=true
fi
while IFS= read -r -d '' path; do
  case "$path" in
    docs/budgets.md) budget_changed=true ;;
  esac
  case "$path" in
    README.*.md | CONTRIBUTING.*.md)
      case "$path" in
        */*) docs_only=false ;;
      esac
      ;;
    README | README.md | CONTRIBUTING | CONTRIBUTING.md | \
    docs/specifications.md | docs/roadmap.md | docs/budgets.md | docs/glossary.md | \
    docs/adr/*.md | docs/research/*.md | docs/audit/*.md | docs/audits/*.md | \
    docs/benchmark/*.md | docs/benchmarks/*.md) ;;
    *) docs_only=false ;;
  esac
done < "$paths"

printf 'docs_only=%s\nbudget_changed=%s\n' "$docs_only" "$budget_changed"
