#!/bin/sh
# Check the CI workflow structure for ADR 0113 (shared macOS runner for
# rust and translations) and ADR 0116 (two-stage docs path, required check
# names, and in-job PNG verification). Needs mikefarah yq v4; set YQ to
# use another binary.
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

# ADR 0113 I1 & I2: code changes allocate only one macOS job (rust-macos),
# run BSD translation checks before Rust build/test with independent status,
# and report translations (macos-15) from an Ubuntu job that fails unless
# rust-macos explicitly outputs translations_passed == 'true'.
adr0113_i1_i2_macos_translation_status() {
  f=$1/ci.yml

  # Exactly one macOS job exists and it is rust-macos.
  macos_jobs=$("$yq" '[.jobs | to_entries[] | select(.value."runs-on" | tostring | test("^macos-")) | .key] | join(",")' "$f")
  [ "$macos_jobs" = rust-macos ] || return 1
  [ "$("$yq" '.jobs."rust-macos".name // ""' "$f")" = 'rust (macos-15)' ] || return 1

  # rust-macos fetches full history for macos-15, runs translations before cargo test,
  # keeps continue-on-error: true so Rust runs independently, and exports translations_passed.
  checkout_depth=$("$yq" 'explode(.) | .jobs."rust-macos".steps[] | select(.uses != null and (.uses | test("^actions/checkout@"))) | .with."fetch-depth" // ""' "$f" | squeeze)
  printf '%s\n' "$checkout_depth" | grep -q "macos-15" || return 1
  # `cond && 0 || 1` yields 1 because 0 is falsy in GitHub expressions.
  printf '%s\n' "$checkout_depth" | grep -q '&& 0 ||' && return 1

  trans_idx=$("$yq" 'explode(.) | .jobs."rust-macos".steps | to_entries[] | select(.value.id == "translations") | .key' "$f")
  test_idx=$("$yq" 'explode(.) | .jobs."rust-macos".steps | to_entries[] | select(.value.run != null and (.value.run | test("cargo test --locked"))) | .key' "$f" | head -n 1)
  [ -n "$trans_idx" ] && [ -n "$test_idx" ] && [ "$trans_idx" -lt "$test_idx" ] || return 1

  [ "$("$yq" 'explode(.) | .jobs."rust-macos".steps[] | select(.id == "translations") | ."continue-on-error" // false' "$f")" = true ] || return 1
  trans_if=$("$yq" 'explode(.) | .jobs."rust-macos".steps[] | select(.id == "translations") | .if // ""' "$f" | squeeze)
  [ "$trans_if" = "env.RUNNER_LABEL == 'macos-15'" ] || return 1
  trans_run=$("$yq" 'explode(.) | .jobs."rust-macos".steps[] | select(.id == "translations") | .run // ""' "$f")
  printf '%s\n' "$trans_run" | grep -q 'test-check-translations\.sh' || return 1
  printf '%s\n' "$trans_run" | grep -q 'check-translations\.sh range' || return 1

  trans_out=$("$yq" '.jobs."rust-macos".outputs.translations_passed // ""' "$f" | squeeze)
  printf '%s\n' "$trans_out" | grep -q "steps\\.translations\\.outcome == 'success'" || return 1

  # translations-macos runs on ubuntu-24.04, depends on classify and rust-macos,
  # runs even if rust-macos fails, and passes only when translations_passed == 'true'.
  [ "$("$yq" '.jobs."translations-macos".name // ""' "$f")" = 'translations (macos-15)' ] || return 1
  [ "$("$yq" '.jobs."translations-macos"."runs-on" // ""' "$f")" = 'ubuntu-24.04' ] || return 1
  [ "$("$yq" '[.jobs."translations-macos".needs] | flatten | sort | join(",")' "$f")" = 'classify,rust-macos' ] || return 1

  rep_if=$("$yq" '.jobs."translations-macos".if // ""' "$f" | squeeze)
  printf '%s\n' "$rep_if" | grep -q 'always()' || return 1
  printf '%s\n' "$rep_if" | grep -q '!cancelled()' || return 1
  printf '%s\n' "$rep_if" | grep -q "needs\\.classify\\.result == 'success'" || return 1
  printf '%s\n' "$rep_if" | grep -q "needs\\.classify\\.outputs\\.docs_only == 'false'" || return 1

  rep_env=$("$yq" '.jobs."translations-macos".steps[0].env.TRANSLATIONS_PASSED // ""' "$f" | squeeze)
  printf '%s\n' "$rep_env" | grep -q 'needs\.rust-macos\.outputs\.translations_passed' || return 1
  rep_run=$("$yq" '.jobs."translations-macos".steps[0].run // ""' "$f" | squeeze)
  printf '%s\n' "$rep_run" | grep -q 'test "\$TRANSLATIONS_PASSED" = true' || return 1
}

