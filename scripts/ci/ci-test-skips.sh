#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."

usage() {
    printf '%s\n' "Usage: scripts/ci/ci-test-skips.sh {collect OWNER/REPOSITORY|evaluate FILE|count FILE|summary FILE}"
}

api() {
    if [ -n "${GH_TOKEN:-}" ]; then
        curl -fsSL -H 'Accept: application/vnd.github+json' \
            -H "Authorization: Bearer $GH_TOKEN" "$1"
    else
        curl -fsSL -H 'Accept: application/vnd.github+json' "$1"
    fi
}

# Parse a Rust job log and print:
#   SUMMARY_LINES <n>
#   SUMMARY_IGNORED <n>
#   JOB_IGNORED_LINES <n>
#   I <target>\t<test_name>
#   R <target>\t<test_name>
parse_rust_log() {
    tr -d '\r' | awk '
    BEGIN {
        esc = sprintf("%c", 27)
        in_reexec = 0
        target = "unknown"
        summary_lines = 0
        summary_ignored = 0
        job_ignored_lines = 0
    }
    {
        gsub(esc "\\[[0-9;?]*[A-Za-z]", "")
        sub(/^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9](\.[0-9]+)?Z /, "")
    }
    /^##\[group\]/ {
        if ($0 ~ /--ignored/ || $0 ~ /--include-ignored/) {
            in_reexec = 1
        } else {
            in_reexec = 0
        }
        next
    }
    /^[[:space:]]*Running / {
        t = $0
        sub(/^[[:space:]]*Running /, "", t)
        sub(/ \([^)]+\)[[:space:]]*$/, "", t)
        sub(/[[:space:]]+$/, "", t)
        target = t
        next
    }
    /^[[:space:]]*Doc-tests / {
        t = $0
        sub(/^[[:space:]]+/, "", t)
        sub(/[[:space:]]+$/, "", t)
        target = t
        next
    }
    /^test result: / {
        summary_lines++
        n = split($0, parts, ";")
        for (i = 1; i <= n; i++) {
            if (parts[i] ~ /[0-9]+ ignored/) {
                v = parts[i]
                sub(/ ignored.*/, "", v)
                gsub(/[^0-9]/, "", v)
                summary_ignored += v + 0
            }
        }
        next
    }
    /^test .* \.\.\. ignored(, .*)?$/ {
        if (!in_reexec) {
            name = $0
            sub(/^test /, "", name)
            sub(/ \.\.\. ignored(, .*)?$/, "", name)
            job_ignored_lines++
            key = target "\t" name
            if (!(key in seen_i)) {
                seen_i[key] = 1
                i_list[++i_count] = key
            }
        }
        next
    }
    /^test .* \.\.\. ok$/ {
        if (in_reexec) {
            name = $0
            sub(/^test /, "", name)
            sub(/ \.\.\. ok$/, "", name)
            key = target "\t" name
            if (!(key in seen_r)) {
                seen_r[key] = 1
                r_list[++r_count] = key
            }
        }
        next
    }
    END {
        printf "SUMMARY_LINES\t%d\n", summary_lines
        printf "SUMMARY_IGNORED\t%d\n", summary_ignored
        printf "JOB_IGNORED_LINES\t%d\n", job_ignored_lines
        for (k = 1; k <= i_count; k++) {
            printf "I\t%s\n", i_list[k]
        }
        for (k = 1; k <= r_count; k++) {
            printf "R\t%s\n", r_list[k]
        }
    }'
}

