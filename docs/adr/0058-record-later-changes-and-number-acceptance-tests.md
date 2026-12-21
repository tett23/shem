# ADR 0058: 後の ADR による変更の記録と、受けいれ条件のテストの番号

Status: accepted

## 文脈

2026-12-08 に、main の 535914c を ADR 違反の観点で監査した（Claude Code の `auditor`、リポジトリ全体）。
記録のファイルは書かず、結果はチャットに返した。
監査は、コードの誤りではなく、ADR とテストの記録の欠けを見つけた。
欠けは二種類ある。

- **変更の記録の欠け：** 後の ADR が前の ADR の決まりを変えたのに、前の ADR のステータスに `superseded` の記録が無い。前の ADR の文は、今の実装と食い違ったまま残る。
- **テストの番号の欠け：** 自動で確かめる受けいれ条件に、その番号を名前に持つテストが無い。[dotfiles ADR 0124](https://github.com/tett23/dotfiles/blob/master/docs/adr/0124-invariant-and-test-naming.md) の決まり（テストの名前に不変条件と受けいれ条件の番号を入れる）に合わない。

この ADR で「自動で確かめる受けいれ条件」は、その ADR のテスト設計に、番号を添えた手で確かめる手順が無い受けいれ条件をいう。

## 調査した事項

### 変更の記録の欠け

監査の根拠を、ADR とテストを読みなおして確かめた。

| 前の ADR | 節 | 食い違う決まり | 変えた ADR | 今の実装を示すテスト |
| --- | --- | --- | --- | --- |
| [ADR 0003](0003-paths-fill-stroke-and-antialiasing.md)（`accepted`） | 「実装すること」の「線」（63 行目）と「テスト設計」の「線」（106 行目） | 角を保たない CTM の線はエラーにする | [ADR 0027](0027-images-and-figures.md)（69 行目、118 行目） | `src/render/affine_tests.rs:114` の `a_skew_draws_a_slanted_line` |
| [ADR 0004](0004-glyph-outlines-cid-mapping-and-vertical-writing.md)（`superseded`、0055 の記録なし） | 「フォントの資源」（46 行目）と「文字の描画」（129 行目） | `FontFile3` の `OpenType` はエラーにする | [ADR 0055](0055-render-embedded-opentype-fonts.md) | `src/font/tests/opentype.rs:375` の `adr0055_i1_a1_cid_cff_uses_either_the_charset_or_the_original_gids` |
| [ADR 0005](0005-device-colors-and-cmyk-conversion.md)（`accepted`） | 「演算子」（38 行目、63 行目） | `cs` の名前が `DeviceGray`、`DeviceRGB`、`DeviceCMYK` ならエラーにする | [ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md)（41 行目） | `src/render/affine_tests.rs:277` の `adr0038_i2_device_colors_and_restore` |
| [ADR 0025](0025-strokes-of-paths-with-round-caps-and-dashes.md)（`superseded`、0027 の記録なし） | 「キャンバスの外」（94 行目）、「検査」（103 行目）、「実装しないこと」（117 行目） | 角を保たない CTM の `S` はエラーにする | [ADR 0027](0027-images-and-figures.md)（69 行目） | `a_skew_draws_a_slanted_line` |
| [ADR 0028](0028-details-left-open-by-images-and-figures.md)（`accepted`） | 「線」（30 行目） | `2 Tr` の字の線は、角を保たない CTM ではエラーにする | [ADR 0040](0040-position-text-and-render-its-outlines.md)（29 行目） | なし（下の注を見よ） |

[ADR 0005](0005-device-colors-and-cmyk-conversion.md) の「演算子」は `Pattern` の名前もエラーにするとしているが、[ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md) が変えたのは三つの Device の名前だけである。
`Pattern` には今もコードに特別な扱いが無く、資源に無い名前として `no such color space in the resources` のエラーになる（`rg -n 'Pattern' src` は何も出さない）。

[ADR 0028](0028-details-left-open-by-images-and-figures.md) については、監査が動かしたテスト（`src/render/text_tests.rs:112` の `adr0040_i2_stroking_text_honors_an_affine_ctm_and_hairlines`）が、幅 0 の線の `1 Tr` だけを描いている。
[ADR 0028](0028-details-left-open-by-images-and-figures.md) が述べる、幅が 0 でない `2 Tr` の字は、まだ確かめていない。

監査は、[ADR 0002](0002-pdf-subset-and-out-of-scope-input.md) から 0031 の全行の突き合わせを終えていない。
同じ型の欠けがほかにある可能性がある。

### テストの番号の欠け

監査は、`src` と `tests` の `fn adr<NNNN>_…` 201 件を集め、[ADR 0033](0033-draw-golem-gradient-shadings.md) から 0055 の番号と突き合わせた（`grep -rn 'fn adr' src tests | wc -l` で 201）。
201 件はどれも決まりの形に合い、`cargo test --no-fail-fast` ですべて通った。
精読で、手で確かめる受けいれ条件も含めて突き合わせなおした。
自動で確かめる受けいれ条件で、番号を持つテストが無いものは次のとおりである。

- **内容を確かめる条件：**
  - [ADR 0036](0036-read-pdf-cross-reference-streams-and-updates.md) `A2`
  - [ADR 0037](0037-read-marked-content-and-compatibility-sections.md) `A1`、`A2`
  - [ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md) `A2`
  - [ADR 0040](0040-position-text-and-render-its-outlines.md) `A1`
  - [ADR 0055](0055-render-embedded-opentype-fonts.md) `A2` の後半（ネイティブ版と Wasm 版の画素の一致）
- **既存の画像が変わらないことを確かめる条件：** [ADR 0040](0040-position-text-and-render-its-outlines.md) `A3`、0041 `A2`、0042 `A2`、0045 `A2`、0046 `A3`、0047 `A2`、0048 `A2`、0049 `A2`、0050 `A2`、0051 `A2`、0052 `A2`、0054 `A2`、0055 `A2` の前半。

[ADR 0033](0033-draw-golem-gradient-shadings.md) の `A1`、`A2`、[ADR 0046](0046-load-predefined-cjk-cmaps.md) の `A2`、[ADR 0047](0047-render-embedded-simple-truetype-fonts.md) の `A3` にも番号を持つテストは無いが、どれもテスト設計に番号を添えた手で確かめる手順があるので、この一覧に入れない。

内容を確かめる条件のうち、[ADR 0040](0040-position-text-and-render-its-outlines.md) `A1`（文字の演算子を使った出力が、同じ文字を `Tm` で一字ずつ置いた出力と一致する）は、すでに `src/render/text_tests.rs:18` の `adr0040_i1_positioning_uses_separate_line_and_glyph_positions` が確かめている。
このテストは、文字の演算子で置いた画像と、`Tm` で一字ずつ置いた画像を比べている。

[ADR 0055](0055-render-embedded-opentype-fonts.md) `A2` の後半は、`wasm/test.ts` に OpenType のテストが無く、`tests/fixtures` に OpenType の PDF も無い。

既存の画像が変わらないことは、次のテストが確かめている。

- `tests/golden.rs` の `goldens`（37 行目）、`goldens_of_the_strokes`（66 行目）、`goldens_of_the_figures`（99 行目）、`complex_fixtures_are_the_same_bytes`（127 行目）。ゴールデンの PNG か SHA-256 の一覧と、バイト列を比べる。
- `tests/kanikosen.rs` の `every_image_is_the_same_bytes_as_before`（24 行目）。SHA-256 の一覧と、バイト列を比べる。

`tests/golem_fixtures.rs` の `every_page_renders` は、描いたページが白一色でないことだけを確かめ、バイト列は比べない。

[ADR 0034](0034-sequence-static-pdf-rendering.md) は実装の順を決める ADR で、`I1` から `I3`、`A1`、`A2` に番号を持つテストが無い。
テスト設計は、`I1`、`I2`、`A1` をこの提案のレビューで確かめ、`I3` と `A2` を各段の実装用の ADR のテストに落とし込むとしている。

## 実装すること

### 変更の記録

次の ADR のステータスに、変更の記録を足す。
五つの ADR には `kind` を省いた記録（`replace`）を、[ADR 0034](0034-sequence-static-pdf-rendering.md) には `note` の記録を足す。

| ADR | 足す記録 |
| --- | --- |
| [ADR 0003](0003-paths-fill-stroke-and-antialiasing.md) | `{"part":"線（角を保たない CTM の線のエラー）","by":["docs/adr/0027-images-and-figures.md"]}`。ステータスは `accepted` から `superseded [...]` になる |
| [ADR 0004](0004-glyph-outlines-cid-mapping-and-vertical-writing.md) | `{"part":"フォントの資源と文字の描画（FontFile3 の OpenType のエラー）","by":["docs/adr/0055-render-embedded-opentype-fonts.md"]}` |
| [ADR 0005](0005-device-colors-and-cmyk-conversion.md) | `{"part":"演算子（cs の Device の名前のエラー）","by":["docs/adr/0038-draw-pdf-path-aliases-and-device-colors.md"]}`。ステータスは `accepted` から `superseded [...]` になる |
| [ADR 0025](0025-strokes-of-paths-with-round-caps-and-dashes.md) | `{"part":"キャンバスの外、検査、実装しないこと（角を保たない CTM の S のエラー）","by":["docs/adr/0027-images-and-figures.md"]}` |
| [ADR 0028](0028-details-left-open-by-images-and-figures.md) | `{"part":"線（2 Tr の字の角を保たない CTM でのエラー）","by":["docs/adr/0040-position-text-and-render-its-outlines.md"]}`。ステータスは `accepted` から `superseded [...]` になる |
| [ADR 0034](0034-sequence-static-pdf-rendering.md) | `{"part":"不変条件と受けいれ条件","by":[],"kind":"note","note":"I1、I2、A1 は提案のレビューで、I3 と A2 は各段の実装用 ADR のテストで確かめる（ADR 0058）"}` |

[ADR 0028](0028-details-left-open-by-images-and-figures.md) の記録は、幅が 0 でない `2 Tr` の字を角を保たない CTM で描くテストを書き、描けることを確かめてから足す。
描けずにエラーになれば、[ADR 0028](0028-details-left-open-by-images-and-figures.md) の記録は足さず、[ADR 0040](0040-position-text-and-render-its-outlines.md) との食い違いとして別の ADR にする。

### テストの番号

- 内容を確かめる条件は、条件ごとに、番号を名前に持つテストを持つようにする。
  今ある無番号のテストが同じことを確かめていれば、新しいテストを書かずに、そのテストの名前に番号を足す。
  無ければ、テストを書く。
- [ADR 0040](0040-position-text-and-render-its-outlines.md) `A1` は、`adr0040_i1_positioning_uses_separate_line_and_glyph_positions` の名前を `adr0040_i1_a1_positioning_uses_separate_line_and_glyph_positions` に変える。
- [ADR 0055](0055-render-embedded-opentype-fonts.md) `A2` の後半は、TrueType の輪郭を含む OpenType と、CFF 1 の輪郭を含む OpenType の PDF を fixture に足す。
  `wasm/test.ts` に、ネイティブ版と Wasm 版の画素が一致することを確かめるテストを書き、名前を `ADR 0055 A2: …` とする。
- 既存の画像が変わらないことを確かめる条件は、一つの番号付きのテストにまとめる。
  - 上に挙げた五つのテストの比べる手順を、`tests/common` の関数に移す。
  - `tests/golden.rs` に、その関数を順に呼ぶテストを一つ置く。名前は `adr0040_a3_adr0041_a2_adr0042_a2_adr0045_a2_adr0046_a3_adr0047_a2_adr0048_a2_adr0049_a2_adr0050_a2_adr0051_a2_adr0052_a2_adr0054_a2_adr0055_a2_existing_images_are_unchanged` とする。
  - 五つの元のテストは消す（同じ比べる手順を二度走らせないため）。
  - ゴールデンを作りなおす仕組み（`update`）は変えない。

### 文書

- 仕様とロードマップに変える文は無い（今の振る舞いは、すでに後の ADR のとおりに書いてある）。

## 実装しないこと

- [ADR 0002](0002-pdf-subset-and-out-of-scope-input.md) から 0031 の全行の突き合わせ。この ADR は、監査が見つけた変更の記録の欠けだけを直す。ほかの欠けは、次の監査で見つけてから直す。
- コードの振る舞いを変えること。

## 不変条件

- `I1`: [ADR 0003](0003-paths-fill-stroke-and-antialiasing.md)、[ADR 0004](0004-glyph-outlines-cid-mapping-and-vertical-writing.md)、[ADR 0005](0005-device-colors-and-cmyk-conversion.md)、[ADR 0025](0025-strokes-of-paths-with-round-caps-and-dashes.md) の、上の表の節は、それぞれのステータスの変更の記録で、変えた ADR を指す。
- `I2`: [ADR 0028](0028-details-left-open-by-images-and-figures.md) の「線」は、幅が 0 でない `2 Tr` の字を角を保たない CTM で描くテストが通るときに限り、ステータスの変更の記録で [ADR 0040](0040-position-text-and-render-its-outlines.md) を指す。
- `I3`: [ADR 0033](0033-draw-golem-gradient-shadings.md) から 0055 の、自動で確かめる受けいれ条件は、どれも、その番号を名前に持つテストを少なくとも一つ持つ。名前は、識別子の形（`adr<NNNN>_a<番号>`）か文字列の形（`ADR <NNNN> A<番号>:`）とし、`src`、`tests`、`wasm` のどれかにある。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `adr-guard trace docs/adr/0003-…` | [ADR 0027](0027-images-and-figures.md) が出る | `I1` |
| `adr-guard trace docs/adr/0005-…` | [ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md) が出る | `I1` |
| 幅 1 の `2 Tr` の字を `1 0 0.5 1 0 0 cm` の下で描く | 描ける。[ADR 0028](0028-details-left-open-by-images-and-figures.md) の記録を足す | `I2` |
| [ADR 0033](0033-draw-golem-gradient-shadings.md) から 0055 の自動の受けいれ条件の番号と、テストの名前の一覧 | 名前に無い番号は 0 個 | `I3` |

## 受けいれ条件

- `A1`: `adr-guard check-status` と `adr-guard links` が終了コード 0 で終わる。
- `A2`: `cargo test --locked` と、`wasm/test.ts` の Deno のテストがすべて通る。[ADR 0055](0055-render-embedded-opentype-fonts.md) `A2` の後半のテストは、ネイティブ版と Wasm 版の画素が一致することを確かめる。

## テスト設計

- `I1`: 実装の後に、`adr-guard trace` で四つの ADR の修正の連なりを出し、表の変えた ADR が出ることを確かめる（手で確かめる）。
- `I2`: `adr0058_i2_a_wide_text_stroke_under_a_skew_is_drawn` を書く。幅 1 の線の `2 Tr` の字を `1 0 0.5 1 0 0 cm` の下で描き、エラーにならず、字の外に線の画素があることを確かめる。
- `I3`: 受けいれ条件の番号を ADR から集め、識別子の形と文字列の形の名前を `src`、`tests`、`wasm` から集めて比べるスクリプトを、実装の後に一度動かし、自動の条件で欠けが 0 個であることを確かめる（手で確かめる。スクリプトはコミットしない）。
- `A1`: `adr-guard check-status` と `adr-guard links` を動かす。
- `A2`: `cargo test --locked` と `deno test` を動かす。[ADR 0055](0055-render-embedded-opentype-fonts.md) `A2` の後半のテストは、実装の前に書いて、fixture が無いことで失敗することを確かめる。

## トレードオフ

- 既存の画像が変わらないことを確かめるテストの名前が長くなる。条件ごとに別のテストを置くと、同じ比べる手順を十三回走らせることになり、CI の 300 秒の予算（[ADR 0056](0056-budget-ci-latency.md)）を圧迫する。
- 五つのテストを一つにまとめるので、失敗したときに、どの fixture で失敗したかは、テストの名前ではなく失敗の文で見る。
- [ADR 0002](0002-pdf-subset-and-out-of-scope-input.md) から 0031 の欠けを残す。すべてを突き合わせるには、監査をもう一度、範囲を広げて行う必要がある。

## 参考文献

- [dotfiles ADR 0124](https://github.com/tett23/dotfiles/blob/master/docs/adr/0124-invariant-and-test-naming.md)（番号とテストの名前）
- [tett23/adr-guard ADR 0025](https://github.com/tett23/adr-guard/blob/v0.13.1/docs/adr/0025-extend-canonical-status-amendments.md)（変更の記録の配列）
