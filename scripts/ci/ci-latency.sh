#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."

records() {
    jq -f scripts/ci/ci-latency.jq "$1"
}

collect() {
    repo=$1
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-latency.XXXXXX")
    trap 'rm -rf "$tmp"' EXIT HUP INT TERM
    : > "$tmp/attempts"
    page=1
    while :; do
        gh api "repos/$repo/actions/workflows/ci.yml/runs?event=pull_request&status=completed&per_page=25&page=$page" \
            > "$tmp/page.json"
        jq -r '.workflow_runs[] | [.id, .created_at, .run_attempt, .conclusion] | @tsv' \
            "$tmp/page.json" > "$tmp/runs"

        while IFS="$(printf '\t')" read -r run_id created_at attempt conclusion; do
            if [ "$attempt" -ne 1 ]; then
                conclusion=$(gh api "repos/$repo/actions/runs/$run_id/attempts/1" --jq .conclusion)
            fi
            [ "$conclusion" != cancelled ] || continue
            gh api --paginate --slurp "repos/$repo/actions/runs/$run_id/attempts/1/jobs?per_page=100" \
                > "$tmp/jobs.json"
            jq -c --argjson id "$run_id" --arg created "$created_at" --arg conclusion "$conclusion" '
                    {
                      id: $id,
                      created_at: $created,
                      conclusion: $conclusion,
                      jobs: [.[].jobs[] | {name, started_at, completed_at}]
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

case "${1:-}" in
    records) records "$2" ;;
    collect) collect "$2" ;;
    percentile) jq -er 'select(.count >= 20) | .p95' "$2" ;;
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
        printf '%s\n' "Usage: $0 {records|percentile|summary} FILE or $0 collect OWNER/REPOSITORY" >&2
        exit 2
        ;;
esac