# Parse a Deno (wasm) job log and print:
#   SUMMARY_LINES <n>
#   DENO_IGNORED <n>
parse_deno_log() {
    tr -d '\r' | awk '
    BEGIN {
        esc = sprintf("%c", 27)
        summary_lines = 0
        deno_ignored = 0
    }
    {
        gsub(esc "\\[[0-9;?]*[A-Za-z]", "")
        sub(/^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9](\.[0-9]+)?Z /, "")
    }
    /^(ok|FAILED) \| / {
        summary_lines++
        n = split($0, parts, "|")
        for (i = 1; i <= n; i++) {
            p = parts[i]
            if (p ~ /[0-9]+ ignored \([0-9]+ steps?\)/) {
                v1 = p
                sub(/ ignored.*/, "", v1)
                gsub(/[^0-9]/, "", v1)
                v2 = p
                sub(/.*ignored \(/, "", v2)
                sub(/ steps?\).*/, "", v2)
                gsub(/[^0-9]/, "", v2)
                deno_ignored += (v1 + 0) + (v2 + 0)
            } else if (p ~ /[0-9]+ ignored/) {
                v1 = p
                sub(/ ignored.*/, "", v1)
                gsub(/[^0-9]/, "", v1)
                deno_ignored += (v1 + 0)
            }
            if (p ~ /[0-9]+ skipped/) {
                vs = p
                sub(/ skipped.*/, "", vs)
                gsub(/[^0-9]/, "", vs)
                deno_ignored += (vs + 0)
            }
        }
    }
    END {
        printf "SUMMARY_LINES\t%d\n", summary_lines
        printf "DENO_IGNORED\t%d\n", deno_ignored
    }'
}

is_docs_only_run() {
    jobs_json=$1
    printf '%s' "$jobs_json" | jq -e '
        . as $jobs
        | ([$jobs[] | select(.name == "classify") | .conclusion] == ["success"])
        and (
            ["rust (ubuntu-24.04)", "rust (ubuntu-24.04-arm)", "rust (macos-15)",
             "png", "wasm", "translations (ubuntu-24.04)", "translations (macos-15)"] as $non_docs
            | all($non_docs[]; . as $n | ([$jobs[] | select(.name == $n) | .conclusion] == ["skipped"]))
        )
    ' > /dev/null 2>&1
}

