#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-test-skips-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

mkdir -p "$tmp/bin" "$tmp/api"

# Fake curl: serves runs, jobs, and job logs from "$FAKE_API" without network access.
cat > "$tmp/bin/curl" <<'FAKE'
#!/bin/sh
for url; do :; done
printf '%s\n' "$*" >> "$FAKE_API/urls"
case "$url" in
    */actions/workflows/ci.yml/runs\?*)
        page=${url##*page=}
        page=${page%%&*}
        cat "$FAKE_API/runs-$page.json" ;;
    */actions/runs/*/jobs*)
        id=${url#*/actions/runs/}
        id=${id%%/*}
        cat "$FAKE_API/jobs-$id.json" ;;
    */actions/jobs/*/logs)
        job_id=${url#*/actions/jobs/}
        job_id=${job_id%%/*}
        cat "$FAKE_API/log-$job_id.txt" ;;
    *) exit 22 ;;
esac
FAKE
chmod +x "$tmp/bin/curl"

# Serve an array of runs (with embedded jobs and logs) as GitHub API responses.
serve() {
    rm -f "$tmp/api/urls" "$tmp/api"/runs-*.json "$tmp/api"/jobs-*.json "$tmp/api"/log-*.txt
    jq '{workflow_runs: [.[] | {id, created_at, run_attempt: (.run_attempt // 1), conclusion}]}' "$1" \
        > "$tmp/api/runs-1.json"
    jq -c '.[]' "$1" | while IFS= read -r run; do
        run_id=$(printf '%s' "$run" | jq -r '.id')
        printf '%s' "$run" | jq '{jobs: [.jobs | to_entries[] | {id: (.value.id // ($run_id * 100 + .key)), name: .value.name, conclusion: .value.conclusion}]}' \
            --argjson run_id "$run_id" > "$tmp/api/jobs-$run_id.json"
        printf '%s' "$run" | jq -c '.jobs | to_entries[]' | while IFS= read -r entry; do
            idx=$(printf '%s' "$entry" | jq -r '.key')
            job_id=$(printf '%s' "$entry" | jq -r --argjson run_id "$run_id" --argjson idx "$idx" '.value.id // ($run_id * 100 + $idx)')
            printf '%s' "$entry" | jq -r '.value.log // ""' > "$tmp/api/log-$job_id.txt"
        done
    done
}

run_script() {
    env -u GH_TOKEN -u GITHUB_TOKEN PATH="$tmp/bin:$PATH" FAKE_API="$tmp/api" \
        GITHUB_REPOSITORY=tett23/shem sh scripts/ci/ci-test-skips.sh "$@"
}

make_rust_log_zero() {
    cat <<'EOF'
2026-12-17T15:13:21.1234567Z ##[group]Run cargo test --locked
2026-12-17T15:13:21.1234568Z ##[endgroup]
2026-12-17T15:13:22.0000000Z      Running unittests src/lib.rs (target/debug/deps/shem-abc123)
2026-12-17T15:13:22.0000001Z test font::cff::tests::the_width_is_read_and_ignored ... ok
2026-12-17T15:13:22.0000002Z test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
EOF
}

make_rust_log_with_jpx_ignored() {
    cat <<'EOF'
2026-12-17T15:13:21.1234567Z ##[group]Run cargo test --locked
2026-12-17T15:13:21.1234568Z ##[endgroup]
2026-12-17T15:13:22.0000000Z      Running unittests src/lib.rs (target/debug/deps/shem-abc123)
2026-12-17T15:13:22.0000001Z test font::cff::tests::the_width_is_read_and_ignored ... ok
2026-12-17T15:13:22.0000002Z test result: ok. 10 passed; 0 failed; 0 ignored; 0 filtered out
2026-12-17T15:13:22.0000003Z      Running tests/jpx_conformance.rs (target/debug/deps/jpx_conformance-def456)
2026-12-17T15:13:22.0000004Z test adr0082_i3_i4_i6_conformance ... ignored, needs the files of sh scripts/fetch-jpx-conformance.sh
2026-12-17T15:13:22.0000005Z test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out
EOF
}

make_rust_log_ubuntu_with_reexec() {
    make_rust_log_with_jpx_ignored
    cat <<'EOF'
2026-12-17T15:14:00.0000000Z ##[group]Run cargo test --locked --test jpx_conformance -- --ignored
2026-12-17T15:14:00.0000001Z ##[endgroup]
2026-12-17T15:14:01.0000000Z      Running tests/jpx_conformance.rs (target/debug/deps/jpx_conformance-def456)
2026-12-17T15:14:01.0000001Z test adr0082_i3_i4_i6_conformance ... ok
2026-12-17T15:14:01.0000002Z test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out
EOF
}

make_wasm_log_zero() {
    printf '2026-12-17T15:15:00.0000000Z \033[32mok\033[0m | 17 passed | 0 failed (1s)\r\n'
}

adr0135_i1_zero_skips_and_jpx_conformance_reexecuted() {
    # Case 1: 4 jobs run & succeed, 0 ignored, passing test name contains "ignored".
    rust0=$(make_rust_log_zero)
    wasm0=$(make_wasm_log_zero)
    jq -n --arg r "$rust0" --arg w "$wasm0" '[{
      id: 101,
      created_at: "2026-12-17T15:00:00Z",
      conclusion: "success",
      jobs: [
        {name: "classify", conclusion: "success"},
        {name: "rust (ubuntu-24.04)", conclusion: "success", log: $r},
        {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $r},
        {name: "rust (macos-15)", conclusion: "success", log: $r},
        {name: "wasm", conclusion: "success", log: $w}
      ]
    }]' > "$tmp/case1.json"
    serve "$tmp/case1.json"
    run_script collect tett23/shem > "$tmp/out1.json"
    jq -e '.skipped == 0 and .rust_ignored == 0 and .rust_unexecuted == 0 and .deno_ignored == 0' "$tmp/out1.json" > /dev/null
    [ "$(run_script count "$tmp/out1.json")" = 0 ]

    # Case 2: adr0082_i3_i4_i6_conformance ignored in all 3 Rust jobs, re-executed & ok in rust (ubuntu-24.04).
    rust_u=$(make_rust_log_ubuntu_with_reexec)
    rust_o=$(make_rust_log_with_jpx_ignored)
    jq -n --arg ru "$rust_u" --arg ro "$rust_o" --arg w "$wasm0" '[{
      id: 102,
      created_at: "2026-12-17T15:10:00Z",
      conclusion: "success",
      jobs: [
        {name: "classify", conclusion: "success"},
        {name: "rust (ubuntu-24.04)", conclusion: "success", log: $ru},
        {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $ro},
        {name: "rust (macos-15)", conclusion: "success", log: $ro},
        {name: "wasm", conclusion: "success", log: $w}
      ]
    }]' > "$tmp/case2.json"
    serve "$tmp/case2.json"
    run_script collect tett23/shem > "$tmp/out2.json"
    jq -e '.skipped == 0 and .rust_ignored == 1 and .rust_reexecuted == 1 and .rust_unexecuted == 0 and .deno_ignored == 0' "$tmp/out2.json" > /dev/null
    [ "$(run_script count "$tmp/out2.json")" = 0 ]
}

adr0135_i2_detects_unexecuted_rust_deno_and_skipped_jobs() {
    rust_u=$(make_rust_log_ubuntu_with_reexec)
    rust_o=$(make_rust_log_with_jpx_ignored)
    wasm0=$(make_wasm_log_zero)

    # 1) Unexecuted Rust #[ignore] (new_ignored_test not re-executed).
    rust_o_extra=$(printf '%s\n%s\n' "$rust_o" '2026-12-17T15:13:22.0000006Z test new_ignored_test ... ignored')
    jq -n --arg ru "$rust_u" --arg ro "$rust_o" --arg roe "$rust_o_extra" --arg w "$wasm0" '[{
      id: 201,
      created_at: "2026-12-17T16:00:00Z",
      conclusion: "success",
      jobs: [
        {name: "classify", conclusion: "success"},
        {name: "rust (ubuntu-24.04)", conclusion: "success", log: $ru},
        {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $roe},
        {name: "rust (macos-15)", conclusion: "success", log: $ro},
        {name: "wasm", conclusion: "success", log: $w}
      ]
    }]' > "$tmp/i2_rust_extra.json"
    run_script evaluate "$tmp/i2_rust_extra.json" > "$tmp/i2_rust_extra_out.json"
    jq -e '.skipped == 1 and .rust_unexecuted == 1' "$tmp/i2_rust_extra_out.json" > /dev/null

    # 2) jpx_conformance -- --ignored missing or failed -> 1 unexecuted.
    jq -n --arg ro "$rust_o" --arg w "$wasm0" '[{
      id: 202,
      created_at: "2026-12-17T16:01:00Z",
      conclusion: "success",
      jobs: [
        {name: "classify", conclusion: "success"},
        {name: "rust (ubuntu-24.04)", conclusion: "success", log: $ro},
        {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $ro},
        {name: "rust (macos-15)", conclusion: "success", log: $ro},
        {name: "wasm", conclusion: "success", log: $w}
      ]
    }]' > "$tmp/i2_jpx_missing.json"
    run_script evaluate "$tmp/i2_jpx_missing.json" > "$tmp/i2_jpx_missing_out.json"
    jq -e '.skipped == 1 and .rust_unexecuted == 1' "$tmp/i2_jpx_missing_out.json" > /dev/null

    # 3) Deno "1 ignored" and "0 ignored (1 step)".
    wasm_1="ok | 16 passed | 0 failed | 1 ignored (1s)"
    wasm_step="ok | 17 passed | 0 failed | 0 ignored (1 step) (1s)"
    jq -n --arg ru "$rust_u" --arg ro "$rust_o" --arg w "$wasm_1" '[{
      id: 203,
      created_at: "2026-12-17T16:02:00Z",
      conclusion: "success",
      jobs: [
        {name: "classify", conclusion: "success"},
        {name: "rust (ubuntu-24.04)", conclusion: "success", log: $ru},
        {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $ro},
        {name: "rust (macos-15)", conclusion: "success", log: $ro},
        {name: "wasm", conclusion: "success", log: $w}
      ]
    }]' > "$tmp/i2_deno_1.json"
    run_script evaluate "$tmp/i2_deno_1.json" > "$tmp/i2_deno_1_out.json"
    jq -e '.skipped == 1 and .deno_ignored == 1' "$tmp/i2_deno_1_out.json" > /dev/null

    jq -n --arg ru "$rust_u" --arg ro "$rust_o" --arg w "$wasm_step" '[{
      id: 204,
      created_at: "2026-12-17T16:03:00Z",
      conclusion: "success",
      jobs: [
        {name: "classify", conclusion: "success"},
        {name: "rust (ubuntu-24.04)", conclusion: "success", log: $ru},
        {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $ro},
        {name: "rust (macos-15)", conclusion: "success", log: $ro},
        {name: "wasm", conclusion: "success", log: $w}
      ]
    }]' > "$tmp/i2_deno_step.json"
    run_script evaluate "$tmp/i2_deno_step.json" > "$tmp/i2_deno_step_out.json"
    jq -e '.skipped == 1 and .deno_ignored == 1' "$tmp/i2_deno_step_out.json" > /dev/null

    # 4) Skip latest docs_only == 'true' run and pick latest docs_only == 'false' run with skipped wasm job.
    jq -n --arg ru "$rust_u" --arg ro "$rust_o" '[
      {
        id: 205,
        created_at: "2026-12-17T16:05:00Z",
        conclusion: "success",
        jobs: [
          {name: "classify", conclusion: "success"},
          {name: "adr", conclusion: "success"},
          {name: "rust (ubuntu-24.04)", conclusion: "skipped"},
          {name: "rust (ubuntu-24.04-arm)", conclusion: "skipped"},
          {name: "rust (macos-15)", conclusion: "skipped"},
          {name: "png", conclusion: "skipped"},
          {name: "wasm", conclusion: "skipped"},
          {name: "translations (ubuntu-24.04)", conclusion: "skipped"},
          {name: "translations (macos-15)", conclusion: "skipped"}
        ]
      },
      {
        id: 206,
        created_at: "2026-12-17T16:04:00Z",
        conclusion: "success",
        jobs: [
          {name: "classify", conclusion: "success"},
          {name: "adr", conclusion: "success"},
          {name: "rust (ubuntu-24.04)", conclusion: "success", log: $ru},
          {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $ro},
          {name: "rust (macos-15)", conclusion: "success", log: $ro},
          {name: "png", conclusion: "success"},
          {name: "wasm", conclusion: "skipped"},
          {name: "translations (ubuntu-24.04)", conclusion: "success"},
          {name: "translations (macos-15)", conclusion: "success"}
        ]
      }
    ]' > "$tmp/i2_docs_skip.json"
    serve "$tmp/i2_docs_skip.json"
    run_script collect tett23/shem > "$tmp/i2_docs_skip_out.json"
    jq -e '.run_id == 206 and .skipped >= 1 and (.skipped_jobs | index("wasm") != null)' "$tmp/i2_docs_skip_out.json" > /dev/null

    # 5) Missing summary line when job conclusion is success.
    jq -n --arg ru "$rust_u" --arg ro "$rust_o" '[{
      id: 207,
      created_at: "2026-12-17T16:06:00Z",
      conclusion: "success",
      jobs: [
        {name: "classify", conclusion: "success"},
        {name: "rust (ubuntu-24.04)", conclusion: "success", log: $ru},
        {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $ro},
        {name: "rust (macos-15)", conclusion: "success", log: $ro},
        {name: "wasm", conclusion: "success", log: "no summary here\n"}
      ]
    }]' > "$tmp/i2_missing_summary.json"
    run_script evaluate "$tmp/i2_missing_summary.json" > "$tmp/i2_missing_summary_out.json"
    jq -e '.skipped == 1 and (.missing_summary_jobs | index("wasm") != null)' "$tmp/i2_missing_summary_out.json" > /dev/null

    # 6) Latest code-change run failed before reaching test summary -> fall back to previous run.
    jq -n --arg ru "$rust_u" --arg ro "$rust_o" --arg w "$wasm0" '[
      {
        id: 208,
        created_at: "2026-12-17T16:08:00Z",
        conclusion: "failure",
        jobs: [
          {name: "classify", conclusion: "success"},
          {name: "rust (ubuntu-24.04)", conclusion: "failure", log: "clippy failed\n"},
          {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $ro},
          {name: "rust (macos-15)", conclusion: "success", log: $ro},
          {name: "wasm", conclusion: "success", log: $w}
        ]
      },
      {
        id: 209,
        created_at: "2026-12-17T16:07:00Z",
        conclusion: "success",
        jobs: [
          {name: "classify", conclusion: "success"},
          {name: "rust (ubuntu-24.04)", conclusion: "success", log: $ru},
          {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $ro},
          {name: "rust (macos-15)", conclusion: "success", log: $ro},
          {name: "wasm", conclusion: "success", log: $w}
        ]
      }
    ]' > "$tmp/i2_pretest_fail.json"
    run_script evaluate "$tmp/i2_pretest_fail.json" > "$tmp/i2_pretest_fail_out.json"
    jq -e '.run_id == 209 and .skipped == 0' "$tmp/i2_pretest_fail_out.json" > /dev/null
    run_script summary "$tmp/i2_pretest_fail_out.json" | grep -F "Target CI run: 209" > /dev/null
}

adr0135_i3_count_validates_json_and_errors_on_invalid_input() {
    jq -n '{skipped: 0}' > "$tmp/valid0.json"
    [ "$(run_script count "$tmp/valid0.json")" = 0 ]

    for bad_case in missing empty invalid_json empty_obj neg float str; do
        arg="$tmp/bad_$bad_case.json"
        case "$bad_case" in
            missing) arg="$tmp/does_not_exist.json" ;;
            empty) arg="" ;;
            invalid_json) printf '{bad' > "$arg" ;;
            empty_obj) printf '{}' > "$arg" ;;
            neg) printf '{"skipped": -1}' > "$arg" ;;
            float) printf '{"skipped": 1.5}' > "$arg" ;;
            str) printf '{"skipped": "0"}' > "$arg" ;;
        esac
        status=0
        run_script count "$arg" > "$tmp/out" 2> "$tmp/err" || status=$?
        [ "$status" -eq 1 ]
        [ ! -s "$tmp/out" ]
    done
    # Also test no argument to count.
    status=0
    run_script count > "$tmp/out" 2> "$tmp/err" || status=$?
    [ "$status" -eq 1 ]
    [ ! -s "$tmp/out" ]
}

adr0135_i4_collect_handles_logs_larger_than_arg_max() {
    # A job log of about 4 MB exceeds ARG_MAX, so collect must not pass the
    # logs to jq as a command-line argument.
    make_rust_log_zero > "$tmp/big_rust.log"
    i=0
    while [ "$i" -lt 16 ]; do
        cat "$tmp/big_rust.log" "$tmp/big_rust.log" > "$tmp/big_rust.tmp"
        mv "$tmp/big_rust.tmp" "$tmp/big_rust.log"
        [ "$(wc -c < "$tmp/big_rust.log")" -lt 4000000 ] || break
        i=$((i + 1))
    done
    make_wasm_log_zero > "$tmp/big_wasm.log"
    jq -n --rawfile r "$tmp/big_rust.log" --rawfile w "$tmp/big_wasm.log" '[{
      id: 105,
      created_at: "2026-12-17T16:00:00Z",
      conclusion: "success",
      jobs: [
        {name: "classify", conclusion: "success"},
        {name: "rust (ubuntu-24.04)", conclusion: "success", log: $r},
        {name: "rust (ubuntu-24.04-arm)", conclusion: "success", log: $r},
        {name: "rust (macos-15)", conclusion: "success", log: $r},
        {name: "wasm", conclusion: "success", log: $w}
      ]
    }]' > "$tmp/case_big.json"
    serve "$tmp/case_big.json"
    run_script collect tett23/shem > "$tmp/out_big.json"
    jq -e '.skipped == 0 and .rust_ignored == 0 and .rust_unexecuted == 0 and .deno_ignored == 0' "$tmp/out_big.json" > /dev/null
}

adr0135_a2_validate_budget_offline() {
    if [ -x /Users/tett23/dotfiles/bin/budget-check ]; then
        sh scripts/ci/validate-ci-budget.sh /Users/tett23/dotfiles/bin/budget-check
    fi
}

adr0135_i1_zero_skips_and_jpx_conformance_reexecuted
adr0135_i2_detects_unexecuted_rust_deno_and_skipped_jobs
adr0135_i3_count_validates_json_and_errors_on_invalid_input
adr0135_i4_collect_handles_logs_larger_than_arg_max
adr0135_a2_validate_budget_offline
printf '%s\n' 'CI test skips budget tests passed'
