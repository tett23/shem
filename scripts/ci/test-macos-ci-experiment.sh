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