# Evaluate a single run (with jobs and logs in $run_json).
# Prints the result JSON on stdout and returns 0 if this run is selected.
# Returns 10 if this run should be skipped because a non-skipped required test job
# failed before reaching any test summary.
evaluate_single_run() {
    run_json=$1
    work=$2

    run_id=$(printf '%s' "$run_json" | jq -r '.id')
    created_at=$(printf '%s' "$run_json" | jq -r '.created_at')

    : > "$work/all_i"
    : > "$work/all_r"
    : > "$work/jobs_summary"
    : > "$work/skipped_jobs"
    : > "$work/missing_summary_jobs"

    rust_excess=0
    deno_ignored_total=0
    has_pretest_failure=0

    for job_name in "rust (ubuntu-24.04)" "rust (ubuntu-24.04-arm)" "rust (macos-15)" "wasm"; do
        job_obj=$(printf '%s' "$run_json" | jq -c --arg n "$job_name" '[.jobs[] | select(.name == $n)] | first // empty')
        if [ -z "$job_obj" ]; then
            conclusion="skipped"
            log_text=""
        else
            conclusion=$(printf '%s' "$job_obj" | jq -r '.conclusion // "skipped"')
            log_text=$(printf '%s' "$job_obj" | jq -r '.log // ""')
        fi

        if [ "$conclusion" = "skipped" ]; then
            printf '%s\n' "$job_name" >> "$work/skipped_jobs"
            jq -n --arg name "$job_name" --arg conclusion "$conclusion" \
                '{name: $name, conclusion: $conclusion, ignored: 0, reexecuted: 0, deno_ignored: 0, summary_lines: 0}' \
                >> "$work/jobs_summary"
            continue
        fi

        if [ "$job_name" = "wasm" ]; then
            printf '%s' "$log_text" | parse_deno_log > "$work/parsed"
            summary_lines=$(awk -F '\t' '$1 == "SUMMARY_LINES" {print $2}' "$work/parsed")
            job_deno=$(awk -F '\t' '$1 == "DENO_IGNORED" {print $2}' "$work/parsed")
            deno_ignored_total=$((deno_ignored_total + job_deno))
            if [ "$conclusion" != "success" ] && [ "$summary_lines" -eq 0 ]; then
                has_pretest_failure=1
            fi
            if [ "$conclusion" = "success" ] && [ "$summary_lines" -eq 0 ]; then
                printf '%s\n' "$job_name" >> "$work/missing_summary_jobs"
            fi
            jq -n --arg name "$job_name" --arg conclusion "$conclusion" \
                --argjson deno "$job_deno" --argjson sl "$summary_lines" \
                '{name: $name, conclusion: $conclusion, ignored: 0, reexecuted: 0, deno_ignored: $deno, summary_lines: $sl}' \
                >> "$work/jobs_summary"
        else
            printf '%s' "$log_text" | parse_rust_log > "$work/parsed"
            summary_lines=$(awk -F '\t' '$1 == "SUMMARY_LINES" {print $2}' "$work/parsed")
            summary_ignored=$(awk -F '\t' '$1 == "SUMMARY_IGNORED" {print $2}' "$work/parsed")
            job_ignored_lines=$(awk -F '\t' '$1 == "JOB_IGNORED_LINES" {print $2}' "$work/parsed")
            awk -F '\t' '$1 == "I" {print $2 "\t" $3}' "$work/parsed" > "$work/job_i"
            awk -F '\t' '$1 == "R" {print $2 "\t" $3}' "$work/parsed" > "$work/job_r"
            cat "$work/job_i" >> "$work/all_i"
            cat "$work/job_r" >> "$work/all_r"
            job_i_cnt=$(wc -l < "$work/job_i" | tr -d ' ')
            job_r_cnt=$(wc -l < "$work/job_r" | tr -d ' ')
            if [ "$summary_ignored" -gt "$job_ignored_lines" ]; then
                rust_excess=$((rust_excess + summary_ignored - job_ignored_lines))
            fi
            if [ "$conclusion" != "success" ] && [ "$summary_lines" -eq 0 ]; then
                has_pretest_failure=1
            fi
            if [ "$conclusion" = "success" ] && [ "$summary_lines" -eq 0 ]; then
                printf '%s\n' "$job_name" >> "$work/missing_summary_jobs"
            fi
            jq -n --arg name "$job_name" --arg conclusion "$conclusion" \
                --argjson ign "$job_i_cnt" --argjson re "$job_r_cnt" --argjson sl "$summary_lines" \
                '{name: $name, conclusion: $conclusion, ignored: $ign, reexecuted: $re, deno_ignored: 0, summary_lines: $sl}' \
                >> "$work/jobs_summary"
        fi
    done

    # If no required test job was skipped, but at least one failed before reaching
    # a test summary, fall back to an earlier code-change run.
    if [ ! -s "$work/skipped_jobs" ] && [ "$has_pretest_failure" -eq 1 ]; then
        return 10
    fi

    sort -u "$work/all_i" > "$work/uniq_i"
    sort -u "$work/all_r" > "$work/uniq_r"
    unique_i=$(wc -l < "$work/uniq_i" | tr -d ' ')
    reexecuted=$(comm -12 "$work/uniq_i" "$work/uniq_r" | wc -l | tr -d ' ')
    unexecuted_unique=$(comm -23 "$work/uniq_i" "$work/uniq_r" | wc -l | tr -d ' ')

    rust_ignored=$((unique_i + rust_excess))
    rust_reexecuted=$reexecuted
    rust_unexecuted=$((unexecuted_unique + rust_excess))
    skipped_jobs_cnt=$(wc -l < "$work/skipped_jobs" | tr -d ' ')
    missing_summary_cnt=$(wc -l < "$work/missing_summary_jobs" | tr -d ' ')
    skipped=$((rust_unexecuted + deno_ignored_total + skipped_jobs_cnt + missing_summary_cnt))

    skipped_jobs_json=$(jq -R . "$work/skipped_jobs" | jq -s .)
    missing_jobs_json=$(jq -R . "$work/missing_summary_jobs" | jq -s .)
    jobs_json=$(jq -s . "$work/jobs_summary")

    jq -n \
        --argjson skipped "$skipped" \
        --argjson run_id "$run_id" \
        --arg created_at "$created_at" \
        --argjson rust_ignored "$rust_ignored" \
        --argjson rust_reexecuted "$rust_reexecuted" \
        --argjson rust_unexecuted "$rust_unexecuted" \
        --argjson deno_ignored "$deno_ignored_total" \
        --argjson skipped_jobs "$skipped_jobs_json" \
        --argjson missing_summary_jobs "$missing_jobs_json" \
        --argjson jobs "$jobs_json" \
        '{
            skipped: $skipped,
            run_id: $run_id,
            created_at: $created_at,
            rust_ignored: $rust_ignored,
            rust_reexecuted: $rust_reexecuted,
            rust_unexecuted: $rust_unexecuted,
            deno_ignored: $deno_ignored,
            skipped_jobs: $skipped_jobs,
            missing_summary_jobs: $missing_summary_jobs,
            jobs: $jobs
        }'
}

