#!/bin/sh
# Fetches the JPEG 2000 conformance codestreams and reference images
# (ISO/IEC 15444-4) from a pinned commit of uclouvain/openjpeg-data, and
# checks each against the SHA-256 of the list (docs/adr/0082).
#
# The files are not committed: their terms grant no right for uses other
# than the JPEG 2000 standard (see the fetched COPYRIGHT).
#
#   SHEM_JPX_CONFORMANCE_BASE  where to fetch from (a URL prefix)
#   SHEM_JPX_CONFORMANCE_LIST  the list, `sha256  path` per line
#   SHEM_JPX_CONFORMANCE_DIR   where to put the files
#
# A file already there with the hash of the list is not fetched again. A
# fetched file whose hash differs is removed, and the script fails.
set -u

root=$(cd "$(dirname "$0")/.." && pwd)
base=${SHEM_JPX_CONFORMANCE_BASE:-https://raw.githubusercontent.com/uclouvain/openjpeg-data/39524bd3a601d90ed8e0177559400d23945f96a9}
list=${SHEM_JPX_CONFORMANCE_LIST:-$root/tests/fixtures/jpx/conformance.sha256}
dir=${SHEM_JPX_CONFORMANCE_DIR:-$root/tests/fixtures/jpx/conformance}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  else
    shasum -a 256 "$1" | cut -d ' ' -f 1
  fi
}

if [ ! -f "$list" ]; then
  echo "fetch-jpx-conformance: no list at $list" >&2
  exit 1
fi
mkdir -p "$dir" || exit 1

status=0
fetched=0
while read -r hash path; do
  [ -n "$hash" ] || continue
  name=${path##*/}
  target=$dir/$name
  if [ -f "$target" ] && [ "$(sha256 "$target")" = "$hash" ]; then
    continue
  fi
  rm -f "$target"
  if ! curl -fsSL --retry 3 -o "$target.part" "$base/$path"; then
    rm -f "$target.part"
    echo "fetch-jpx-conformance: could not fetch $base/$path" >&2
    status=1
    continue
  fi
  actual=$(sha256 "$target.part")
  if [ "$actual" != "$hash" ]; then
    rm -f "$target.part"
    echo "fetch-jpx-conformance: $name: expected $hash, got $actual" >&2
    status=1
    continue
  fi
  mv "$target.part" "$target" || status=1
  fetched=$((fetched + 1))
done < "$list"

echo "fetch-jpx-conformance: fetched $fetched files into $dir"
exit "$status"
