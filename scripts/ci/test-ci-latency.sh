#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-latency-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

jq -n '
  def attempt($id; $elapsed):
    {
      id: $id,
      created_at: (1700000000 + $id | todateiso8601),
      conclusion: "success",
      jobs: [
        "adr", "png", "wasm", "rust (ubuntu-24.04)", "rust (ubuntu-24.04-arm)",
        "rust (macos-15)", "translations (ubuntu-24.04)", "translations (macos-15)"
        | {
          name: .,
          conclusion: "success",
          started_at: (1700000000 + $id + $elapsed - 51 | todateiso8601),
          completed_at: (1700000000 + $id + $elapsed | todateiso8601)
        }
      ]
    };
  [range(1; 19) | attempt(.; 299)]
  + [
    (attempt(19; 300) | .jobs[0].conclusion = "skipped"),
    (attempt(20; 301) | .jobs[0].conclusion = "failure"),
    (attempt(21; 999) | .conclusion = "cancelled"),
    (attempt(22; 999) | .jobs[0].completed_at = null)
  ]
' > "$tmp/attempts.json"

adr0056_i1_includes_queue_and_uses_nearest_rank() {
    sh scripts/ci/ci-latency.sh records "$tmp/attempts.json" > "$tmp/records.json"
    jq -e '
      .count == 20 and .missing == 1 and .p95 == 300
      and ([.runs[] | select(.elapsed > 300) | .elapsed] == [301])
      and (.runs[0] | .id == 20 and .elapsed == 301 and .before_job == 250 and .execution == 51)
    ' "$tmp/records.json" > /dev/null
    [ "$(sh scripts/ci/ci-latency.sh percentile "$tmp/records.json")" = 300 ]
}

adr0056_a1_limits_history_and_withholds_incomplete_percentile() {
    jq '[.[0:19][]]' "$tmp/attempts.json" > "$tmp/short.json"
    sh scripts/ci/ci-latency.sh records "$tmp/short.json" > "$tmp/short-records.json"
    jq -e '.count == 19 and .p95 == 300' "$tmp/short-records.json" > /dev/null
    if sh scripts/ci/ci-latency.sh percentile "$tmp/short-records.json" > "$tmp/percentile"; then
        return 1
    fi
    [ ! -s "$tmp/percentile" ]

    jq '.[0] as $first | . + [$first | .id = 0 | .created_at = "2020-01-01T00:00:00Z"]' \
        "$tmp/attempts.json" > "$tmp/history.json"
    sh scripts/ci/ci-latency.sh records "$tmp/history.json" > "$tmp/history-records.json"
    jq -e '.count == 20 and .p95 == 300 and all(.runs[]; .id != 0)' \
        "$tmp/history-records.json" > /dev/null
}

adr0056_i1_includes_queue_and_uses_nearest_rank
adr0056_a1_limits_history_and_withholds_incomplete_percentile
printf '%s\n' 'CI latency budget tests passed'