evaluate_file() {
    input_file=$1
    if [ ! -f "$input_file" ]; then
        printf 'Input file not found: %s\n' "$input_file" >&2
        return 1
    fi
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-skips-eval.XXXXXX")
    trap 'rm -rf "$tmp"' EXIT HUP INT TERM

    jq -c '.[]' "$input_file" > "$tmp/runs"
    while IFS= read -r run_json; do
        conclusion=$(printf '%s' "$run_json" | jq -r '.conclusion // ""')
        [ "$conclusion" != "cancelled" ] || continue
        jobs_only=$(printf '%s' "$run_json" | jq -c '.jobs')
        if is_docs_only_run "$jobs_only"; then
            continue
        fi
        mkdir -p "$tmp/eval"
        rc=0
        evaluate_single_run "$run_json" "$tmp/eval" > "$tmp/out.json" || rc=$?
        rm -rf "$tmp/eval"
        if [ "$rc" -eq 0 ]; then
            cat "$tmp/out.json"
            return 0
        fi
    done < "$tmp/runs"

    printf 'No eligible code-change CI run found.\n' >&2
    return 1
}

collect() {
    repo=$1
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-skips-collect.XXXXXX")
    trap 'rm -rf "$tmp"' EXIT HUP INT TERM

    page=1
    while :; do
        api "https://api.github.com/repos/$repo/actions/workflows/ci.yml/runs?event=pull_request&status=completed&per_page=25&page=$page" \
            > "$tmp/page.json"
        jq -r '.workflow_runs[] | [.id, .created_at, (.run_attempt // 1), .conclusion] | @tsv' \
            "$tmp/page.json" > "$tmp/runs"

        while IFS="$(printf '\t')" read -r run_id created_at _attempt conclusion; do
            [ "$conclusion" != "cancelled" ] || continue
            api "https://api.github.com/repos/$repo/actions/runs/$run_id/jobs?per_page=100" \
                > "$tmp/jobs.json"
            jobs_only=$(jq -c '.jobs' "$tmp/jobs.json")
            if is_docs_only_run "$jobs_only"; then
                continue
            fi

            # Build run JSON with logs for non-skipped required test jobs.
            : > "$tmp/enriched_jobs"
            for job_name in "rust (ubuntu-24.04)" "rust (ubuntu-24.04-arm)" "rust (macos-15)" "wasm"; do
                job_meta=$(jq -c --arg n "$job_name" '[.jobs[] | select(.name == $n)] | first // empty' "$tmp/jobs.json")
                if [ -z "$job_meta" ]; then
                    continue
                fi
                j_id=$(printf '%s' "$job_meta" | jq -r '.id')
                j_conc=$(printf '%s' "$job_meta" | jq -r '.conclusion // "skipped"')
                if [ "$j_conc" = "skipped" ]; then
                    printf '%s' "$job_meta" | jq -c '{name, conclusion, log: ""}' >> "$tmp/enriched_jobs"
                else
                    api "https://api.github.com/repos/$repo/actions/jobs/$j_id/logs" > "$tmp/job_log.txt"
                    jq -Rs --arg name "$job_name" --arg conclusion "$j_conc" \
                        '{name: $name, conclusion: $conclusion, log: .}' "$tmp/job_log.txt" >> "$tmp/enriched_jobs"
                fi
            done
            run_json=$(jq -n --argjson id "$run_id" --arg created_at "$created_at" --arg conclusion "$conclusion" \
                --argjson jobs "$(jq -s . "$tmp/enriched_jobs")" \
                '{id: $id, created_at: $created_at, conclusion: $conclusion, jobs: $jobs}')

            mkdir -p "$tmp/eval"
            rc=0
            evaluate_single_run "$run_json" "$tmp/eval" > "$tmp/out.json" || rc=$?
            rm -rf "$tmp/eval"
            if [ "$rc" -eq 0 ]; then
                cat "$tmp/out.json"
                return 0
            fi
        done < "$tmp/runs"

        if jq -e '.workflow_runs | length < 25' "$tmp/page.json" > /dev/null; then
            printf 'No eligible code-change CI run found.\n' >&2
            return 1
        fi
        page=$((page + 1))
    done
}

