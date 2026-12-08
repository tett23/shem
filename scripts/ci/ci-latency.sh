#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."

# The lower bound of the measurement window: the merge of the implementation
# (PR #65). Attempts created before it are not measured.
# See docs/adr/0056-budget-ci-latency.md and
# docs/adr/0059-measure-the-ci-budget-after-its-implementation.md.
WINDOW_START=2026-12-06T02:54:33Z

records() {
    jq --arg since "$WINDOW_START" -f scripts/ci/ci-latency.jq "$1"
}

# Call the GitHub API with curl. A token is used only when GH_TOKEN is set
# (the budget workflow); the command runs without one.
api() {
    if [ -n "${GH_TOKEN:-}" ]; then
        curl -fsS -H 'Accept: application/vnd.github+json' \
            -H "Authorization: Bearer $GH_TOKEN" "$1"
    else
        curl -fsS -H 'Accept: application/vnd.github+json' "$1"
    fi
}

collect() {
    repo=$1
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-latency.XXXXXX")
    trap 'rm -rf "$tmp"' EXIT HUP INT TERM
    : > "$tmp/attempts"
    page=1
    while :; do
        api "https://api.github.com/repos/$repo/actions/workflows/ci.yml/runs?event=pull_request&status=completed&created=>=$WINDOW_START&per_page=25&page=$page" \
            > "$tmp/page.json"
        # ISO 8601 UTC timestamps compare as strings. Attempts below the bound
        # are dropped even if the API returns them.
        jq -r --arg since "$WINDOW_START" '
            .workflow_runs[]
            | select(.created_at >= $since)
            | [.id, .created_at, .run_attempt, .conclusion] | @tsv
        ' "$tmp/page.json" > "$tmp/runs"

        while IFS="$(printf '\t')" read -r run_id created_at attempt conclusion; do
            if [ "$attempt" -ne 1 ]; then
                conclusion=$(api "https://api.github.com/repos/$repo/actions/runs/$run_id/attempts/1" | jq -r .conclusion)
            fi
            [ "$conclusion" != cancelled ] || continue
            api "https://api.github.com/repos/$repo/actions/runs/$run_id/attempts/1/jobs?per_page=100" \
                > "$tmp/jobs.json"
            jq -c --argjson id "$run_id" --arg created "$created_at" --arg conclusion "$conclusion" '
                    {
                      id: $id,
                      created_at: $created,
                      conclusion: $conclusion,
                      jobs: [.jobs[] | {name, started_at, completed_at}]
                    }
                ' "$tmp/jobs.json" >> "$tmp/attempts"
        done < "$tmp/runs"

        jq -s . "$tmp/attempts" > "$tmp/attempts.json"
        records "$tmp/attempts.json" > "$tmp/records.json"
        if jq -e '.count >= 20' "$tmp/records.json" > /dev/null \
            || jq -e '.workflow_runs | length < 25' "$tmp/page.json" > /dev/null; then
            cat "$tmp/records.json"
            return
        fi
        page=$((page + 1))
    done
}

# Print the P95 of a records file as the last line. When the file is absent or
# empty, collect the records from the public API first. With fewer than 20 runs
# in the window, print the count to stderr and exit 1.
percentile() {
    if [ -n "${1:-}" ]; then
        json=$(cat "$1")
    else
        json=$(collect "${GITHUB_REPOSITORY:-tett23/shem}")
    fi
    count=$(printf '%s\n' "$json" | jq -r .count)
    if [ "$count" -lt 20 ]; then
        printf 'The window has %s runs (20 needed).\n' "$count" >&2
        return 1
    fi
    printf '%s\n' "$json" | jq -r .p95
}

case "${1:-}" in
    records) records "$2" ;;
    collect) collect "$2" ;;
    percentile) percentile "${2:-}" ;;
    summary)
        jq -r '
          "Completed CI runs: \(.count). Missing timestamps or checks: \(.missing).",
          (if .count >= 20 then "P95: \(.p95) seconds."
           elif .count > 0 then "Reference P95: \(.p95) seconds (fewer than 20 runs)."
           else "No timing available."
           end),
          "",
          "| Run | Elapsed (s) | Last check | Before check start (s) | Check execution (s) |",
          "| --- | ---: | --- | ---: | ---: |",
          (.runs[] | "| \(.id) | \(.elapsed) | \(.job) | \(.before_job // "—") | \(.execution // "—") |")
        ' "$2"
        ;;
    *)
        printf '%s\n' "Usage: $0 {records|percentile|summary} FILE, $0 percentile, or $0 collect OWNER/REPOSITORY" >&2
        exit 2
        ;;
esac
