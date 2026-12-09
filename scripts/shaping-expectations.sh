#!/bin/sh
# Writes the glyph IDs that HarfBuzz 14.5.1 gives the strings of the
# shaping tables (docs/adr/0077), with the bundled Regular Noto fonts.
# The first column of each table is the string; the second column is
# written again from the output of hb-shape.
#
# Usage: scripts/shaping-expectations.sh [path/to/hb-shape]
set -eu

hb=${1:-hb-shape}
version=$("$hb" --version | head -n 1)
case $version in
*" 14.5.1") ;;
*)
  echo "hb-shape 14.5.1 is required, not: $version" >&2
  exit 1
  ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
tables=$root/src/font/shape/expected

for pair in \
  devanagari:NotoSansDevanagari-Regular.ttf \
  bengali:NotoSansBengali-Regular.ttf \
  arabic:NotoNaskhArabic-Regular.ttf; do
  table=$tables/${pair%%:*}.tsv
  font=$root/fonts/noto/${pair#*:}
  written=$table.new
  : >"$written"
  cut -f 1 "$table" | while IFS= read -r text; do
    glyphs=$("$hb" --language=und --no-glyph-names --no-positions --no-clusters \
      "$font" "$text" | tr -d '[]' | tr '|' ' ')
    printf '%s\t%s\n' "$text" "$glyphs" >>"$written"
  done
  mv "$written" "$table"
done