count() {
    file=${1:-}
    if [ -z "$file" ]; then
        printf 'Missing skips JSON file path.\n' >&2
        return 1
    fi
    if [ ! -f "$file" ]; then
        printf 'Skips JSON file not found: %s\n' "$file" >&2
        return 1
    fi
    if ! val=$(jq -er '
        if (type == "object")
           and (.skipped | type == "number")
           and (.skipped >= 0)
           and ((.skipped | floor) == .skipped)
        then .skipped
        else error("invalid")
        end
    ' "$file" 2>/dev/null); then
        printf 'Invalid .skipped value in %s\n' "$file" >&2
        return 1
    fi
    case "$val" in
        *[!0-9]*)
            printf 'Non-integer .skipped value in %s: %s\n' "$file" "$val" >&2
            return 1
            ;;
    esac
    printf '%s\n' "$val"
}

summary() {
    file=$1
    if [ ! -f "$file" ]; then
        printf 'Skips JSON file not found: %s\n' "$file" >&2
        return 1
    fi
    jq -r '
      "Target CI run: \(.run_id) (\(.created_at)). Skipped tests: \(.skipped) (Rust unexecuted: \(.rust_unexecuted), Deno ignored: \(.deno_ignored), skipped jobs: \(.skipped_jobs | length), missing summary jobs: \(.missing_summary_jobs | length)).",
      "",
      "| Job | Conclusion | Ignored | Reexecuted | Deno ignored | Summary lines |",
      "| --- | --- | ---: | ---: | ---: | ---: |",
      (.jobs[] | "| \(.name) | \(.conclusion) | \(.ignored) | \(.reexecuted) | \(.deno_ignored) | \(.summary_lines) |")
    ' "$file"
}

case "${1:-}" in
    --help|-h)
        usage
        exit 0
        ;;
    collect)
        if [ -z "${2:-}" ]; then
            usage >&2
            exit 2
        fi
        collect "$2"
        ;;
    evaluate)
        if [ -z "${2:-}" ]; then
            usage >&2
            exit 2
        fi
        evaluate_file "$2"
        ;;
    count)
        count "${2:-}"
        ;;
    summary)
        if [ -z "${2:-}" ]; then
            usage >&2
            exit 2
        fi
        summary "$2"
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
