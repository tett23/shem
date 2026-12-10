#!/bin/sh
# Copies the seed inputs of a fuzz target into a directory (docs/adr/0081).
#
#   fuzz-seeds.sh <target> <output directory>
#
# The seeds are files of the repository. The PDFs of `render` keep their
# path in their name, so that two files of the same name do not overwrite
# each other. `jbig2` and `content` have no seeds and start empty.
set -eu

[ $# -eq 2 ] || { echo "usage: fuzz-seeds.sh <target> <output directory>" >&2; exit 64; }
target=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
cd "$(dirname "$0")/../.." || exit 1

# Copies each file named on the standard input to the output directory,
# under its path with every / replaced by _.
copy() {
  while IFS= read -r file; do
    cp "$file" "$out/$(printf '%s' "$file" | tr / _)"
  done
}

case "$target" in
  render) find tests -name '*.pdf' -type f | sort | copy ;;
  inflate) find tests/fixtures/flate -name '*.zz' -type f | sort | copy ;;
  ccitt) find fuzz/seeds/ccitt -type f | sort | copy ;;
  jpeg) find tests/fixtures/jpeg -name '*.jpg' -type f | sort | copy ;;
  jpx) find tests/fixtures/jpx \( -name '*.j2k' -o -name '*.jp2' \) -type f | sort | copy ;;
  image)
    {
      find tests/golden -name '*.png' -type f
      find tests/fixtures/jpeg -name '*.ppm' -type f
    } | sort | copy
    ;;
  jbig2 | content) ;;
  *) echo "fuzz-seeds.sh: no such target: $target" >&2; exit 64 ;;
esac
