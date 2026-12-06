#!/bin/sh
# Exercise the classifier against real Git trees (docs/adr/0056).
set -eu

script=$(cd "$(dirname "$0")" && pwd)/classify-changes.sh
work=$(mktemp -d "${TMPDIR:-/tmp}/shem-classify.XXXXXX")
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q
git config user.name 'shem CI test'
git config user.email 'ci@example.invalid'
git config commit.gpgsign false
git config core.hooksPath /dev/null

commit() {
  git add -A
  git commit -qm "$1"
}

check() {
  label=$1
  expected=$2
  budget=$3
  shift 3
  result=$(bash "$script" "$@")
  want=$(printf 'docs_only=%s\nbudget_changed=%s' "$expected" "$budget")
  if [ "$result" != "$want" ]; then
    printf '%s: expected\n%s\ngot\n%s\n' "$label" "$want" "$result" >&2
    exit 1
  fi
}

mkdir -p docs/adr docs/benchmark docs/research src tests/fixtures
printf 'source\n' > src/main.rs
printf 'fixture\n' > tests/fixtures/example.pdf
commit initial
root=$(git rev-parse HEAD)

printf 'readme\n' > README.ja.md
printf 'contributing\n' > CONTRIBUTING.md
printf 'adr\n' > docs/adr/0001-example.md
printf 'plan\n' > docs/roadmap.md
printf 'results\n' > docs/benchmark/record.md
note=$(printf 'docs/research/調査\n2026.md')
printf 'research\n' > "$note"
commit docs
docs=$(git rev-parse HEAD)
check 'documents and newline in a path' true false "$root" "$docs"
check 'missing comparison' false true missing "$docs"
check 'initial push' false true 0000000000000000000000000000000000000000 "$docs"
check 'invalid head' false true "$root" missing
check 'empty comparison' false false "$docs" "$docs"

git mv "$note" docs/research/renamed.md
rm docs/roadmap.md
commit 'rename and delete documents'
check 'document rename and deletion' true false HEAD^ HEAD

printf 'budget\n' > docs/budgets.md
commit 'add budget'
check 'budget addition' true true HEAD^ HEAD
git mv docs/budgets.md docs/research/budget-history.md
commit 'move budget'
check 'budget removal by rename' true true HEAD^ HEAD

printf 'more research\n' > docs/research/more.md
printf 'changed fixture\n' >> tests/fixtures/example.pdf
commit 'mixed changes'
check 'fixture alongside documents' false false HEAD^ HEAD

git mv src/main.rs docs/research/source.md
commit 'move source into documents'
check 'move from source into documents' false false HEAD^ HEAD
rm tests/fixtures/example.pdf
commit 'remove fixture'
check 'fixture deletion' false false HEAD^ HEAD

printf 'not a document\n' > docs/research/tool.sh
commit 'add tool'
check 'non-Markdown in document directory' false false HEAD^ HEAD
printf 'out of scope\n' > docs/random.md
commit 'add other document'
check 'Markdown outside document scope' false false HEAD^ HEAD
printf 'fixture\n' > tests/fixtures/README.md
commit 'add Markdown fixture'
check 'Markdown under tests' false false HEAD^ HEAD
printf 'CI\n' > README.sh
commit 'add shell entry point'
check 'README script' false false HEAD^ HEAD

mkdir README.generated
printf 'nested output\n' > README.generated/index.md
commit 'add nested Markdown'
check 'README name at root only' false false HEAD^ HEAD

git switch -q --detach "$root"
printf 'change from base\n' >> tests/fixtures/example.pdf
commit 'advance base'
git merge -q --no-ff -m 'simulate PR merge' "$docs"
check 'PR merge against its first parent' true false HEAD^1 HEAD
printf 'shem classification tests passed\n'
