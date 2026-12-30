#!/bin/sh
# Tests of release-licenses.sh and check-release-licenses.sh against small
# repositories, toolchains and archives made here (docs/adr/0148).
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/shem-test-licenses.XXXXXX")
trap 'rm -rf "$work"' EXIT
cases=0
failures=0

fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}

# Every case has a directory of its own.
new_case() {
  cases=$((cases + 1))
  dir=$work/$cases
  log=$dir/log
  mkdir "$dir"
}

# A repository, and a rustc that answers the toolchain made here
repository() {
  new_case
  repo=$dir/repo
  out=$dir/out
  library=$dir/sysroot/share/doc/rust/COPYRIGHT-library.html
  libc=$dir/sysroot/lib/rustlib/x86_64-unknown-linux-musl/lib/self-contained/libc.a
  mkdir -p "$repo/scripts" "$repo/licenses/musl" "$dir/bin" \
    "$(dirname "$library")" "$(dirname "$libc")"
  cp "$root/scripts/release-licenses.sh" "$repo/scripts/"
  for font in liberation noto noto-cjk; do
    mkdir -p "$repo/fonts/$font"
    printf 'font\n' > "$repo/fonts/$font/A.ttf"
    printf 'license of %s\n' "$font" > "$repo/fonts/$font/LICENSE"
  done
  printf '[[package]]\nname = "shem"\nversion = "0.1.0"\n' > "$repo/Cargo.lock"
  printf 'musl copyright\n' > "$repo/licenses/musl/COPYRIGHT"
  printf '1.2.5\n' > "$repo/licenses/musl/VERSION"
  printf 'source\n' > "$repo/licenses/musl/SOURCE"
  printf 'library\n' > "$library"
  printf 'x\0001.2.5\000y' > "$libc"
  printf '#!/bin/sh\necho "%s"\n' "$dir/sysroot" > "$dir/bin/rustc"
  chmod +x "$dir/bin/rustc"
}

collect() {
  PATH="$dir/bin:$PATH" sh "$repo/scripts/release-licenses.sh" "$out" > "$log" 2>&1
}

# refused <name> <text of the message>...
refused() {
  name=$1
  shift
  status=0
  collect || status=$?
  [ "$status" -eq 1 ] || fail "$name: exit code $status"
  for text in "$@"; do
    grep -qF -- "$text" "$log" || fail "$name: no \"$text\" in: $(cat "$log")"
  done
  [ ! -e "$out" ] || fail "$name: the output directory was made"
}

repository
if collect; then
  (cd "$out" && find . -type f | sort) > "$dir/files"
  printf '%s\n' ./fonts/liberation/LICENSE ./fonts/noto-cjk/LICENSE \
    ./fonts/noto/LICENSE ./musl/COPYRIGHT ./rust/COPYRIGHT-library.html |
    sort | diff - "$dir/files" || fail 'I1: the documents differ'
  cmp "$repo/fonts/noto/LICENSE" "$out/fonts/noto/LICENSE" || fail 'I1: the text differs'
else
  fail "I1: $(cat "$log")"
fi

repository
mkdir "$repo/fonts/new"
printf 'font\n' > "$repo/fonts/new/B.otf"
refused 'I1/I2 font without a license' fonts/new

repository
: > "$repo/fonts/noto/LICENSE"
refused 'I2 empty license' fonts/noto

repository
printf '\n[[package]]\nname = "left-pad"\nversion = "1.0.0"\n' >> "$repo/Cargo.lock"
refused 'I2 dependency' left-pad

repository
printf 'x\0001.2.6\000y' > "$libc"
refused 'I2 other musl' 1.2.5 1.2.6

repository
: > "$repo/licenses/musl/COPYRIGHT"
refused 'I2 no license of musl' licenses/musl/COPYRIGHT

repository
: > "$library"
refused 'I2 no license of the standard library' COPYRIGHT-library.html

repository
mv "$libc" "$libc.away"
collect || fail "I2 no musl target: $(cat "$log")"

