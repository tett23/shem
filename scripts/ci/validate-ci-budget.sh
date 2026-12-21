#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
budget_check=$1
tmp=$(mktemp -d "${TMPDIR:-/tmp}/shem-budget-config.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

# Replay the budget boundary to check that the table can be measured without API access.
jq -n '{count: 20, p95: 300}' > "$tmp/records.json"
jq -n '{skipped: 0}' > "$tmp/skips.json"
SHEM_CI_LATENCY_RECORDS="$tmp/records.json" \
SHEM_CI_TEST_SKIPS="$tmp/skips.json" \
    sh "$budget_check" --measure-to "$tmp/result" docs/budgets.md
awk -F "$(printf '\037')" '
    NR > 1 {
        if (NF != 8 || $1 != "R") { print; failed = 1 }
        if ($1 == "R") { measured++ }
    }
    END { exit (failed || measured != 2) }
' "$tmp/result"
