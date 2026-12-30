#!/bin/sh
# Collect the licenses of the fonts and libraries in the binaries for the
# release archives (docs/adr/0148). The output directory becomes
# THIRD_PARTY_LICENSES/. A missing document stops with exit code 1, before
# the output directory is made.
set -eu

if [ "$#" -ne 1 ]; then
  echo 'usage: release-licenses.sh <output directory>' >&2
  exit 64
fi
out=$1
root=$(cd "$(dirname "$0")/.." && pwd)

fail() {
  printf 'release-licenses: %s\n' "$*" >&2
  exit 1
}

if [ -e "$out" ] || [ -L "$out" ]; then
  fail "$out already exists"
fi

# The directories of fonts, relative to the repository
fonts=$(cd "$root" &&
  find fonts -type f \( -iname '*.ttf' -o -iname '*.ttc' -o -iname '*.otf' -o -iname '*.otc' \) |
  sed 's|/[^/]*$||' | sort -u)
[ -n "$fonts" ] || fail 'fonts has no font'
printf '%s\n' "$fonts" | {
  missing=0
  while IFS= read -r dir; do
    if [ ! -s "$root/$dir/LICENSE" ]; then
      printf 'release-licenses: %s has fonts but no LICENSE\n' "$dir" >&2
      missing=1
    fi
  done
  exit "$missing"
} || exit 1

# A crate needs its license collected here too.
[ -s "$root/Cargo.lock" ] || fail 'Cargo.lock is missing'
crates=$(sed -n 's/^name = "\(.*\)"$/\1/p' "$root/Cargo.lock" | grep -vx shem | tr '\n' ' ' || true)
[ -z "$crates" ] || fail "no license is collected for the packages of Cargo.lock: $crates"

for file in COPYRIGHT VERSION SOURCE; do
  [ -s "$root/licenses/musl/$file" ] || fail "licenses/musl/$file is missing"
done

sysroot=$(cd "$root" && rustc --print sysroot)
library=$sysroot/share/doc/rust/COPYRIGHT-library.html
[ -s "$library" ] || fail "$library is missing"

# The version of musl can be read only where the target is installed.
libc=$sysroot/lib/rustlib/x86_64-unknown-linux-musl/lib/self-contained/libc.a
if [ -e "$libc" ]; then
  expected=$(cat "$root/licenses/musl/VERSION")
  actual=$(LC_ALL=C grep -aoE '1\.[0-9]+\.[0-9]+' "$libc" | sort -u | tr '\n' ' ')
  if [ "$actual" != "$expected " ]; then
    fail "licenses/musl is for musl $expected, but the toolchain links musl ${actual:-of an unknown version}"
  fi
else
  echo 'release-licenses: x86_64-unknown-linux-musl is not installed, so the version of musl is not checked' >&2
fi

mkdir -p "$out/musl" "$out/rust"
printf '%s\n' "$fonts" | while IFS= read -r dir; do
  mkdir -p "$out/$dir"
  cp "$root/$dir/LICENSE" "$out/$dir/LICENSE"
done
cp "$root/licenses/musl/COPYRIGHT" "$out/musl/COPYRIGHT"
cp "$library" "$out/rust/COPYRIGHT-library.html"
