#!/bin/sh
# ADR 0108. Run from the fixed physical Cargo work directory, with a sibling bundle/report path.
set -eu
export LC_ALL=C
export CARGO_PROFILE_TEST_DEBUG=0
unset CARGO_TARGET_DIR

usage() {
    echo 'usage: macos-ci-experiment.sh {build|verify|run|doc|compare|warm-save|warm-restore} PATH [all|lib|other|REPORT ...]' >&2
    exit 64
}

[ "$#" -ge 2 ] || usage
mode=$1
directory=$2
shift 2

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

# Use a portable inventory with Cargo's actual outputs instead of globbing
# stale test binaries out of a restored cache.
stage_executable() {
    ln "$1" "$2" 2>/dev/null || cp -p "$1" "$2"
}

build() {
    mkdir -p "$directory/target/debug"
    units="$directory/cargo.jsonl"
    time cargo test --locked --no-run --message-format=json > "$units"
    jq -s -e --arg root "$(pwd -P)/" '
      [ .[] | select(.reason == "compiler-artifact" and .profile.test and .executable != null)
        | .target.kind[0] as $kind
        | { id: ($kind + ":" + .target.name), kind: (if $kind == "lib" then "lib" else "other" end),
            path: (.executable | ltrimstr($root)) } ]
      | sort_by(.id)
      | if ([.[]|select(.kind=="lib")]|length) == 1
        and (map(.id)|unique|length) == length and length > 1
        and all(.[]; .path|test("^target/debug(/[A-Za-z0-9_-]+)+$"))
        then . else error("incomplete, duplicate, or unexpected Cargo test targets") end
    ' "$units" > "$directory/targets.json"
    rm "$units"
    jq -r '.[].path' "$directory/targets.json" | while IFS= read -r executable; do
        mkdir -p "$directory/${executable%/*}"
        stage_executable "$executable" "$directory/$executable"
    done
    stage_executable target/debug/shem "$directory/target/debug/shem"
    fingerprint_fixtures > "$directory/fixtures.sha256"
    identity > "$directory/identity.json"
    (
        cd "$directory"
        jq -r '.[].path' targets.json | while IFS= read -r executable; do
            shasum -a 256 "$executable"
        done
        shasum -a 256 target/debug/shem targets.json fixtures.sha256 identity.json
    ) > "$directory/payload.sha256"
}

identity() {
    jq -n -S --arg root "$(pwd -P)" --arg commit "${SHEM_EXPERIMENT_COMMIT:?}" \
        --arg attempt "${GITHUB_RUN_ID:-local}:${GITHUB_RUN_ATTEMPT:-1}:${SHEM_EXPERIMENT_REPEAT:-1}" \
        --arg rust "$(rustc -vV)" --arg arch "$(uname -m)" \
        --arg image "${ImageVersion:-local}" --arg os "$(sw_vers -buildVersion 2>/dev/null || uname -sr)" \
        '{root:$root,commit:$commit,attempt:$attempt,rust:$rust,arch:$arch,image:$image,os:$os}'
}

# The seed is shared by every repeat, but stays bound to one run attempt.
warm_identity() (
    SHEM_EXPERIMENT_REPEAT=shared identity
)

warm_save() {
    mkdir -p "$directory"
    warm_identity > "$directory/identity.json"
    time tar -czf "$directory/target.tar.gz" target
}

warm_restore() {
    [ -s "$directory/target.tar.gz" ] || fail 'missing warm Cargo archive'
    warm_identity | cmp -s - "$directory/identity.json" || fail 'warm archive commit, ABI, or checkout path differs'
    [ ! -e target ] && [ ! -L target ] || fail 'warm restore requires an empty target location'
    time tar -xzf "$directory/target.tar.gz"
}

fingerprint_fixtures() {
    {
        printf '%s\n' Cargo.toml Cargo.lock
        for fixture_dir in tests/fixtures tests/golden fuzz/seeds docs/research/fixtures; do
            if [ -d "$fixture_dir" ]; then
                find "$fixture_dir" -type f -print
            fi
        done
    } | sort | while IFS= read -r fixture; do
        shasum -a 256 "$fixture"
    done
}

listed_checksum() {
    awk -v asset="$1" '$2 == asset { count++ } END { exit count != 1 }' "$directory/payload.sha256"
}

verify() {
    [ -s "$directory/payload.sha256" ] || fail 'missing artifact checksums'
    (cd "$directory" && shasum -a 256 -c payload.sha256 >/dev/null)
    identity | cmp -s - "$directory/identity.json" || fail 'artifact commit, ABI, or checkout path differs'
    fingerprint_fixtures | cmp -s - "$directory/fixtures.sha256" || fail 'fixture paths or contents differ'
    jq -e '
      type=="array" and length > 1 and ([.[]|select(.kind=="lib")]|length) == 1
      and (map(.id)|unique|length) == length
      and all(.[]; (.kind=="lib" or .kind=="other") and (.path|test("^target/debug(/[A-Za-z0-9_-]+)+$")))
    ' "$directory/targets.json" >/dev/null
    jq -r '.[].path' "$directory/targets.json" | while IFS= read -r executable; do
        [ -x "$directory/$executable" ] || fail "missing executable $executable"
        listed_checksum "$executable" || fail "missing checksum for $executable"
    done
    [ -x "$directory/target/debug/shem" ] || fail 'missing CLI for CARGO_BIN_EXE_shem'
    for asset in target/debug/shem targets.json fixtures.sha256 identity.json; do
        listed_checksum "$asset" || fail "missing checksum for $asset"
    done
}

