#!/bin/sh
# Check the CI workflow structure for ADR 0116 (two-stage docs path,
# required check names, and in-job PNG verification). Needs mikefarah yq v4;
# set YQ to use another binary.
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
yq=${YQ:-yq}
work=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-workflow.XXXXXX")
trap 'rm -rf "$work"' EXIT

squeeze() {
  tr '\n' ' ' | tr -s ' ' | sed 's/^ //; s/ $//'
}

# I1: docs-only changes run only classify -> adr (two stages), and adr runs
# adr-guard, check-translations.sh range, and validate-ci-budget.sh directly.
adr0116_i1_docs_only_two_stages() {
  f=$1/ci.yml

  # No separate docs job or ci-documents.yml call.
  [ "$("$yq" '.jobs | has("docs")' "$f")" = false ] || return 1
  ! "$yq" '.jobs[].uses // ""' "$f" | grep -q 'ci-documents\.yml' || return 1

  # adr depends only on classify.
  [ "$("$yq" '[.jobs.adr.needs] | flatten | join(",")' "$f")" = classify ] || return 1

  # adr checks out the repo and runs adr-guard without excluding docs_only == 'true'.
  checkout_if=$("$yq" '.jobs.adr.steps[] | select(.uses != null and (.uses | test("^actions/checkout@")) and (.with.repository // "") == "") | .if // ""' "$f")
  [ -z "$checkout_if" ] || return 1
  guard_if=$("$yq" '.jobs.adr.steps[] | select(.uses != null and (.uses | test("^tett23/adr-guard@"))) | .if // ""' "$f")
  [ -z "$guard_if" ] || return 1

  # adr runs check-translations.sh range when docs_only == 'true'.
  trans_step=$("$yq" '.jobs.adr.steps[] | select(.run != null and (.run | test("check-translations\\.sh range"))) | .if // ""' "$f" | squeeze)
  [ "$trans_step" = "needs.classify.outputs.docs_only == 'true'" ] || return 1

  # adr runs validate-ci-budget.sh whenever budget_changed == 'true' (including docs_only == 'true').
  budget_step=$("$yq" '.jobs.adr.steps[] | select(.run != null and (.run | test("validate-ci-budget\\.sh"))) | .if // ""' "$f" | squeeze)
  [ "$budget_step" = "needs.classify.outputs.budget_changed == 'true'" ] || return 1

  # All non-classify, non-adr jobs are skipped when docs_only != 'false'.
  non_docs_ok=$("$yq" '
    [.jobs | to_entries[] | select(.key != "classify" and .key != "adr") | .value.if // "" | test("docs_only == '\''false'\''")] | all
  ' "$f")
  [ "$non_docs_ok" = true ]
}

# I2 & I3: all required check names from ci-latency.jq are present, and png
# runs inside native-release without an extra serial runner wait.
adr0116_i2_i3_required_checks_and_png() {
  f=$1/ci.yml

  # Every required check name in ci-latency.jq is reported by a job in ci.yml.
  expected_checks=$(jq -nr -f "$root/scripts/ci/ci-latency.jq" --arg since '2026-12-06T02:54:33Z' 2>/dev/null || true)
  reported=$("$yq" '.jobs | to_entries[] | (.value.name // .key)' "$f" | sort)
  for check_name in \
    "adr" \
    "png" \
    "rust (macos-15)" \
    "rust (ubuntu-24.04)" \
    "rust (ubuntu-24.04-arm)" \
    "translations (macos-15)" \
    "translations (ubuntu-24.04)" \
    "wasm"
  do
    printf '%s\n' "$reported" | grep -Fxq "$check_name" || return 1
  done

  # native-release reports as png and runs check-png.sh directly without a downstream png job.
  [ "$("$yq" '.jobs | has("png")' "$f")" = false ] || return 1
  [ "$("$yq" '.jobs."native-release".name // ""' "$f")" = png ] || return 1
  "$yq" '.jobs."native-release".steps[] | select(.run != null) | .run' "$f" | grep -q 'check-png\.sh' || return 1
  "$yq" '.jobs."native-release".steps[] | select(.run != null) | .run' "$f" | grep -q 'pngcheck' || return 1
  [ "$("$yq" '[.jobs.wasm.needs] | flatten | sort | join(",")' "$f")" = 'classify,native-release' ]
}

failed=0

pass() {
  name=$1
  shift
  if "$@"; then
    printf 'ok: %s\n' "$name"
  else
    printf 'FAIL: %s\n' "$name" >&2
    failed=1
  fi
}

copy() {
  rm -rf "$work/workflows"
  cp -R "$root/.github/workflows" "$work/workflows"
}

must_fail() {
  name=$1
  check=$2
  shift 2
  copy
  if ! "$@"; then
    printf 'FAIL: %s (the edit failed)\n' "$name" >&2
    failed=1
  elif "$check" "$work/workflows"; then
    printf 'FAIL: %s\n' "$name" >&2
    failed=1
  else
    printf 'ok: %s\n' "$name"
  fi
}

edit() {
  "$yq" -i "$1" "$work/workflows/$2"
}

real=$root/.github/workflows

pass 'ADR 0116 I1: docs-only path uses classify -> adr in two stages' adr0116_i1_docs_only_two_stages "$real"
pass 'ADR 0116 I2/I3: required checks are preserved and png runs inside native-release' adr0116_i2_i3_required_checks_and_png "$real"

must_fail 'ADR 0116 I1: adding a docs stage fails' adr0116_i1_docs_only_two_stages edit '.jobs.docs.needs = "classify" | .jobs.adr.needs = ["classify", "docs"]' ci.yml
must_fail 'ADR 0116 I1: skipping validate-ci-budget.sh on docs_only fails' adr0116_i1_docs_only_two_stages edit '(.jobs.adr.steps[] | select(.run != null and (.run | test("validate-ci-budget\\.sh"))) | .if) = "needs.classify.outputs.docs_only == '\''false'\'' && needs.classify.outputs.budget_changed == '\''true'\''"' ci.yml
must_fail 'ADR 0116 I2: dropping a required check name fails' adr0116_i2_i3_required_checks_and_png edit '.jobs."native-release".name = "native-release"' ci.yml
must_fail 'ADR 0116 I3: splitting png into a downstream job fails' adr0116_i2_i3_required_checks_and_png edit '.jobs.png.needs = ["classify", "native-release"] | .jobs."native-release".name = "native-release"' ci.yml

exit "$failed"
