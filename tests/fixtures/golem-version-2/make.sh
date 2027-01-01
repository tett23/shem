#!/bin/sh
# Makes the version 2 outputs of Golem in this directory from the sources
# next to them.
#
#   make.sh <golem source tree> <golem executable> <output directory>
#
# The source tree and the executable are those of the same Golem commit,
# recorded in README.md. The output directory gets the files of SHA256SUMS
# that Golem writes.
set -eu

[ $# -eq 3 ] || { echo "usage: make.sh <golem source tree> <golem executable> <output directory>" >&2; exit 64; }
here=$(cd "$(dirname "$0")" && pwd)
fonts=$(cd "$1/modules/golem-font/test/fonts" && pwd)
golem=$2
out=$(mkdir -p "$3" && cd "$3" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/shem-fixtures.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

# build <project> <id of the book>: the PDF of the book, and its plates.json
# if it has one
build() {
  cp -R "$here/$1" "$work/$1"
  mkdir -p "$work/$1/fonts" "$work/$1/icc" "$out/$1"
  cp "$fonts/SourceHanSans-Regular_subset.otf" "$work/$1/fonts/ja.otf"
  cp "$fonts/SourceSansPro-Regular.otf" "$work/$1/fonts/latin.otf"
  cp "$here/../separation/cmyk-lab.icc" "$work/$1/icc/cmyk-lab.icc"
  (cd "$work/$1" && "$golem" build --target pdf --no-notices > /dev/null)
  cp "$work/$1/build/pdf/$2.pdf" "$out/$1/$2.pdf"
  if [ -f "$work/$1/build/pdf/plates.json" ]; then
    cp "$work/$1/build/pdf/plates.json" "$out/$1/plates.json"
  fi
}

build foils foils
build panels die-panels
build artwork die-artwork

# The covers place the PDF of the artwork.
mkdir "$work/cover"
cp "$here/cover/window.json" "$here/cover/round.json" "$work/cover/"
cp "$out/artwork/die-artwork.pdf" "$work/cover/artwork.pdf"
for cover in window round; do
  (cd "$work/cover" && "$golem" cover "$cover.json" --output "$cover" > /dev/null)
  rm -rf "$out/cover/$cover"
  mkdir -p "$out/cover/$cover"
  cp "$work/cover/$cover/cover.pdf" "$work/cover/$cover/die.pdf" "$work/cover/$cover/finishing.json" "$out/cover/$cover/"
done