repository
mkdir "$out"
printf 'kept\n' > "$out/file"
status=0
collect || status=$?
[ "$status" -eq 1 ] || fail "I2 output exists: exit code $status"
[ "$(ls "$out")" = file ] && [ "$(cat "$out/file")" = kept ] ||
  fail 'I2 output exists: its content changed'

# I4: NOTICE and the documents of this repository name each other.
new_case
real=$dir/THIRD_PARTY_LICENSES
if sh "$root/scripts/release-licenses.sh" "$real" > "$log" 2>&1; then
  for path in $(grep -oE 'fonts/[a-z-]+/LICENSE' "$root/NOTICE" | sort -u); do
    [ -s "$root/$path" ] || fail "I4: the repository has no $path"
    [ -s "$real/$path" ] || fail "I4: $path is not collected"
  done
  for path in $(cd "$real" && find . -type f | sed 's|^\./||'); do
    grep -qF "$path" "$root/NOTICE" || fail "I4: NOTICE does not name $path"
  done
  [ -s "$root/licenses/musl/COPYRIGHT" ] || fail 'I4: no licenses/musl/COPYRIGHT'
  for path in $(grep -oE 'LICENSE-Adobe-[A-Za-z]+\.md' "$root/NOTICE" | sort -u); do
    [ -s "$root/$path" ] || fail "I4: the repository has no $path"
  done
else
  fail "I4: the repository: $(cat "$log")"
fi

# I3: the archives before the release. archives <name>... makes the trees.
archives() {
  new_case
  mkdir "$dir/dist" "$dir/tree"
  for name in "$@"; do
    tree=$dir/tree/$name
    mkdir -p "$tree/THIRD_PARTY_LICENSES/fonts" "$tree/THIRD_PARTY_LICENSES/musl" \
      "$tree/THIRD_PARTY_LICENSES/rust"
    for file in LICENSE LICENSE-Adobe-CMaps.md LICENSE-Adobe-AGL.md NOTICE \
      THIRD_PARTY_LICENSES/fonts/LICENSE THIRD_PARTY_LICENSES/musl/COPYRIGHT \
      THIRD_PARTY_LICENSES/rust/COPYRIGHT-library.html; do
      printf '%s\n' "$file" > "$tree/$file"
    done
  done
}

check() {
  for tree in "$dir"/tree/*; do
    name=$(basename "$tree")
    tar -czf "$dir/dist/$name.tar.gz" -C "$dir/tree" "$name"
  done
  sh "$root/scripts/ci/check-release-licenses.sh" "$dir/dist" > "$log" 2>&1
}

# rejected <name> <text of the message>
rejected() {
  if check; then
    fail "$1: passed"
  elif ! grep -qF -- "$2" "$log"; then
    fail "$1: no \"$2\" in: $(cat "$log")"
  fi
}

archives shem-licenses shem-v1-a shem-v1-b shem-v1-c
check || fail "I3 same documents: $(cat "$log")"

archives shem-licenses shem-v1-a shem-v1-b shem-v1-c
mv "$dir/tree/shem-v1-b/THIRD_PARTY_LICENSES" "$dir/away"
rejected 'I3 archive without the documents' 'shem-v1-b.tar.gz has no THIRD_PARTY_LICENSES'

archives shem-licenses shem-v1-a shem-v1-b shem-v1-c
printf 'other\n' > "$dir/tree/shem-v1-c/THIRD_PARTY_LICENSES/musl/COPYRIGHT"
rejected 'I3 different document' 'THIRD_PARTY_LICENSES of shem-v1-c.tar.gz differs'

archives shem-licenses shem-v1-a shem-v1-b
rejected 'I3 two archives' '2 archives instead of 3'

archives shem-v1-a shem-v1-b shem-v1-c
rejected 'I3 no shem-licenses.tar.gz' 'shem-licenses.tar.gz is missing'

echo "$cases cases, $failures failures"
[ "$failures" -eq 0 ]
