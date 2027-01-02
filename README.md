# shem

[![CI](https://github.com/tett23/shem/actions/workflows/ci.yml/badge.svg)](https://github.com/tett23/shem/actions/workflows/ci.yml)

shem is a PDF rasterizer under development.
It aims to render PDF pages to PNG images, with the same bytes on every machine, for input that does not use the system fonts.

[日本語の README](README.ja.md)

This English version is canonical.
README.ja.md is a machine translation of it.

## Overview

shem starts as a rasterizer for visual regression tests of PDF output.
It will render each page of a PDF to an image, so that a test can compare the images of two commits and find what changed in appearance.
Its first user is [Golem](https://github.com/tett23/golem), a typesetting system.

These are its goals:

- **Deterministic**: the same input gives the same PNG, byte for byte, on x86-64 and aarch64, on Linux and on macOS, as long as the input does not use the system fonts. The rendering uses integer arithmetic only.
- **Strict by default**: unsupported page content and malformed drawing data stop rendering with an error.
- **Few dependencies**: the parts it needs (Flate, the outlines of CFF and TrueType fonts, OpenType shaping of Devanagari, Bengali, and Arabic, PNG, JPEG, CCITT fax, JPEG 2000, JBIG2) are written in this repository.

shem finds changes; it does not show that a rendering is correct.
A program and its test renderer written by the same hands can share the same misreading of the specification.
Check correctness with independent viewers, such as pdftoppm and PDFium.

## Scope by version

- **v0.1** reads only the subset of PDF that the current Golem writes. It draws images (Flate samples and JPEG, with an SMask) and figures (Form XObjects). Starting with v0.1.0-rc10, it also draws Golem's linear and concentric radial gradients. Other PDFs will mostly be rejected with an error.
- **v0.x** follows what Golem writes, and widens the scope step by step toward v1. The current source also supports cross-reference streams, object streams, incremental updates, chained filters with predictors, CCITT fax images (`CCITTFaxDecode`), and more path, color, and content-stream operators, including graphics state dictionaries (`gs`). With supported embedded fonts, it handles text positioning, all eight text rendering modes, and text clipping in pages and Form XObjects. It decodes JPEG 2000 images (`JPXDecode`) and JBIG2 images (`JBIG2Decode`) in integer arithmetic, and JPEG images with arithmetic coding, lossless JPEG images with Huffman or arithmetic coding, and JPEG images whose height is given by a DNL marker. It also decodes 8-bit grayscale hierarchical JPEG with sequential Huffman reference frames and SOF5 differential frames. It draws inline images, stencil masks in the fill color, color-key and explicit masks, and soft masks with `Matte`.
- **v1** aims to be a general-purpose PDF rasterizer, for PDFs from other producers too.

The current source marks visible multimedia annotations, such as video and 3D, with a light gray rectangle and a thin cross. The marker uses the annotation's page rectangle. Over the page's content, it also draws the stored normal appearances of the other annotations, such as stamps, comments, and filled-in form fields, in the order of the page's annotation array. It does not create appearances for annotations that lack them.

The current source also reads CalGray, CalRGB, Lab, Indexed, Separation, and DeviceN color spaces and the default color spaces, in content streams and in images. Separation and DeviceN tint transforms can be PDF functions of types 0, 2, 3, and 4. ICCBased color spaces are converted to sRGB through their ICC profiles (version 2 and 4 matrix/TRC, gray TRC, and A2B lookup tables), following the rendering intent and black point compensation; an unreadable profile falls back to its alternate space with a warning. Device colors still use the conversions without ICC profiles. It also draws all seven shading types, including mesh shadings, and shading and tiling patterns. In RGB output it composites transparency: constant opacities, the sixteen blend modes, isolated and knockout transparency groups, and alpha and luminosity soft masks, always in RGB. All of this uses fixed-point arithmetic.

For embedded TrueType CIDFonts, the current source also supports mapping CIDs to glyph IDs through a `CIDToGIDMap` stream.
Type 0 fonts can read one- to four-byte character codes in horizontal or vertical text using embedded CMaps and the predefined CMaps in ISO 32000-1 Table 118. An embedded CMap can inherit from another embedded CMap or a supported predefined CMap through `UseCMap`.
Simple fonts with embedded TrueType outlines can use `WinAnsiEncoding`, `MacRomanEncoding`, `MacExpertEncoding`, or an encoding dictionary for horizontal text. For symbolic fonts or fonts without an `Encoding` entry, shem uses the font's Windows Symbol or Macintosh character map.
Simple Type 1 fonts with embedded Type1C or Type 1 `FontFile` outlines can use the font's built-in encoding, a named PDF encoding, or an encoding dictionary. Type 1 `FontFile` support covers basic outlines, local subroutines, `seac` composites, Flex curves, and hint replacement.
For PDF 1.6 and later, shem reads TrueType and CFF 1 outlines from OpenType fonts embedded in `FontFile3`. It selects and positions glyphs using the PDF font's existing rules.
It also reads `MMType1` fonts as Type 1, CFF outlines in `FontFile2`, TrueType Collections, CFF files with more than one font, and variable and CFF2 fonts at their default instance.
Fonts that a PDF does not embed are drawn with bundled substitutes: Liberation Serif, Sans, and Mono for simple fonts, and Noto Sans CJK and Noto Serif CJK for CIDFonts of the Adobe Japan1, GB1, CNS1, and Korea1 character collections. A code that these rules cannot draw, and every code of another CIDFont whose Type 0 font has a `ToUnicode` CMap, is drawn by its Unicode string from the glyph name or `ToUnicode`: the script of the string chooses Noto Sans Devanagari, Noto Sans Bengali, Noto Naskh Arabic, Noto CJK, or Liberation, and Devanagari, Bengali, and Arabic are shaped with their neighboring glyphs by shem's own OpenType layout engine. The CLI writes a warning for each substitute it uses. `shem rip` stops with an error instead of using a substitute, even for spaces. What the bundled substitutes cannot draw (`Symbol`, `ZapfDingbats`, other symbolic fonts, and scripts such as Tamil and Thai) is drawn with the system fonts, as described under [System fonts](#system-fonts). Without a system font that can draw it, it stays as before: an error for the fonts, nothing drawn for the characters. Other CIDFonts that are not embedded and have no `ToUnicode` remain errors.
Type3 fonts draw each glyph with its content-stream procedure from `CharProcs`, under the font's `FontMatrix`; glyphs that start with `d1` are painted in the current text color.

Optional content (layers) follows the document's default configuration. Hidden marked-content sections, Form XObjects, and images are not painted, but their content is still checked.
When the effective PDF version is 1.6 or 1.7, marked-content sections may overlap graphics-state save and restore sections.

The plan is in [docs/roadmap.md](docs/roadmap.md).

## Status

The scope of v0.1 is implemented.
Release candidates are available on [Releases](https://github.com/tett23/shem/releases).
The design is decided in ADRs (Architecture Decision Records) under [docs/adr/](docs/adr/).
The specification is in [docs/specifications.md](docs/specifications.md).

Software checks for soft proofs and plate output are tracked separately from the checks on physical equipment and vendor receipts.
See the [equipment and receipt checks](docs/roadmap.md#校正と製版の実機照合).

## Installation

Download the archive for your platform and `SHA256SUMS` from [Releases](https://github.com/tett23/shem/releases), check it, and put `shem` on your `PATH`.

| Archive | Platform |
|---|---|
| `shem-<tag>-x86_64-unknown-linux-musl.tar.gz` | Linux x86-64 (statically linked) |
| `shem-<tag>-aarch64-unknown-linux-musl.tar.gz` | Linux aarch64 (statically linked) |
| `shem-<tag>-aarch64-apple-darwin.tar.gz` | macOS on Apple Silicon |
| `shem.wasm` | WebAssembly, for browsers and Deno (the same name in every release) |
| `shem-licenses.tar.gz` | The license documents, for use with `shem.wasm` |

```sh
tag=v0.1.0-rc15
target=x86_64-unknown-linux-musl
curl -fsSLO "https://github.com/tett23/shem/releases/download/$tag/shem-$tag-$target.tar.gz"
curl -fsSLO "https://github.com/tett23/shem/releases/download/$tag/SHA256SUMS"
grep -F " shem-$tag-$target.tar.gz" SHA256SUMS > check && sha256sum -c check
tar -xzf "shem-$tag-$target.tar.gz"
```

On macOS, use `shasum -a 256 -c check` in place of `sha256sum -c check`.
`SHA256SUMS` sits in the same release as the archives, so it finds a broken download, not a release whose files were replaced.

The releases from v0.1.0-rc7 on carry attestations of build provenance.
With the [GitHub CLI](https://cli.github.com/), check that a file was built by the release workflow of this repository:

```sh
gh attestation verify "shem-$tag-$target.tar.gz" -R tett23/shem
```

These releases are immutable: their files and their tag cannot be changed after they are published.
The macOS binary is not signed or notarized; an archive downloaded with `curl` or `gh` carries no quarantine attribute.

To build from source instead, use Cargo:

```sh
cargo build --release
```

## Usage

Render every page of a PDF to PNG files in a directory:

```sh
shem render --dpi 150 input.pdf out
```

This writes `out/page-0001.png`, `out/page-0002.png` and so on.
`--format ppm` writes PPM files instead, whose bytes depend only on the pixels.
`--pages 2-5` renders only some pages.
In builds from the current source, `--box crop` renders the PDF's viewing area. The default is `--box media`, which renders the full page. The renderer applies the page rotation and scale specified by the PDF.
Pages are rendered in parallel on every core; `--jobs <N>` sets how many at once, and the output does not depend on it.
By default, if a selected page has unsupported content, shem writes no file, reports the location on standard error, and exits with 1.
In the current source, `--on-unsupported mark` is accepted but marks nothing. Malformed drawing data stops rendering before any file is written.
An encrypted PDF opens with `--password <password>`, either the user or the owner password, or with the environment variable `SHEM_PASSWORD`, which keeps the password out of the process list. Without a password, shem tries the empty user password, so a PDF that only restricts printing or editing renders as it is. shem reads the standard security handler with RC4 and AES (revisions 2 to 6), and ignores the permissions.
In builds from the current source, if a PDF's cross-reference table is missing or points to the wrong places, shem rebuilds it by scanning the file. It then prints `warning: rebuilt the cross-reference table` on standard error. The rebuilt PDF renders to the same images as the intact one.
`shem --help`, `shem` (with no arguments), or `shem help [<SUBCOMMAND>...]` describes every command, option, and exit status. Use `shem help [<SUBCOMMAND>...] --ai` for structured JSON help.

To reserve space for PDF pages in a viewer, run `shem page-info --dpi 150 --box trim input.pdf`.
It writes the total page count and each page's rendered pixel dimensions as JSON without rendering images.

To see where two renderings differ, compare their images:

```sh
shem diff before/page-0003.png after/page-0003.png diff.png
shem diff before after diffs
```

The first compares two files; the second compares the images of two directories by name, writes a diff image for each pair that differs, and lists the pages that differ, were added or were removed.
In a diff image, red pixels are darker in the after image, blue ones are lighter, green ones are only in one image, and an orange frame surrounds the differences.
The exit status is 0 if nothing differs, 1 if something does, and 2 on an error.

The library of the crate (`shem::render::Session`, `shem::parallel::run`) may change without a new version while shem is at v0.x.

With the Rust library, use `Session::render_geometry_v1` to get a page image and its placement in the same call.
The result includes the initial transformation matrix and lets you map image positions back to PDF coordinates with `PageGeometry::pixel_to_pdf`.

The Rust library also returns separate 16-bit process and spot planes through `Session::render_separations(page, profile)`.
Supply a CMYK output ICC profile as bytes or pass `None` to select a PDF/X output intent.
The result includes the page geometry. The planar renderer handles paths, text outlines, stencil masks, sampled process colors, axial and radial shadings (types 2 and 3) in DeviceCMYK, Separation, and DeviceN, and non-isolated opaque CMYK transparency groups without knockout.
It also composites isolated DeviceCMYK forms with Normal blending on process plates. This path requires overprint to be off and uses no knockout or soft masks.
Sampled spot colors, JPEG 2000 sample conversion, preblended image masks with Matte, patterns, other shadings, and other transparency that requires separate compositing return an error.

For a soft proof, `Session::render_proof_page` keeps the separated page so it can be used for several sets of display settings.
Its `image` method applies the plate mask, simulated paper and black ink, and the requested display color space. The resulting `ProofImage::png()` writes an sRGB or Display P3 PNG.

A browser app can use `preparePaperProofCanvas` from [wasm/proof.ts](wasm/proof.ts) to select the paper's output ICC profile and simulate its white.
An explicit paper color in normalized CIE XYZ (D50) gives an approximate color on screen and in the proof PNG.
The paper setting also provides a measured, specified, or estimated sheet thickness for 3D previews.

The Rust library provides `rip_preview::PreviewSource` for preparing total-ink warnings and a tiled relief mesh from existing separations.
The Rust library also provides `rip::TiffJob` for screening and encoding already separated plates as uncompressed Classic TIFF files.

The Rust library provides `shem::offset` for checking contone process ink, periodic screen rulings, and matched measurement records against specified offset-printing conditions.

### Extract text

In builds from the current source, `shem text` extracts the PDF's text locally.
Use `--pages` for a 1-based inclusive range, `--literal` to find lines containing a string, or `--format json` for run positions and decoding diagnostics.
Text follows the order of the content stream, which can differ from reading order.

```sh
shem text book.pdf --pages 2-4 --literal 図版
shem text book.pdf --format json
```

### Preview a cover or dust jacket

Pass a one-page Golem PDF and its matching `finishing.json` to inspect the trim and panel folds. Use `--box trim` for the finished area or `--box bleed` to see the bleed.

```sh
shem cover-preview --finishing finishing.json --box bleed --guides --pp jacket.pdf preview.png
```

The optional `--pp` flag simulates the declared gloss or matte lamination in the preview PNG. Use `--guides` to show the trim, spine, and flap boundaries separately. Press and plate outputs are produced through the existing RIP commands.

If `finishing.json` gives a die (round corners, a cut outline or windows), the trimmed preview shows the cover after cutting. `--die-background D0D0D0` sets the color of the parts that are cut off, white by default, and `--die off` keeps the whole rectangle. With `--guides`, the outline and the windows are drawn, also on `--box bleed`.

### Inspect RIP inputs

The `shem::rip_input` Rust module runs the existing renderer on a PDF and reports where it stops. Its offline GWG check verifies the supplied archive and PDF digests before classifying the result.
The module checks supported PDF/X-4 input rules, including the PDF/X-4 declaration and document metadata, output intents, colorants, device color spaces, annotations, layers, graphics state, and halftones.

For a production job, `rip::TiffJob::render_pdf` separates and screens a PDF and returns the complete set of TIFFs. Supply the matching Golem `plates.json` for spot plates.

The `shem::rip_input::tiff` module reads uncompressed output-plate TIFFs and compares the decoded samples with an approved reference. The comparison uses page numbers and the decoded bytes of the plate names.

The `shem::delivery_evidence` module checks supplied press records and receipt files against a delivery plan and its inputs. The report identifies the case, the evidence, and the required checks that passed.

Use `shem rip-check` to recalculate a supported production job and inspect its existing plate TIFFs without editing them.
For PDF/X-4 plans, the JSON reports standards findings separately from RIP capability and delivery checks.
See [ADR 0101](docs/adr/0101-align-pdf-x4-decisions-with-golem.md) for the inspection scope.

```sh
shem rip-check book.pdf --plates plates.json --job job.json --plan plan.json --output plates > report.json
```

A plan can check a plate TIFF's dimensions, resolution, sample depth, or polarity by page number and plate name.
The JSON report records the input digests and each check's status. Exit status 1 includes mismatches, unsupported checks, and unverified checks.
For a DNP delivery plan, set `delivery.policy` to `dnp` and give every required check a scope. The report includes the outcome of the delivery review and any exclusions by page and plate.

### Produce plate TIFFs

```sh
shem rip book.pdf --plates plates.json --job job.json --output plates
```

The command uses the PDF's CMYK output intent. It publishes the complete set of page directories and plate TIFFs to a new output directory. If the PDF shows text, even spaces, in a font that it does not embed, or uses the `.notdef` glyph of an embedded font (the glyph for characters that the font lacks), the command stops with an error and publishes no TIFFs. To print an empty box on purpose, use a character that the font has, such as □ (U+25A1), or draw the box as a path.

The command also stops, and publishes no TIFFs, if the PDF breaks one of these PDF/X-4 rules:

- It paints in a device color space that the output intent does not allow, such as DeviceRGB with a CMYK output intent. Convert the color to CMYK, or attach an ICC profile to it.
- An annotation, even an invisible link, overlaps the page up to its bleed, or a printer's mark annotation overlaps the trimmed page. Remove the annotation, or move it outside.
- A layer configuration switches layers automatically (`AS`), or has no `Name`. Export the PDF without layers, or fix the configuration.
- A DeviceN color space names the same colorant more than once.

`shem rip-check` reports the same rules under `inputConformance` for PDF/X-4 plans. See [ADR 0150](docs/adr/0150-stop-rip-on-four-more-pdf-x4-violations.md) for the exact conditions.

On these plates, every pixel at the edge of a shape is either painted or not, and a line thinner than a pixel stays one pixel wide without gaps. `shem render` and `shem separate` lighten the pixels at the edges instead, so their edges and thin lines differ from the plates.

### Write separation plates

In builds from the current source, `shem separate` writes each process and spot plate of the selected pages as a grayscale PNG. It needs no `plates.json` or job file.

```sh
shem separate --dpi 300 --output-icc JapanColor2011Coated.icc book.pdf plates
```

This writes `plates/page-0001/process-cyan.png`, the other three process plates, and one `spot-<name>.png` for each spot color painted on the page. In a spot name, every byte other than `a`-`z`, `0`-`9`, `_` and `-` is written as `%XX`, so `DIC 156` becomes `spot-%44%49%43%20156.png`.
Darker pixels carry more ink. `--depth 16` writes 16-bit samples instead of 8-bit ones.
`--output-icc` gives the CMYK output ICC profile; without it, shem uses the PDF/X output intent of the PDF and stops with an error if there is none.
The output directory must not exist yet, and it appears only when every page succeeds. Content that the planar renderer does not support, such as patterns, mesh shadings, and shadings in color spaces other than DeviceCMYK, Separation, and DeviceN, is an error.
The command never uses system fonts; it warns on standard error of each font drawn with a bundled substitute, and of each font that is not embedded and has characters left out because no bundled font has a glyph for them.

### System fonts



The CLI draws what the bundled substitutes cannot draw with the fonts installed on the machine (system fonts): `Symbol`, `ZapfDingbats` and other symbolic fonts that are not embedded, and characters that no bundled font has, such as Tamil and Thai.
It never uses a system font for what a bundled substitute can draw, so a PDF that the bundled fonts can draw renders to the same bytes on every machine.
On macOS, it searches `/System/Library/Fonts`, `/System/Library/Fonts/Supplemental`, `/Library/Fonts` and `~/Library/Fonts`; on Linux, `$XDG_DATA_HOME/fonts`, `~/.fonts` and the `fonts` directory of each directory of `$XDG_DATA_DIRS`.
The environment variable `SHEM_SYSTEM_FONT_DIRS` replaces these with its directories separated by `:`; an empty value uses no system fonts, which makes the output independent of the machine.
System fonts differ from machine to machine, so an image drawn with them can differ too.
shem therefore warns `substituted system font <path>#<number> for <font>` for each system font it uses, and `output depends on the system fonts of this machine` once per document.
The library uses system fonts only when given the directories (`Session::with_system_font_dirs`), and the browser module never uses them.

### In the browser

`shem.wasm` renders pages to RGBA in a browser (a Web Worker) or in Deno.
It imports one function, `shem.stop`, which takes nothing and returns an integer.
While it makes a soft proof, the module calls `shem.stop` many times a second; a number other than 0 stops the work.
The call that was running then returns 0 with the message `stopped by the host`, and the document and the last separated page stay usable.
A host that never stops the work passes `{ shem: { stop: () => 0 } }`, as in the example below.
Its functions take and return 32-bit integers: pointers into its memory, lengths and numbers.

The [Canvas adapter](wasm/proof.ts) takes the Wasm exports, an HTML Canvas, the open document number, the zero-based page, and optional CMYK ICC profile bytes.
`prepareProofCanvas` displays all plates in sRGB. Call `view.draw(settings)` to change the visible plates, simulation, or display color space. Call `view.png()` to save the current confirmed image.
Use `view.preview(settings)` for an approximate WebGL2 view during an interaction and `view.confirm(generation)` to replace it with the RGBA that Rust computes for that generation. The program needs a browser with support for the requested drawing-buffer color space.

| Function | Arguments | Returns |
|---|---|---|
| `shem_alloc` | `len` | a pointer to `len` bytes of 0, to write the PDF to, or 0 |
| `shem_free` | `ptr` | nothing; frees what `shem_alloc` gave |
| `shem_open` | `ptr`, `len`, `dpi` | the number of a document (from 1), or 0 |
| `shem_open_with_password` | `ptr`, `len`, `dpi`, `password_ptr`, `password_len` | as `shem_open`, for an encrypted PDF whose UTF-8 password is in another input |
| `shem_page_count` | `doc` | the number of pages, or 0 for no such document |
| `shem_render` | `doc`, `page` | 1, or 0; renders page `page` (from 0) of the document |
| `shem_image_ptr`, `shem_image_width`, `shem_image_height` | `doc` | the RGBA of the last rendered page, and its size |
| `shem_close` | `doc` | nothing; frees the document and its image |
| `shem_error_ptr`, `shem_error_len` | none | the UTF-8 message of the last error |

```js
const { exports: shem } = await WebAssembly.instantiate(module, { shem: { stop: () => 0 } });
const ptr = shem.shem_alloc(pdf.length);
new Uint8Array(shem.memory.buffer, ptr, pdf.length).set(pdf);
const doc = shem.shem_open(ptr, pdf.length, 144);
shem.shem_free(ptr);
if (doc === 0) throw new Error(message(shem));
for (let page = 0; page < shem.shem_page_count(doc); page++) {
  if (shem.shem_render(doc, page) === 0) throw new Error(message(shem));
  const width = shem.shem_image_width(doc), height = shem.shem_image_height(doc);
  const rgba = new Uint8ClampedArray(shem.memory.buffer, shem.shem_image_ptr(doc), width * height * 4);
  show(new ImageData(rgba.slice(), width, height));
}
shem.shem_close(doc);
```

Here `message` reads `shem_error_len()` bytes at `shem_error_ptr()`.
`shem_alloc` returns 0 when the bytes cannot be allocated; the message is then `cannot allocate <len> bytes`.
`shem_render` checks only the page it renders, so the first page can be shown before the others are read.
The messages of errors are those that `shem render` prints.
The image stays valid until the next `shem_render` or `shem_close` of the document.
A panic would be a trap (`WebAssembly.RuntimeError`); then load a new instance.

Use the [relief adapter](wasm/relief.ts) with a separate Canvas to inspect an explicit height plate from the prepared proof.
`readProofRelief` copies the height plate and the optional varnish plate. `prepareReliefCanvas` supports drag rotation, wheel zoom, and front or oblique views.
The status callback reports the height multiplier and WebGL2 availability.
Relief shading and varnish highlights follow the lighting equations in [ADR 0097](docs/adr/0097-share-relief-lighting-rules-with-aleph.md).


### Preview a bound book

Use [the trim-box PDF adapter](wasm/book-pdf.ts) to open the body PDF and, optionally, a separate wraparound cover. Pass their pages to [the browser book preview](wasm/book-view.ts) with the binding direction and paper settings.
Rotate the closed book to inspect the spine, or move between the open book and a flat spread to see the gutter guides. The preview shows the source of the paper thickness and the difference between the supplied cover size and the expected size.

## Development

Install [adr-guard](https://github.com/tett23/adr-guard) v0.14.0 or later, and enable the git hooks in each clone.

```sh
cargo install --git https://github.com/tett23/adr-guard --tag v0.14.0
git config core.hooksPath .githooks
```

Run the tests with `cargo test`.

The macOS CI test build omits debug information and keeps debug assertions and integer overflow checks.
See [ADR 0100](docs/adr/0100-reduce-macos-ci-test-build-time.md).
Documentation-only pull requests use the document checks workflow and start no builds or tests. The [CI time budget](docs/budgets.md) includes time spent waiting for runners.

To test `shem.wasm`, build it with the Rust of `rust-toolchain.toml` and run the tests of Deno:

```sh
rustup toolchain install
rustup target add wasm32-unknown-unknown
sh scripts/ci/build-wasm.sh target/shem.wasm
SHEM_WASM=target/shem.wasm deno test --allow-read --allow-env wasm/test.ts
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for how changes are made.

## License

[MIT](LICENSE).
The JPEG decoder computes with the integer formulas of the Independent JPEG Group's libjpeg, written again here; see [NOTICE](NOTICE).
The bundled CJK CMaps are distributed under the [Adobe CMap Resources license](LICENSE-Adobe-CMaps.md).
The bundled glyph-name mappings are distributed under the [Adobe Glyph List license](LICENSE-Adobe-AGL.md).
The bundled Liberation fonts (Copyright (c) 2012 Red Hat, Inc.; digitized data copyright (c) 2010 Google Corporation) are distributed under the SIL Open Font License 1.1 ([fonts/liberation/LICENSE](fonts/liberation/LICENSE)).
The bundled Noto Sans CJK (Copyright 2014-2021 Adobe) and Noto Serif CJK (Copyright 2017-2024 Adobe) fonts are distributed under the SIL Open Font License 1.1 ([fonts/noto-cjk/LICENSE](fonts/noto-cjk/LICENSE)).
The bundled Noto Sans Devanagari, Noto Sans Bengali (Copyright 2022 and 2025 The Noto Project Authors), and Noto Naskh Arabic (Copyright 2022 The Noto Project Authors) fonts are distributed under the SIL Open Font License 1.1 ([fonts/noto/LICENSE](fonts/noto/LICENSE)).
The fonts add about 100 MB to the binary and to `shem.wasm`; the Devanagari, Bengali, and Arabic fonts are 0.89 MB of it.
