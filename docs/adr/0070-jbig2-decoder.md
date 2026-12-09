# ADR 0070: JBIG2Decode の復号器

Status: accepted-pending

## 文脈

`JBIG2Decode` は、1 ビットの画像を、文字の形の辞書と算術符号で圧縮するフィルタである。
スキャンした文書の PDF を小さくするために多く使われる。
shem は、今はこのフィルタをエラーにするか、`--on-unsupported mark` で代わりの表示にする（[ADR 0053](0053-mark-unrenderable-static-content.md)）。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 3a の復号器のうち、JBIG2 をこの ADR で決める。
依存を増やさない方針（CLAUDE.md）に従い、復号器を自前で書く。

## 調査した事項

- 最後のフィルタが `JBIG2Decode` なら、代わりの表示の対象の機能 `UnsupportedFeature::Jbig2` にする（[src/pdf/filter.rs:198](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/pdf/filter.rs#L198)）。
- ISO 32000-1:2008 の 7.4.7 は、PDF の中の JBIG2 から、ファイルの頭、ページの終わり、ファイルの終わりのセグメントを除くと定める（「The JBIG2 file header, end-of-page segments, and end-of-file segment shall not be used in PDF」）。
  画素の 0 と 1 をどちらの色とするかは、この節に書かれていない（Adobe の配る ISO 32000-1 の写しを `pdftotext` で文字にして読んだ）。
- 既存の実装は、どちらも JBIG2 の出力を反転して、PDF の画像の標本にしている。
  - pdf.js は、`data[i] ^= 0xff` で反転し、注釈で「JBIG2 had black as 1 and white as 0」と書く（[src/core/jbig2_stream.js:64-66](https://github.com/mozilla/pdf.js/blob/9e14d04fd95adefa7a56f01789fc9747cc87d60c/src/core/jbig2_stream.js#L64-L66)）。
  - MuPDF は、`s[x++] ^ 0xff` で反転する（[source/fitz/filter-jbig2.c:119](https://github.com/ArtifexSoftware/mupdf/blob/f44eecc482ae3949e1aead369e03984a12ba9f7f/source/fitz/filter-jbig2.c#L119)）。
- ITU-T T.88 の今の版は 2018 年 8 月のもので、色の拡張の Amendment 3（2011 年 5 月）は「superseded」とされている（https://www.itu.int/rec/T-REC-T.88 ）。
  2018 年の版の文は無料で配られておらず、セグメントの型の表は読んでいない。
- 「実装すること」の表のセグメントの型の番号は、pdf.js の `SegmentTypes` の表の添字と同じである（[src/core/jbig2.js:118-182](https://github.com/mozilla/pdf.js/blob/9e14d04fd95adefa7a56f01789fc9747cc87d60c/src/core/jbig2.js#L118-L182)）。
  規格の文では確かめていない。
- CCITT の G4（MMR）の復号は [ADR 0069](0069-ccittfax-decoder.md) で入れる。

## 実装すること

- PDF に埋め込む形（ISO 32000-2 7.4.7）を読む。ストリームは、ファイルの頭と、ページの終わりとファイルの終わりのセグメントを除いた、一つのページのセグメントの並びである（ページの情報のセグメントは含む）。`DecodeParms` の `JBIG2Globals` のストリームのセグメントを、先に読む。
- 次のセグメントを読む（ITU-T T.88 の番号）。

| セグメント | 扱い |
| --- | --- |
| 記号の辞書（0） | 算術符号と Huffman の両方。精細化と集約の符号化を含む |
| 文字の領域（4、6、7） | 算術符号と Huffman。精細化を含む |
| パターンの辞書（16） | 読む |
| ハーフトーンの領域（20、22、23） | 読む |
| 一般の領域（36、38、39） | 算術符号（テンプレート 0〜3、TPGDON）と MMR |
| 一般の精細化の領域（40、42、43） | 読む |
| ページの情報（48）、ページの終わり（49）、ストライプの終わり（50） | ページの大きさと、既定の画素と、合成の演算子を読む |
| 表（53） | 読む |
| プロファイル（52）、終わり（51）、拡張（62） | 読み飛ばす |
| この表に無い型（T.88 Amd.3 の色の拡張を含む） | `unsupported JBIG2 segment <番号>` のエラー |

- 中間の領域（4、20、36、40）は、後のセグメントが参照する。直接の領域（6、7、22、23、38、39、42、43）は、ページの画像に、セグメントの合成の演算子（OR、AND、XOR、XNOR、REPLACE）で重ねる。
- 算術符号の復号器（MQ-coder）は、整数だけで書く。JPEG 2000（[ADR 0071](0071-jpx-decoder.md)）と共有する。
- JBIG2 の画素は 1 が黒である。フィルタの出力は、これを反転し、DeviceGray の標本の 0 が黒になるようにする（「調査した事項」の pdf.js と MuPDF と同じ）。
- 大きさの上限は、ページの画像が伸長の上限（[ADR 0021](0021-limits-on-hostile-input.md)）、記号の数が 2^20、記号一つが 2^24 画素、参照の深さが 2^16 とし、超えれば `JBIG2 data too large` のエラーにする。
- 代わりの表示の対象から `JBIG2Decode` を除く。

## 実装しないこと

- JBIG2 のファイル形式（ファイルの頭を持つもの）。PDF の中では使わない。
- 色の拡張（T.88 Amd.3）と、表に無いセグメントの型。

## 不変条件

- `I1`: 同じ 1 ビットの画像を、一般の領域の算術符号、MMR、文字の領域で符号化して復号すると、元の標本と同じになる。
- `I2`: `JBIG2Globals` のセグメントを本体に移しても、復号した標本は同じである。
- `I3`: 復号は、上限を超える前に止まる。
- `I4`: `JBIG2Decode` を使わない PDF の出力は、今と同じである。
- `I5`: 実装することの表に無い型のセグメントは、決まった文のエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 1 × 1 の黒、一般の領域、テンプレート 0 | 黒一つ | `I1` |
| TPGDON の真の行の続く画像 | 元と同じ | `I1` |
| MMR の一般の領域 | 元と同じ | `I1` |
| 記号の辞書と文字の領域、Huffman | 元と同じ | `I1` |
| 精細化を使う文字の領域 | 元と同じ | `I1` |
| ハーフトーンの領域 | 元と同じ | `I1` |
| `JBIG2Globals` の有無 | 同じ | `I2` |
| 2^20 + 1 個の記号 | エラー | `I3` |
| 型 54 のセグメント（表に無い型） | `unsupported JBIG2 segment 54` | `I5` |

## 受けいれ条件

- `A1`: ITU-T が配る JBIG2 の適合の試験のデータを復号し、試験の画像と比べる。
  データの入手と置き場所はライセンスを確かめてから決め、置けなければテストの中に符号器を書く。
- `A2`: `jbig2enc` で、汎用の領域と記号の辞書で符号化した PDF を手で作り、描いた画像を元の画像と比べる（手で確かめる）。

## テスト設計

テストの名前は `adr0070_i1_…` の形とする。
`I4` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: `A1` のデータと、テストの中の MQ-coder の符号器で作ったデータで確かめる。
- `I2`: 同じデータを二つの置き方で PDF にして描き比べる。
- `I3`: 上限を超える辞書を作って、エラーと確保の量を確かめる。
- `I5`: 表に無い型のセグメントを持つデータで、エラーの文を確かめる。
- `I4`: 既存のゴールデンを通す。
- `A2`: 手で確かめる。

## 前の ADR の変更と仕様書の更新

- [ADR 0053](0053-mark-unrenderable-static-content.md) の代わりの表示の対象から `JBIG2Decode` を除く。
  採択の後に、[ADR 0053](0053-mark-unrenderable-static-content.md) のステータスに記録する。
- 仕様書の「静的コンテンツの代替表示」とフィルタの節を書き直す。

## トレードオフ

- 画素の白黒の向きと、セグメントの型の番号の根拠は、規格の文ではなく、pdf.js と MuPDF の実装である。

- 復号器が大きい（セグメントの種類が多い）。PDF で使う範囲のすべてを入れ、一部だけを入れて描けない PDF を残すことを避ける。
- MQ-coder を JPEG 2000 と共有するので、片方の直しがもう片方の出力を変えうる。両方のテストで守る。

## 参考文献

- [ADR 0021](0021-limits-on-hostile-input.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0053](0053-mark-unrenderable-static-content.md)
- [ADR 0069](0069-ccittfax-decoder.md)
- [ADR 0071](0071-jpx-decoder.md)
- ISO 32000-1:2008 7.4.7（JBIG2Decode）
- ISO 32000-2:2020 7.4.7（JBIG2Decode）
- pdf.js（[mozilla/pdf.js](https://github.com/mozilla/pdf.js) 9e14d04）
- MuPDF（[ArtifexSoftware/mupdf](https://github.com/ArtifexSoftware/mupdf) f44eecc）
- ITU-T T.88（2018）