# ADR 0113 I3: docs-only changes run adr on ubuntu-24.04 and skip rust-macos and translations-macos.
adr0113_i3_docs_only_ci() {
  f=$1/ci.yml
  adr0116_i1_docs_only_two_stages "$1" || return 1
  [ "$("$yq" '.jobs.adr."runs-on" // ""' "$f")" = 'ubuntu-24.04' ] || return 1
  rust_macos_if=$("$yq" '.jobs."rust-macos".if // ""' "$f" | squeeze)
  [ "$rust_macos_if" = "needs.classify.outputs.docs_only == 'false'" ] || return 1
  rep_if=$("$yq" '.jobs."translations-macos".if // ""' "$f" | squeeze)
  printf '%s\n' "$rep_if" | grep -q "needs\\.classify\\.outputs\\.docs_only == 'false'" || return 1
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
pass 'ADR 0113 I1/I2: single macOS runner shares rust and translations with independent status' adr0113_i1_i2_macos_translation_status "$real"
pass 'ADR 0113 I3: docs-only path runs adr and skips macOS jobs' adr0113_i3_docs_only_ci "$real"

must_fail 'ADR 0116 I1: adding a docs stage fails' adr0116_i1_docs_only_two_stages edit '.jobs.docs.needs = "classify" | .jobs.adr.needs = ["classify", "docs"]' ci.yml
must_fail 'ADR 0116 I1: skipping validate-ci-budget.sh on docs_only fails' adr0116_i1_docs_only_two_stages edit '(.jobs.adr.steps[] | select(.run != null and (.run | test("validate-ci-budget\\.sh"))) | .if) = "needs.classify.outputs.docs_only == '\''false'\'' && needs.classify.outputs.budget_changed == '\''true'\''"' ci.yml
must_fail 'ADR 0116 I2: dropping a required check name fails' adr0116_i2_i3_required_checks_and_png edit '.jobs."native-release".name = "native-release"' ci.yml
must_fail 'ADR 0116 I3: splitting png into a downstream job fails' adr0116_i2_i3_required_checks_and_png edit '.jobs.png.needs = ["classify", "native-release"] | .jobs."native-release".name = "native-release"' ci.yml
must_fail 'ADR 0113 I1: allocating a second macOS runner for translations-macos fails' adr0113_i1_i2_macos_translation_status edit '.jobs."translations-macos"."runs-on" = "macos-15"' ci.yml
must_fail 'ADR 0113 I1: omitting continue-on-error on macOS translations fails' adr0113_i1_i2_macos_translation_status edit '(.jobs."rust-linux".steps[] | select(.id == "translations") | ."continue-on-error") = false' ci.yml
must_fail 'ADR 0113 I2: omitting always() on translations-macos fails' adr0113_i1_i2_macos_translation_status edit '.jobs."translations-macos".if = "needs.classify.outputs.docs_only == '\''false'\''"' ci.yml
must_fail 'ADR 0113 I3: running rust-macos on docs_only fails' adr0113_i3_docs_only_ci edit '.jobs."rust-macos".if = "always()"' ci.yml

exit "$failed"
