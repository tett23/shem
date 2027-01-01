# Fixtures

## golem/

PDFs written by Golem, for the tests of the subset of PDF that shem reads
(docs/adr/0002) and, later, for the goldens of the rendering.

| File | Contents |
|---|---|
| `sample.pdf` | Golem's `sample` fixture, set vertically on B6 with the page style of Golem's `scripts/determinism/pdf-style.toml`, as Golem's output golden `pdf-sample.txt` makes it |
| `sample-marks.pdf` | the same with the Japanese crop marks (`--marks japanese`, with `bleed = "3mm"`), for the Separation `/Reg` |
| `figures.pdf` | Golem's `figures` fixture: an SVG, a PDF and a JPEG figure, and PNGs of every kind golem-pdf writes (gray, RGB with an SMask, Indexed, ICCBased gray, and four with tRNS), as the golden `pdf-figures.txt` makes it (docs/adr/0027) |
| `complex-horizontal.pdf` | Golem's `complex-horizontal` fixture (A5, horizontal, two columns, 18 pages), with a JPEG and SVG figures (docs/adr/0027) |
| `complex-vertical.pdf` | Golem's `complex-vertical` fixture (B6, vertical, 26 pages), with images turned for vertical writing and SVG figures (docs/adr/0027) |
| `truetype.pdf` | the `figures` fixture with the TrueType Source Serif (variable) as the Latin font, for `CIDFontType2` and `FontFile2` |
| `kanikosen.pdf` | Golem's `kanikosen` fixture as it is (129 pages, vertical), for the measurements of speed and the bytes of many pages (docs/adr/0013) |
| `boxes.pdf` | a one-chapter book of paragraph boxes with round corners (Golem's docs/adr/0271), set horizontally: borders solid, dashed and dotted, and borders broken by `border-sides`, which Golem strokes with `l`, `S`, `1 J` and `d` (docs/adr/0025) |
| `boxes-vertical.pdf` | the same set vertically |

Two lists record what shem read and wrote before the changes of docs/adr/0013:

- `kanikosen.sha256`: the SHA-256 of every file of `shem render --dpi <72|150> --format <png|ppm>` of `kanikosen.pdf`, made with v0.1.0-rc2. `tests/golden.rs` checks it.
- `operators.sha256`: the SHA-256 of the `Debug` form of the operators of every page of every PDF here. `tests/golem_fixtures.rs` checks it.

Two more record the images and figures of docs/adr/0027:

- `complex-horizontal.sha256` and `complex-vertical.sha256`: the SHA-256 of every file of `shem render --dpi <72|150|300> --format <png|ppm>` of the two books. `tests/golden.rs` checks them.

To write them again after an intended change, run the tests with `SHEM_UPDATE_GOLDEN=1`.
The comparisons of the goldens and of the lists of images are the functions
of `tests/common/images.rs`, which one test of `tests/golden.rs` calls
(docs/adr/0058).

They were made by `make.sh` with Golem at commit
`1254092a2ed5a7fd29bb6f1affb53806cf76c694` (`golem 0.1.0-rc3`), the commit
whose output docs/adr/0002 surveyed:

```sh
git -C <golem> archive 1254092a2ed5a7fd29bb6f1affb53806cf76c694 | tar -x -C <tree>
(cd <tree> && cabal build exe:golem)
sh tests/fixtures/golem/make.sh <tree> "$(cd <tree> && cabal list-bin golem)" tests/fixtures/golem
```

Running `make.sh` twice gives the same bytes.

`boxes.pdf` and `boxes-vertical.pdf` were added later (docs/adr/0025) by the
same `make.sh` with Golem at commit
`9187426cb25d00311102904b3b21100be71030ac` (`golem 0.1.0-rc4`, the
origin/main of 2026-11-10, which has the strokes of docs/adr/0271 that
docs/adr/0025 surveyed at `7e8fe7d3`).

`figures.pdf` was made again, and `complex-horizontal.pdf` and
`complex-vertical.pdf` were added, for docs/adr/0027 by the same `make.sh`
with Golem at commit `ef6a9d8ca78d8ff876726a4057310349cee7a6ca` (`golem
0.1.0-rc4`, the origin/main of 2026-11-10 after `b35fd7b9`, which
docs/adr/0027 surveyed; the `figures` fixture has the PNGs with tRNS from
there). `sample.pdf`, `sample-marks.pdf`, `truetype.pdf` and
`kanikosen.pdf` were not made again, so they stay as the commit
`1254092a` wrote them.

The PDFs embed subsets of these fonts, all under the SIL Open Font License
1.1, whose texts are in `golem/licenses/`:

- Noto Serif JP (Golem's `modules/golem-driver/test/fixtures/kanikosen/fonts/`): `LICENSE-NotoSerifJP.txt`
- Source Sans Pro and Source Serif (variable), from the test data of HarfBuzz 14.6.0 (Golem's `modules/golem-font/test/fonts/`): `OFL-SourceSansPro-SourceSerif.txt`

## opentype/

One-page PDFs whose fonts are OpenType in `FontFile3` (docs/adr/0055), for
the test of `wasm/test.ts` that compares the pixels of the Wasm module with
those of the native shem (docs/adr/0058):

| File | Contents |
|---|---|
| `truetype.pdf` | a simple TrueType font whose OpenType has TrueType outlines |
| `cff.pdf` | a simple Type 1 font whose OpenType has CFF 1 outlines |

The fonts are the small synthetic fonts that the unit tests of
`src/font/tests/opentype.rs` build. The test
`the_opentype_fixtures_are_the_bytes_of_their_builders` there checks that
the files are the bytes that the builders write. To write them again, run

```sh
SHEM_UPDATE_GOLDEN=1 cargo test --lib the_opentype_fixtures_are_the_bytes_of_their_builders
```

Running it twice gives the same bytes.

## separation/

An image whose separation takes the slow paths of the color conversion, for
the tests that a change of its speed changes no pixel
([ADR 0141](../../docs/adr/0141-convert-separated-image-colors-faster.md)).
The native test
`adr0141_i1_a2_plates_match_the_hash_from_before_the_change` and the
test `ADR 0141 I1, A2` of `wasm/test.ts` read the same three files:

| File | Contents |
|---|---|
| `rgb-ramps.pdf` | one page of a 256 × 304 image of 8-bit RGB with 69,632 colors, of which 4,096 first appear after 65,536 others and then appear again. At 72 dpi, a pixel of the image is a pixel of the page. The color space is ICCBased, as in the PDF whose slow separation led to the ADR, with the primaries and the transfer of sRGB |
| `cmyk-lab.icc` | a CMYK output profile whose PCS is Lab, so that each color takes cube roots. Its inks have no physical meaning |
| `rgb-ramps-plates.sha256` | the SHA-256 of the samples of the plates C, M, Y and K at 72 dpi, in that order, as 16-bit little-endian integers |

The builders of the PDF and of the profile are in
`src/color/icc/proof/tests/separated_image.rs`, whose tests check that the
files are the bytes that the builders write. To write them again, run

```sh
SHEM_UPDATE_GOLDEN=1 cargo test --lib the_separation_fixtures_are_the_bytes_of_their_builders
```

The hash was made in the commit that added these files, with the conversion
of before the change. No test writes it, because it is the record of that
conversion.

## flate/

zlib streams (`.zz`) and their uncompressed data (`.raw`), for the tests of
inflation (docs/adr/0002). They were made with the zlib module of Python 3
(zlib 1.2.12), with `compressobj(level, DEFLATED, 15, 9, strategy)`:

| File | Data | Level, strategy | First block |
|---|---|---|---|
| `stored` | 1000 bytes of a linear congruential generator (seed 1, bytes `(x >> 16) & 0xff` of `x = x * 1103515245 + 12345 mod 2^31`) | 0 | stored |
| `fixed` | `hello hello hello world` | 9, `Z_FIXED` | fixed Huffman |
| `dynamic` | 20000 bytes drawn from `eeeeeeeettttaaaoooiinnsshrdlu  \n` by the same generator (seed 3) | 9, default | dynamic Huffman |
| `empty` | no bytes | 9, default | fixed Huffman |
| `long` | 1000 bytes of `a` | 9, default | fixed Huffman |

zlib never uses a distance of 32768, so the tests build the streams for the
boundary values of lengths and distances from their bits.

## ccitt/

Strips of CCITT fax data written by libtiff, for the acceptance criterion
`A2` of docs/adr/0069. `noise.pbm` (203 × 41: rows of pixel noise and rows
of runs up to 40 pixels) and `runs.pbm` (3000 × 24: runs of 0 to 3000
pixels, for the make-up and the extended make-up codes) are the images, as
binary PBMs with 1 for black. A throwaway script made them from a fixed
seed. For each image, `<image>-<mode>.fax` is the one strip that libtiff
4.7.2 (nixpkgs `libtiff.bin`) wrote:

| Mode | `tiffcp -c` | The parameters of `CCITTFaxDecode` |
|---|---|---|
| `g3-1d` | `g3:1d` | `/K 0 /EndOfLine true` |
| `g3-2d` | `g3:2d` | `/K` positive, `/EndOfLine true` |
| `g3-1d-fill` | `g3:1d:fill` | `/K 0 /EndOfLine true /EncodedByteAlign true` |
| `g4` | `g4` | `/K -1` |

```sh
ppm2tiff -r 100000 <image>.pbm <image>.tif
tiffcp -r 100000 -c <mode> <image>.tif <image>-<mode>.tif
# the strip, at the offset and of the length that `tiffinfo -s` prints
dd if=<image>-<mode>.tif of=<image>-<mode>.fax bs=1 skip=<offset> count=<length>
```

`ppm2tiff` writes a PBM as `min-is-white`, so the strips code 1 as black
and decode with `/BlackIs1 true` to the bytes of the PBM.

## jpeg/

The 22 `sof11-*.jpg` files are lossless arithmetic JPEGs from
thorfdbg/libjpeg at commit `c719010a26ce0c666e98b2acf924ad5fc24b4f5d`.
The tests compare the reconstructed samples with the three source
images and the entropy bytes with the test encoder's output.
[ADR 0085](../../docs/adr/0085-decode-jpeg-sof11-with-a-test-encoder.md)

The sources are 37 × 29 binary Netpbm images with maximum sample values
255, 65535, and 255, respectively. A single Python `random.Random(1)`
generator supplies the samples for `sof11-g8.pgm`, `sof11-g16.pgm`, then
`sof11-rgb8.ppm`, in row, column, and channel order. The sample at
zero-based position `(x, y, c)` is
`((7*x + 5*y + 40*c) % (maxval + 1)) // 2 + randint(0, maxval // 8)`,
plus `maxval // 4` where `(x // 8 + y // 8) % 2` is 1. Clamp the result
to `maxval` and store two-byte samples in big-endian order.

In a separate checkout of libjpeg, run `./configure`, refresh the
timestamps of generated files with `touch`, and run `make`. Set the
defaults `m_ucScanStart` and `m_ucLowBit` in `marker/scan.cpp` to the
predictor and point transform for each run, and rebuild. Use predictors
1 through 7 for each source, with point transform 0 in every run.

```sh
./jpeg -p -a -c sof11-g8.pgm sof11-g8-p1.jpg
./jpeg -p -a -c -z 111 sof11-g8.pgm sof11-g8-p2-r3.jpg
```

The second command uses predictor 2 and a restart interval of three
rows. The first command shows the filename pattern for the 21 files
without restart markers.

## jpx/

JPEG 2000 codestreams and JP2 files for the decoder of `JPXDecode`
(docs/adr/0071), made by `opj_compress` and `opj_decompress` of OpenJPEG
2.5.4 (nixpkgs `openjpeg`). The sources are small images whose samples
follow simple formulas.

| File | Contents |
|---|---|
| `rgb.ppm` | the 37 × 29 RGB source of the `rgb-*` files |
| `rgb-lrcp.j2k`, `rgb-rlcp.j2k`, `rgb-rpcl.j2k`, `rgb-pcrl.j2k`, `rgb-cprl.j2k` | `rgb.ppm`, 5/3 and RCT, in each progression order: `-p <order> -n 3 -b 8,8 -c [16,16],[16,16],[16,16] -r 40,10,1` |
| `rgb-tiles.j2k` | `rgb.ppm` in 16 × 16 tiles: `-t 16,16 -n 2` |
| `rgb-styles.j2k` | BYPASS, RESET, VSC, PTERM and SEGMARK with SOP and EPH: `-M 59 -b 8,8 -r 30,4,1 -SOP -EPH -n 3` |
| `rgb-termall.j2k` | TERMALL with BYPASS, RESET, VSC and PTERM: `-M 31 -b 8,8 -r 30,4,1 -n 3` |
| `rgb-roi.j2k` | a region of interest by max-shift: `-ROI c=0,U=3 -n 3` |
| `rgb.jp2` | `rgb.ppm` as a JP2 file: `-n 3` |
| `rgb-97.j2k`, `rgb-97.ppm` | `rgb.ppm`, 9/7 and ICT at the ratio 5: `-I -r 5 -n 3`, and `opj_decompress`'s output |
| `small-97.j2k`, `small-97.ppm` | an 8 × 8 RGB image, 9/7 and ICT: `-I -n 2`, and `opj_decompress`'s output |
| `gray-1x1.j2k` | one gray sample 77: `-n 1` |
| `gray16.j2k` | one 16-bit gray sample 511: `-n 1` |
| `index.j2k` | 4 × 2 gray samples `0 1 2 3 0 1 2 3`, the indices of a palette: `-n 2` |
| `yuv420.j2k`, `yuv.raw` | a 6 × 4 image of three components, the second and third subsampled by 2 × 2, without MCT: `-F 6,4,3,8,u@1x1:2x2:2x2 -mct 0 -n 2`, and its planar source |
| `rgba.j2k`, `rgba.raw` | a 4 × 4 image of four components (RGB and an opacity): `-F 4,4,4,8,u@1x1:1x1:1x1:1x1 -n 2`, and its planar source |
| `conformance.sha256` | the SHA-256 and the path in openjpeg-data of the 73 conformance files that `scripts/fetch-jpx-conformance.sh` fetches (docs/adr/0082) |
| `conformance/` | where the conformance files are fetched; not committed (`.gitignore`), because their terms grant no right for uses other than the JPEG 2000 standard. The fetched `COPYRIGHT` states the terms |

## golem-version-2/

What Golem writes in version 2 of `plates.json` (its root ADR 0839) and of
`finishing.json` (its root ADRs 0842 and 0843), for the tests that shem reads
it (docs/adr/0145 A3, docs/adr/0146 A4).

| File | Contents |
|---|---|
| `foils/` | a book of two pages with two foils, one of them with a `material`, and a debossing, its `plates.json`, and a job for `shem rip` |
| `panels/` | a sheet of two panels cut to a die with a window, whose lines are on the plate of the role `cut` |
| `artwork/` | the PDF that the covers place |
| `cover/window/`, `cover/round/` | covers with a round window, cut to an outline of curves and to round corners |
| `make.sh` | makes the outputs again from the sources in the same directories |
| `SHA256SUMS` | the SHA-256 of all of them, which the tests check |
| `OFL.txt` | the license of the fonts of Golem's tests that the PDFs embed, Source Sans Pro and a subset of Source Han Sans |

They were made by `make.sh` with Golem at commit `1db6f7d097604db0034c256c0c8b21be800d2ed0`.
The output intent is `separation/cmyk-lab.icc`. Running `make.sh` twice gives
the same bytes:

```sh
sh tests/fixtures/golem-version-2/make.sh <golem source tree> <golem executable> tests/fixtures/golem-version-2
```

## fuzz/ and fuzz-pending/

Inputs that the fuzzing found (docs/adr/0081), each in the directory of its
target and in the input format of that target (`tests/fuzz/targets.rs`).
`tests/fuzz_regressions.rs` runs every file of `fuzz/<target>/` through the
function of its target; the inputs of `fuzz-pending/<target>/` are not fixed
yet, no test reads them, and docs/roadmap.md lists them.

| File | Contents |
|---|---|
| `fuzz/jpx/code-block-size-overflow.bin` | 108 bytes whose COD has a code-block height exponent byte of 255, which overflowed a `u8` when 2 was added; now `corrupt JPEG 2000 data: coding style` |
| `fuzz/jbig2/slow-data.bin` | 30 bytes of JBIG2 data, with no globals, that took more than 10 seconds to decode; found by the trial run of docs/adr/0081 with the data as the whole input, and given the 2-byte header `00 00` of the target; now `JBIG2 data too large` at the work limit of docs/adr/0083 |
| `fuzz/jbig2/slow-globals.bin` | 30 bytes, all of them globals by the header `F1 5B`, that took more than 10 seconds to decode; found by a 60-second local run of the `jbig2` target; now within the work limit of docs/adr/0083 |
| `fuzz/image/ppm-size-overflow.bin` | a PPM header of 12222222222222222222 × 13 pixels, whose product overflowed a `u64`; now `the image is too large: ...`; found by the first scheduled-workflow run |
| `fuzz/jbig2/slow-ci.bin` | 43 bytes, all of them data after the header `00 00` (no globals), that took more than 10 seconds to decode; found by the first scheduled-workflow run; now within the work limit of docs/adr/0083 |