result() {
    key=$1
    inventory=$2
    logfile=$3
    fingerprint=$(shasum -a 256 "$inventory" | awk '{print $1}')
    counts=$(awk '
      /^test result:/ { runs++; p+=$4; f+=$6; i+=$8; filter+=$12 }
      END {
        if (runs != 1 || filter != 0 || f != 0) exit 1
        printf "%d %d %d\n",p,f,i
      }
    ' "$logfile") || fail "missing or unsuccessful test summary: $key"
    set -- $counts
    jq -cn --arg id "$key" --arg names "$fingerprint" --arg profile "$report_identity" --argjson passed "$1" \
        --argjson failed "$2" --argjson ignored "$3" \
        '{id:$id,names:$names,profile:$profile,passed:$passed,failed:$failed,ignored:$ignored}'
}

run_targets() {
    scope=$1
    result_dir=$2
    printf '%s\n' "Verify artifact for $scope"
    time verify
    report_identity=$(shasum -a 256 "$directory/identity.json" | awk '{print $1}')
    # CARGO_BIN_EXE_shem is compiled in as target/debug/shem under the same root.
    mkdir -p target/debug
    if ! cmp -s "$directory/target/debug/shem" target/debug/shem; then
        cp -p "$directory/target/debug/shem" target/debug/shem
    fi
    mkdir -p "$result_dir"
    jq -e -r --arg scope "$scope" '
      [.[] | select($scope=="all" or .kind==$scope)] | if length==0 then error("empty test scope") else .[] | [.id,.path] | @tsv end
    ' "$directory/targets.json" > "$result_dir/targets.tsv"
    tab=$(printf '\t')
    while IFS="$tab" read -r name executable; do
        label=$(printf '%s' "$name" | tr : _)
        "$directory/$executable" --list --format terse | sed -n 's/: test$//p' | sort > "$result_dir/$label.list"
        printf '%s\n' "Run $name"
        time "$directory/$executable" > "$result_dir/$label.log" 2>&1 || {
            cat "$result_dir/$label.log" >&2
            fail "test harness failed: $name"
        }
        result "$name" "$result_dir/$label.list" "$result_dir/$label.log" > "$result_dir/$label.json"
    done < "$result_dir/targets.tsv"
    jq -s 'sort_by(.id)' "$result_dir"/*.json > "$result_dir/results.json.tmp"
    mv "$result_dir/results.json.tmp" "$result_dir/results.json"
}

run_doctests() {
    mkdir -p "$directory"
    report_identity=$(identity | shasum -a 256 | awk '{print $1}')
    time cargo test --locked --doc > "$directory/doctest.log" 2>&1 || {
        cat "$directory/doctest.log" >&2
        fail 'doctest failed'
    }
    awk '/^test / && !/^test result:/ { sub(/ \.\.\. .*/, ""); print }' "$directory/doctest.log" |
        sort > "$directory/doctest.list"
    result doctest "$directory/doctest.list" "$directory/doctest.log" |
        jq -s . > "$directory/results.json"
}

compare() {
    baseline=$directory
    [ "$#" -gt 0 ] || usage
    # Argument groups are comma-separated reports (single file for one harness).
    compact() (
        IFS=,
        set -- $1
        jq -c -S -s -e 'add | sort_by(.id)
            | if length<2 or (map(.id)|unique|length)!=length
                or (map(.id)|index("doctest"))==null
                or any(.[]; .failed!=0 or (.profile|type)!="string") or (map(.profile)|unique|length)!=1
              then error("incomplete, duplicate or failing reports")
              else . end' "$@"
    )
    expected=$(compact "$baseline")
    for candidate in "$@"; do
        found=$(compact "$candidate")
        [ "$expected" = "$found" ] || fail "test inventory or results differ: $candidate"
    done
    printf '%s\n' "$expected" | jq '{targets:length, passed:map(.passed)|add, failed:map(.failed)|add, ignored:map(.ignored)|add}'
}

case "$mode" in
    build) [ "$#" -eq 0 ] || usage; build ;;
    verify) [ "$#" -eq 0 ] || usage; verify ;;
    run) [ "$#" -eq 2 ] || usage; run_targets "$1" "$2" ;;
    doc) [ "$#" -eq 0 ] || usage; run_doctests ;;
    warm-save) [ "$#" -eq 0 ] || usage; warm_save ;;
    warm-restore) [ "$#" -eq 0 ] || usage; warm_restore ;;
    compare) compare "$@" ;;
    *) usage ;;
esac
