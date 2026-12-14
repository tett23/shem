#!/bin/sh
# Check the workflow that reports failed scheduled runs in ci-failure issues
# (docs/adr/0114). Needs mikefarah yq v4; set YQ to use another binary.
# Each "must fail" case edits a copy of .github/workflows in a temporary
# directory and checks that the invariant then fails.
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
yq=${YQ:-yq}
work=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-failure.XXXXXX")
trap 'rm -rf "$work"' EXIT

expected_if="\${{ (github.event.workflow_run.event == 'schedule' || github.event.workflow_run.event == 'workflow_dispatch') && github.event.workflow_run.head_branch == 'main' && github.event.workflow_run.conclusion != 'cancelled' }}"

squeeze() {
  tr '\n' ' ' | tr -s ' ' | sed 's/^ //; s/ $//'
}

# I1: the watched workflows are exactly the scheduled workflows.
check_i1() {
  dir=$1
  scheduled=$(for f in "$dir"/*.yml; do
    "$yq" 'select(.on.schedule != null) | .name' "$f"
  done | sort)
  watched=$("$yq" '.on.workflow_run.workflows[]' "$dir/ci-failure.yml" | sort)
  [ -n "$scheduled" ] && [ "$scheduled" = "$watched" ] &&
    [ "$("$yq" '.on.workflow_run.types | join(",")' "$dir/ci-failure.yml")" = completed ]
}

# I2: one job, with exactly these permissions and the start condition.
check_i2() {
  f=$1/ci-failure.yml
  [ "$("$yq" '.jobs | length' "$f")" = 1 ] || return 1
  perms=$("$yq" '.jobs[].permissions | to_entries | sort_by(.key) | map(.key + "=" + .value) | join(",")' "$f")
  [ "$perms" = 'actions=read,contents=read,issues=write' ] || return 1
  [ "$("$yq" '.jobs[].if' "$f" | squeeze)" = "$expected_if" ] || return 1
  [ "$("$yq" '.permissions // {} | to_entries | length' "$f")" = 0 ]
}

# I3: one checkout, of tett23/dotfiles at a 40-hex commit, without
# credentials; no step runs cargo.
check_i3() {
  f=$1/ci-failure.yml
  [ "$("$yq" '[.jobs[].steps[] | select(.uses != null and (.uses | test("^actions/checkout@")))] | length' "$f")" = 1 ] || return 1
  [ "$("$yq" '.jobs[].steps[] | select(.uses != null and (.uses | test("^actions/checkout@"))) | .with.repository' "$f")" = tett23/dotfiles ] || return 1
  "$yq" '.jobs[].steps[] | select(.uses != null and (.uses | test("^actions/checkout@"))) | .with.ref' "$f" |
    grep -Eqx '[0-9a-f]{40}' || return 1
  [ "$("$yq" '.jobs[].steps[] | select(.uses != null and (.uses | test("^actions/checkout@"))) | .with.persist-credentials' "$f")" = false ] || return 1
  ! "$yq" '.jobs[].steps[] | select(.run != null) | .run' "$f" | grep -q cargo
}

# I4: no job of fuzz.yml, nor the workflow itself, can write issues.
check_i4() {
  f=$1/fuzz.yml
  ! {
    "$yq" '(.permissions, .jobs[].permissions) | select(tag == "!!str")' "$f"
    "$yq" '(.permissions, .jobs[].permissions) | select(tag == "!!map") | .issues' "$f"
  } | grep -Eqx 'write|write-all'
}

# I5: the report step passes the run's ID and the kind fuzz.
check_i5() {
  f=$1/ci-failure.yml
  runs=$("$yq" '[.jobs[].steps[] | select(.run != null and (.run | test("report-ci-failure")))] | length' "$f")
  [ "$runs" = 1 ] || return 1
  run=$("$yq" '.jobs[].steps[] | select(.run != null and (.run | test("report-ci-failure"))) | .run' "$f" | squeeze)
  [ "$run" = 'sh .ci-tools/bin/report-ci-failure --run "$RUN_ID" fuzz' ] || return 1
  [ "$("$yq" '.jobs[].steps[] | select(.run != null and (.run | test("report-ci-failure"))) | .env.RUN_ID' "$f")" = '${{ github.event.workflow_run.id }}' ]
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

# must_fail <name> <check> <edit command...>: the edit breaks the check.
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

add_scheduled() {
  printf 'name: Nightly\non:\n  schedule:\n    - cron: "0 0 * * *"\njobs: {}\n' > "$work/workflows/nightly.yml"
}

real=$root/.github/workflows

pass 'ADR 0114 I1: the watched workflows are {Fuzz}, the scheduled workflows' check_i1 "$real"
[ "$("$yq" '.on.workflow_run.workflows | join(",")' "$real/ci-failure.yml")" = Fuzz ] ||
  { printf 'FAIL: ADR 0114 I1: the watched set is not {Fuzz}\n' >&2; failed=1; }
pass 'ADR 0114 I2: the report job has only actions, contents read and issues write, and the start condition' check_i2 "$real"
pass 'ADR 0114 I3: the only checkout is tett23/dotfiles at a 40-hex commit without credentials, and no step runs cargo' check_i3 "$real"
pass 'ADR 0114 I4: no job of fuzz.yml has issues: write' check_i4 "$real"
pass 'ADR 0114 I5: the report step passes the run ID and the kind fuzz' check_i5 "$real"

must_fail 'ADR 0114 I1: a new scheduled workflow that is not watched fails' check_i1 add_scheduled
must_fail 'ADR 0114 I2: contents: write on the report job fails' check_i2 edit '.jobs.report.permissions.contents = "write"' ci-failure.yml
must_fail 'ADR 0114 I2: an if without the head_branch condition fails' check_i2 edit ".jobs.report.if = \"\${{ (github.event.workflow_run.event == 'schedule' || github.event.workflow_run.event == 'workflow_dispatch') && github.event.workflow_run.conclusion != 'cancelled' }}\"" ci-failure.yml
must_fail 'ADR 0114 I3: the dotfiles ref master fails' check_i3 edit '(.jobs.report.steps[] | select(.uses != null and (.uses | test("^actions/checkout@"))) | .with.ref) = "master"' ci-failure.yml
must_fail 'ADR 0114 I4: issues: write on a fuzz.yml job fails' check_i4 edit '.jobs.fuzz.permissions.issues = "write"' fuzz.yml
must_fail 'ADR 0114 I5: the kind scheduled fails' check_i5 edit '(.jobs.report.steps[] | select(.run != null and (.run | test("report-ci-failure"))) | .run) = "sh .ci-tools/bin/report-ci-failure --run \"$RUN_ID\" scheduled"' ci-failure.yml

exit "$failed"
