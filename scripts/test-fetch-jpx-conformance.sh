#!/bin/sh
# Tests of scripts/fetch-jpx-conformance.sh (docs/adr/0082, I1 and I2).
# The cases fetch from a file:// directory, so they use no network.
set -u

script=$(cd "$(dirname "$0")" && pwd)/fetch-jpx-conformance.sh
work=$(mktemp -d "${TMPDIR:-/tmp}/shem-fetch-jpx.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM
failures=0
cases=0

fail() {
  echo "FAIL: $1"
  failures=$((failures + 1))
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  else
    shasum -a 256 "$1" | cut -d ' ' -f 1
  fi
}

# The source: three files under two directories, as in openjpeg-data.
source=$work/source
mkdir -p "$source/input/conformance" "$source/baseline/conformance"
printf 'codestream one\n' > "$source/input/conformance/a.j2k"
printf 'codestream two\n' > "$source/input/conformance/b.j2k"
printf 'reference\n' > "$source/baseline/conformance/c.pgx"
list=$work/list.sha256
: > "$list"
for path in input/conformance/a.j2k input/conformance/b.j2k baseline/conformance/c.pgx; do
  printf '%s  %s\n' "$(sha256 "$source/$path")" "$path" >> "$list"
done
# A copy of the source, to restore the files the cases remove.
cp -R "$source" "$work/original"

dir=$work/fetched
run() {
  SHEM_JPX_CONFORMANCE_BASE="file://$source" \
    SHEM_JPX_CONFORMANCE_LIST=$1 \
    SHEM_JPX_CONFORMANCE_DIR=$dir \
    sh "$script" > "$work/out" 2>&1
}

# Every file of the list is in the directory, with the hash of the list.
all_match() {
  while read -r hash path; do
    name=${path##*/}
    [ -f "$dir/$name" ] || return 1
    [ "$(sha256 "$dir/$name")" = "$hash" ] || return 1
  done < "$list"
}

# I1: an empty directory gets every file of the list.
cases=$((cases + 1))
if ! run "$list"; then
  fail "empty directory: the script failed: $(cat "$work/out")"
elif ! all_match; then
  fail "empty directory: a file is missing or differs"
fi

# I1: with every file present, nothing is fetched (the source is empty).
cases=$((cases + 1))
rm -rf "$source"
mkdir -p "$source"
if ! run "$list"; then
  fail "complete directory: the script fetched again: $(cat "$work/out")"
elif ! all_match; then
  fail "complete directory: a file is missing or differs"
fi

# I1: a file changed by one byte is fetched again, and only it (the
# source has only that file).
cases=$((cases + 1))
mkdir -p "$source/input/conformance"
cp "$work/original/input/conformance/b.j2k" "$source/input/conformance/b.j2k"
printf 'codestream tw0\n' > "$dir/b.j2k"
if ! run "$list"; then
  fail "changed file: the script failed: $(cat "$work/out")"
elif ! all_match; then
  fail "changed file: a file is missing or differs"
fi

# I2: a list whose hash differs from the fetched file removes the file
# and fails, naming the file and both hashes.
cases=$((cases + 1))
rm -rf "$source" "$dir"
cp -R "$work/original" "$source"
bad=$work/bad.sha256
wrong=0000000000000000000000000000000000000000000000000000000000000000
sed "2s/^[0-9a-f]*/$wrong/" "$list" > "$bad"
actual=$(sha256 "$source/input/conformance/b.j2k")
if run "$bad"; then
  fail "wrong hash: the script succeeded"
elif [ -e "$dir/b.j2k" ]; then
  fail "wrong hash: the file was kept"
elif ! grep -q "b.j2k" "$work/out" || ! grep -q "$wrong" "$work/out" ||
  ! grep -q "$actual" "$work/out"; then
  fail "wrong hash: the message lacks the name or a hash: $(cat "$work/out")"
fi

echo "$cases cases, $failures failures"
[ "$failures" -eq 0 ]
