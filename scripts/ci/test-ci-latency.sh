#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-latency-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

# The window's lower bound (ADR 0059): 2026-12-06T02:54:33Z. The attempts of
# the tests are created one hour after it.
bound=$(jq -n '"2026-12-06T02:54:33Z" | fromdateiso8601')
base=$((bound + 3600))

jq -n --argjson base "$base" '
  def attempt($id; $elapsed):
    {
      id: $id,
      created_at: ($base + $id | todateiso8601),
      conclusion: "success",
      jobs: [
        "adr", "png", "wasm", "rust (ubuntu-24.04)", "rust (ubuntu-24.04-arm)",
        "rust (macos-15)", "translations (ubuntu-24.04)", "translations (macos-15)"
        | {
          name: .,
          conclusion: "success",
          started_at: ($base + $id + $elapsed - 51 | todateiso8601),
          completed_at: ($base + $id + $elapsed | todateiso8601)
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

# A fake curl: serves "$tmp/api/runs-<page>.json" and "$tmp/api/jobs-<id>.json"
# by the last argument (the URL), and logs every call. No network.
mkdir -p "$tmp/bin" "$tmp/api"
cat > "$tmp/bin/curl" <<'FAKE'
#!/bin/sh
for url; do :; done
printf '%s\n' "$*" >> "$FAKE_API/urls"
case "$url" in
    */actions/workflows/ci.yml/runs\?*)
        page=${url##*page=}
        cat "$FAKE_API/runs-$page.json" ;;
    */actions/runs/*/attempts/1/jobs*)
        id=${url#*/actions/runs/}
        id=${id%%/*}
        cat "$FAKE_API/jobs-$id.json" ;;
    *) exit 22 ;;
esac
FAKE
chmod +x "$tmp/bin/curl"

# Serve the attempts of a file as API responses on one page.
serve() {
    rm -f "$tmp/api/urls"
    jq '{workflow_runs: [.[] | {id, created_at, run_attempt: 1, conclusion}]}' "$1" \
        > "$tmp/api/runs-1.json"
    jq -c '.[]' "$1" | while read -r attempt; do
        id=$(printf '%s' "$attempt" | jq .id)
        printf '%s' "$attempt" | jq '{jobs}' > "$tmp/api/jobs-$id.json"
    done
}

# Run the script with the fake curl, without a token.
run_script() {
    env -u GH_TOKEN -u GITHUB_TOKEN PATH="$tmp/bin:$PATH" FAKE_API="$tmp/api" \
        GITHUB_REPOSITORY=tett23/shem sh scripts/ci/ci-latency.sh "$@"
}

# The first attempt, moved to the given id and creation time.
at() {
    jq -c --argjson id "$1" --arg created "$2" \
        '.[0] | .id = $id | .created_at = $created' "$tmp/attempts.json"
}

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
    if sh scripts/ci/ci-latency.sh percentile "$tmp/short-records.json" > "$tmp/percentile" 2> /dev/null; then
        return 1
    fi
    [ ! -s "$tmp/percentile" ]

    jq '.[0] as $first | . + [$first | .id = 0 | .created_at = "2020-01-01T00:00:00Z"]' \
        "$tmp/attempts.json" > "$tmp/history.json"
    sh scripts/ci/ci-latency.sh records "$tmp/history.json" > "$tmp/history-records.json"
    jq -e '.count == 20 and .p95 == 300 and all(.runs[]; .id != 0)' \
        "$tmp/history-records.json" > /dev/null
}

adr0059_i1_window_starts_at_the_merge_of_the_implementation() {
    # 18 attempts in the window, one at the bound (kept) and one a second
    # before it (dropped) give 19, not 20.
    { jq -c '.[0:18]' "$tmp/attempts.json"; at 901 2026-12-06T02:54:32Z; at 902 2026-12-06T02:54:33Z; } \
        | jq -s '.[0] + [.[1], .[2]]' > "$tmp/edge.json"
    sh scripts/ci/ci-latency.sh records "$tmp/edge.json" > "$tmp/edge-records.json"
    jq -e '.count == 19 and any(.runs[]; .id == 902) and all(.runs[]; .id != 901)' \
        "$tmp/edge-records.json" > /dev/null
    # A dropped attempt is not a missing one.
    jq -e '.missing == 0' "$tmp/edge-records.json" > /dev/null

    # collect asks the API for the window only, and does not fetch the jobs of
    # an attempt below the bound even when the API returns it.
    serve "$tmp/edge.json"
    run_script collect tett23/shem > "$tmp/collected.json"
    grep -F 'created=>=2026-12-06T02:54:33Z' "$tmp/api/urls" > /dev/null
    grep -F '/runs/902/attempts/1/jobs' "$tmp/api/urls" > /dev/null
    if grep -F '/runs/901/' "$tmp/api/urls" > /dev/null; then
        return 1
    fi
    jq -e '.count == 19 and all(.runs[]; .id != 901)' "$tmp/collected.json" > /dev/null
}

adr0059_i2_prints_the_value_with_20_attempts_and_exits_1_with_19() {
    jq '[.[0:20][]]' "$tmp/attempts.json" > "$tmp/twenty.json"
    jq '[.[0:19][]]' "$tmp/attempts.json" > "$tmp/nineteen.json"

    # 20 attempts in the window: the value on the last line, exit 0.
    serve "$tmp/twenty.json"
    status=0
    run_script percentile > "$tmp/out" 2> "$tmp/err" || status=$?
    [ "$status" -eq 0 ]
    [ "$(tail -n 1 "$tmp/out")" = 300 ]

    # 19 attempts: no value, the count on stderr, exit 1.
    serve "$tmp/nineteen.json"
    status=0
    run_script percentile > "$tmp/out" 2> "$tmp/err" || status=$?
    [ "$status" -eq 1 ]
    [ ! -s "$tmp/out" ]
    grep -F 19 "$tmp/err" > /dev/null

    # The same for a records file.
    sh scripts/ci/ci-latency.sh records "$tmp/nineteen.json" > "$tmp/nineteen-records.json"
    status=0
    run_script percentile "$tmp/nineteen-records.json" > "$tmp/out" 2> "$tmp/err" || status=$?
    [ "$status" -eq 1 ]
    [ ! -s "$tmp/out" ]
}

adr0059_i3_file_empty_and_absent_argument_give_the_same_value() {
    jq '[.[0:20][]]' "$tmp/attempts.json" > "$tmp/twenty.json"
    serve "$tmp/twenty.json"
    sh scripts/ci/ci-latency.sh records "$tmp/twenty.json" > "$tmp/twenty-records.json"
    from_file=$(run_script percentile "$tmp/twenty-records.json" | tail -n 1)
    from_empty=$(run_script percentile '' | tail -n 1)
    from_absent=$(run_script percentile | tail -n 1)
    [ "$from_file" = 300 ]
    [ "$from_empty" = "$from_file" ]
    [ "$from_absent" = "$from_file" ]
    # No token: no Authorization header in any call.
    if grep -i authorization "$tmp/api/urls" > /dev/null; then
        return 1
    fi
}

adr0056_i1_includes_queue_and_uses_nearest_rank
adr0056_a1_limits_history_and_withholds_incomplete_percentile
adr0059_i1_window_starts_at_the_merge_of_the_implementation
adr0059_i2_prints_the_value_with_20_attempts_and_exits_1_with_19
adr0059_i3_file_empty_and_absent_argument_give_the_same_value
printf '%s\n' 'CI latency budget tests passed'
