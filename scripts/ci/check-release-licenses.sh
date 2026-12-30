#!/bin/sh
# Check before a release that the three archives and shem-licenses.tar.gz
# carry the same license documents (docs/adr/0148).
set -eu

if [ "$#" -ne 1 ]; then
  echo 'usage: check-release-licenses.sh <directory of the archives>' >&2
  exit 64
fi
dist=$1

fail() {
  printf 'check-release-licenses: %s\n' "$*" >&2
  exit 1
}

work=$(mktemp -d "${TMPDIR:-/tmp}/shem-release-licenses.XXXXXX")
trap 'rm -rf "$work"' EXIT

[ -f "$dist/shem-licenses.tar.gz" ] || fail 'shem-licenses.tar.gz is missing'
mkdir "$work/licenses"
tar -xzf "$dist/shem-licenses.tar.gz" -C "$work/licenses"
expected=$work/licenses/shem-licenses
documents='LICENSE LICENSE-Adobe-CMaps.md LICENSE-Adobe-AGL.md NOTICE THIRD_PARTY_LICENSES'
for path in $documents THIRD_PARTY_LICENSES/musl/COPYRIGHT \
  THIRD_PARTY_LICENSES/rust/COPYRIGHT-library.html THIRD_PARTY_LICENSES/fonts; do
  [ -e "$expected/$path" ] || fail "shem-licenses.tar.gz has no $path"
done

archives=0
for archive in "$dist"/shem-v*.tar.gz; do
  [ -f "$archive" ] || continue
  archives=$((archives + 1))
  name=$(basename "$archive" .tar.gz)
  mkdir "$work/$archives"
  tar -xzf "$archive" -C "$work/$archives"
  for path in $documents; do
    [ -e "$work/$archives/$name/$path" ] || fail "$name.tar.gz has no $path"
    diff -r "$expected/$path" "$work/$archives/$name/$path" >&2 ||
      fail "$path of $name.tar.gz differs from that of shem-licenses.tar.gz"
  done
done
[ "$archives" -eq 3 ] || fail "$archives archives instead of 3"
