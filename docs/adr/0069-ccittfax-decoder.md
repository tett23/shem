# ADR 0069: CCITTFaxDecode の復号器

Status: accepted-pending

## 文脈

`CCITTFaxDecode` は、ファクスの G3 と G4 の符号で 1 ビットの画像を圧縮するフィルタである。
スキャンした文書の PDF に多く出る。
shem は、今はこのフィルタをエラーにするか、`--on-unsupported mark` で代わりの表示にする（[ADR 0053](0053-mark-unrenderable-static-content.md)）。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 3a の復号器のうち、CCITT をこの ADR で決める。
依存を増やさない方針（CLAUDE.md）に従い、復号器を自前で書く。

## 調査した事項

- 最後のフィルタが `CCITTFaxDecode` なら、代わりの表示の対象の機能 `UnsupportedFeature::CcittFax` にする（[src/pdf/filter.rs:196-197](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/pdf/filter.rs#L196-L197)、[src/error.rs:22-27](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/error.rs#L22-L27)）。
- 代わりの表示の対象は、最後のフィルタが `CCITTFaxDecode`、`JBIG2Decode`、`JPXDecode` の画像と、`ShadingType` 4〜7 である（[docs/specifications.md](../specifications.md) の「静的コンテンツの代替表示」）。

## 実装すること

- `CCITTFaxDecode` を、ほかのフィルタと同じくフィルタの連なりのどこでも読む。
- `DecodeParms` の項目を読む。

| 項目 | 既定 | 扱い |
| --- | --- | --- |
| `K` | 0 | 負なら G4（T.6）、0 なら G3 の一次元（T.4 MH）、正なら G3 の二次元（T.4 MR） |
| `Columns` | 1728 | 1 以上 2^16 以下 |
| `Rows` | 0 | 0 なら、データの終わりか `EndOfBlock` までの行 |
| `EndOfLine` | false | 行の頭の EOL の符号を求める |
| `EncodedByteAlign` | false | 行（G4 では各行）の頭をバイトの境界に合わせる |
| `EndOfBlock` | true | EOFB（G4）か RTC（G3）で終える |
| `BlackIs1` | false | false なら 0 を黒とする |
| `DamagedRowsBeforeError` | 0 | 壊れた行を、前の行の写しにする数。`EndOfLine` が true で `K` が 0 以上のときだけ効く |

- 復号は、白と黒の連の長さの Huffman 表（T.4 の表 1〜3）と、二次元の符号（垂直、水平、パス）を、整数だけで読む。
- 壊れた行は、`EndOfLine` が true で `K` が 0 以上なら、次の EOL まで読み飛ばし、`DamagedRowsBeforeError` の数までは前の行を写す。
  超えるか、この条件に当たらなければ、`corrupt CCITT data at row <行>` のエラーにする。
- 出力の行の数は、`Rows` が正なら `Rows` と画像の `Height` の小さいほう、0 なら `Height` とする。
  足りない行は白で埋める。
- 復号の結果の大きさは、伸長の上限（[ADR 0021](0021-limits-on-hostile-input.md)）に数える。
- 代わりの表示の対象から `CCITTFaxDecode` を除く（このフィルタの画像は描く）。

## 実装しないこと

- T.4 の非圧縮のモード（拡張の符号）。現れれば `unsupported CCITT uncompressed mode` のエラーにする。
- T.85（JBIG1）。

## 不変条件

- `I1`: G4 で符号化した画像を復号すると、元の 1 ビットの標本と同じになる。
- `I2`: 同じ画像を G3 の MH、MR、G4 で符号化しても、復号した標本は同じである。
- `I3`: `BlackIs1` を反転すると、復号した標本は反転する。
- `I4`: 復号は、出力の大きさの上限（[ADR 0021](0021-limits-on-hostile-input.md)）を超える前に止まる。
- `I5`: `CCITTFaxDecode` を使わない PDF の出力は、今と同じである。
- `I6`: 出力の行の数は、`Rows` が正なら `Rows` と `Height` の小さいほう、0 なら `Height` で、データの足りない行は白である。
- `I7`: `EndOfLine true`、`K` が 0 以上の壊れた行は、`DamagedRowsBeforeError` の数までは前の行の写しになり、超えればエラーになる。
- `I8`: 非圧縮のモードは、決まった文のエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 1 × 1 の白、G4 | 白一つ | `I1` |
| `Columns 1728` の全面の黒、G4 | 黒 | `I1` |
| 同じ画像の MH、MR、G4 | 同じ標本 | `I2` |
| `EncodedByteAlign true` の MH | 読める | `I2` |
| `EndOfBlock false`、`Rows 10`、`Height 20` | 10 行と、白の 10 行 | `I6` |
| `Rows 0`、`Height` より短いデータ | 足りない行は白 | `I6` |
| `K 0`、`EndOfLine true`、壊れた行、`DamagedRowsBeforeError 1` | 前の行を写す | `I7` |
| `K 0`、`EndOfLine true`、壊れた行が二つ、`DamagedRowsBeforeError 1` | `corrupt CCITT data at row <行>` | `I7` |
| `K -1`、壊れた行 | `corrupt CCITT data at row <行>` | `I7` |
| 非圧縮のモード | `unsupported CCITT uncompressed mode` | `I8` |
| 伸長の上限を超える `Columns × Rows` | エラー | `I4` |

## 受けいれ条件

- `A1`: テストの中に、T.4 と T.6 の符号器を別に書き、乱数の画像を符号化して復号し、元と比べる。
- `A2`: libtiff の `tiffcp -c g3`、`-c g4` で作った TIFF の符号の部分を `tests/fixtures/ccitt/` に置き、復号して、元の画像の 1 ビットの標本と比べる（作るのは手で、テストは自動）。

## テスト設計

テストの名前は `adr0069_i1_…` の形とする。
`I5` のほかは、実装の前に書いて失敗を確かめる。

- `I1`、`I2`、`I3`: `A1` の符号器で乱数の画像を作る。
- `I4`: 上限を超える大きさの辞書を作って、エラーと確保の量を確かめる。
- `I6`、`I7`、`I8`: 境界の表の行のデータを `A1` の符号器で作って確かめる。
- `I5`: 既存のゴールデンを通す。

## 前の ADR の変更と仕様書の更新

- [ADR 0053](0053-mark-unrenderable-static-content.md) の代わりの表示の対象から `CCITTFaxDecode` を除く。
  採択の後に、[ADR 0053](0053-mark-unrenderable-static-content.md) のステータスに記録する。
- 仕様書の「静的コンテンツの代替表示」とフィルタの節を書き直す。

## トレードオフ

- 壊れたデータを前の行の写しで埋めるので、壊れた PDF も途中まで描く。`DamagedRowsBeforeError` の数で、PDF の書き手が決めた範囲だけにする。

## 参考文献

- [ADR 0021](0021-limits-on-hostile-input.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0053](0053-mark-unrenderable-static-content.md)
- ISO 32000-2:2020 7.4.6（CCITTFaxDecode）
- ITU-T T.4（2003）、T.6（1988）
