#!/bin/sh
# Exercise the experiment contract with two small mock libtest executables.
set -eu
harness=$(cd "$(dirname "$0")" && pwd -P)/macos-ci-experiment.sh
scratch=$(mktemp -d "${TMPDIR:-/tmp}/shem-ci-contract.XXXXXX")
trap 'rm -rf "$scratch"' EXIT HUP INT TERM
cd "$scratch"
export SHEM_EXPERIMENT_COMMIT=0108 GITHUB_RUN_ID=0 GITHUB_RUN_ATTEMPT=1 SHEM_EXPERIMENT_REPEAT=1
mkdir -p target/debug/deps mock commands
touch Cargo.toml Cargo.lock
for target in lib other; do
    cat > "target/debug/deps/$target" <<MOCK
#!/bin/sh
if [ "\${1:-}" = --list ]; then
    echo "$target/test: test"
else
    echo 'test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s'
fi
MOCK
    chmod +x "target/debug/deps/$target"
done
cp -p target/debug/deps/other target/debug/shem
cat > commands/cargo <<'MOCK'
#!/bin/sh
case " $* " in
    *' --no-run '*)
        root=$(pwd -P)
        jq -cn --arg root "$root" '{reason:"compiler-artifact",profile:{test:true},target:{kind:["lib"],name:"shem"},executable:($root+"/target/debug/deps/lib")}'
        jq -cn --arg root "$root" '{reason:"compiler-artifact",profile:{test:true},target:{kind:["test"],name:"cli"},executable:($root+"/target/debug/deps/other")}'
        ;;
    *' --doc '*)
        echo 'test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s'
        ;;
    *) exit 64 ;;
esac
MOCK
chmod +x commands/cargo
PATH="$scratch/commands:$PATH"
export PATH

sh "$harness" build bundle
sh "$harness" doc docs
sh "$harness" run bundle all all
sh "$harness" run bundle lib lib
sh "$harness" run bundle other other
sh "$harness" compare all/results.json,docs/results.json lib/results.json,other/results.json,docs/results.json
echo 'adr0108_i1_a2_ci_test_coverage passed'

if sh "$harness" compare all/results.json,docs/results.json lib/results.json,docs/results.json >/dev/null 2>&1; then
    echo 'lost one test target without failing' >&2
    exit 1
fi
if GITHUB_RUN_ATTEMPT=2 sh "$harness" verify bundle >/dev/null 2>&1; then
    echo 'foreign attempt accepted' >&2
    exit 1
fi
mv bundle/target/debug/deps/other saved-other
if sh "$harness" run bundle lib missing >/dev/null 2>&1; then
    echo 'missing artifact accepted by the other shard' >&2
    exit 1
fi
mv saved-other bundle/target/debug/deps/other
echo corrupt >> bundle/target/debug/deps/other
if sh "$harness" verify bundle >/dev/null 2>&1; then
    echo 'corrupt artifact accepted' >&2
    exit 1
fi
echo 'adr0108_i2_ci_missing_artifact passed'

# A cold split must run after its build even though the warm-only seed was skipped.
workflow=$(dirname "$harness")/../../.github/workflows/experiment-macos-ci-split.yml
if ! awk '
    /^  split-run:/ { split_run = 1; next }
    /^  [a-z]/ { split_run = 0 }
    split_run && /if:/ && /!cancelled\(\)/ &&
        /needs\.plan\.result == .success./ &&
        /needs\.split-build\.result == .success./ { ready = 1 }
    END { exit !ready }
' "$workflow"; then
    echo 'cold split-run lacks the explicit status check needed for a skipped seed' >&2
    exit 1
fi
echo 'adr0108_a2_cold_split_keeps_running_after_skipped_seed passed'

# All repeats restore the same completed seed from this run attempt.
sh "$harness" warm-save warm
mv target seed-target
if GITHUB_RUN_ATTEMPT=2 sh "$harness" warm-restore warm >/dev/null 2>&1; then
    echo 'restored a warm seed from a foreign attempt' >&2
    exit 1
fi
test ! -e target
SHEM_EXPERIMENT_REPEAT=2 sh "$harness" warm-restore warm
cmp target/debug/shem seed-target/debug/shem
mv target restored-target
mv warm/target.tar.gz saved-target.tar.gz
if sh "$harness" warm-restore warm >/dev/null 2>&1; then
    echo 'missing warm cache accepted' >&2
    exit 1
fi
test ! -e target
mv saved-target.tar.gz warm/target.tar.gz
echo 'adr0108_i2_warm_seed_requires_an_identical_artifact passed'
