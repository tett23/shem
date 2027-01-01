# ADR 0066: ICC のプロファイルによる色の変換とレンダリングインテント

Status: superseded [{"by":["docs/adr/0149-look-image-colors-up-in-a-direct-mapped-table.md"],"part":"変換（画像の表）"}]

## 文脈

shem は、`ICCBased` の色空間のプロファイルを読まず、`N` で DeviceGray、RGB、DeviceCMYK に読み替える（[ADR 0027](0027-images-and-figures.md)）。
汎用の PDF では、写真や図版が sRGB 以外の RGB や、印刷向けの CMYK のプロファイルで書かれる。
読み替えでは、そうした色が大きくずれる。
メンテナーは、行列と TRC の形と、LUT の形の両方を、自前で固定小数点で実装すると決めた（2026-12-09）。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 3e にあたる。

## 調査した事項

- `ICCBased` は `N` が 1、3、4 のものだけを読み、ほかは `unsupported ICCBased with N <値>` のエラーにする（[src/color.rs:259](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/color.rs#L259)）。
- `Alternate` と `Range` は読まない（[docs/specifications.md](../specifications.md) の「色」）。
- Golem の `tests/fixtures/golem/figures.pdf` は、`ICCBased 46 0 R`（RGB）を 8 か所で、`ICCBased 37 0 R`（灰色、`/N 1`）を 1 か所で使う（`grep -a -o` の行の数で数えた）。ほかの fixture は `ICCBased 37 0 R` を使わない。
- obj 37 の灰色のプロファイルの `kTRC` は、`curv` の冪 0x0233 / 256 ≈ 2.199 である（プロファイルを伸長して読んだ）。
  この冪で線形にして sRGB の階調にかけると、今の `(v, v, v)` との差は、v = 0〜255 で −9 から +2 になる（作業用のスクリプトで計算した）。
- 固定小数点の冪の関数は [ADR 0065](0065-color-spaces-and-pdf-functions.md) で入れる。

## 実装すること

### プロファイルを読む

- ICC.1 の v2 と v4 のプロファイルを読む。
  - 色空間（`colorSpace`）は Gray、RGB、CMYK、Lab、PCS は XYZ と Lab を読む。
  - 入力の向きのタグ（`A2B0`、`A2B1`、`A2B2`）、または行列と TRC（`rXYZ`、`gXYZ`、`bXYZ`、`rTRC`、`gTRC`、`bTRC`）、または灰色の TRC（`kTRC`）を使う。
  - LUT の型は `lut8Type`、`lut16Type`、`lutAtoBType` を読む。
  - 曲線は `curveType`（表と冪）と `parametricCurveType`（関数の型 0〜4）を読む。
  - `wtpt` と `chad` を読む。
- 読めないプロファイル（壊れたもの、上のどれも持たないもの、`N` と色空間が合わないもの）は、`Alternate` があればそれを、無ければ今の `N` による読み替えを使う。どちらを使ったかは、[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) の警告の形で、内容 `unreadable ICC profile in object <番号>` として書く。
  ライブラリと wasm は、この警告を返さない。
- プロファイルは、ストリームへの参照ごとに一度だけ読み、変換を作って共有する。プロファイルの大きさは 2^24 バイトまで、CLUT の格子点は 2^24 個までとし（33 格子の 4 次元の 1,185,921 個を含む）、超えれば読めないプロファイルとして扱う。

### 変換

- 変換の先は、shem の中に持つ sRGB（IEC 61966-2-1）の行列と階調とする。PCS の D50 から、sRGB の D65 への順応は Bradford とする。
- 計算は固定小数点で行う。曲線の表と CLUT は多重線形補間（3 次元の CLUT は三線形、4 次元は四線形）とする。冪と媒体の白の計算は、[ADR 0065](0065-color-spaces-and-pdf-functions.md) の関数を使う。
- レンダリングインテント（`ri`、`ExtGState` の `RI`、画像の `Intent`）で `A2B` のタグを選ぶ。`Perceptual` は `A2B0`、`RelativeColorimetric` は `A2B1`、`Saturation` は `A2B2`、`AbsoluteColorimetric` は `A2B1` に媒体の白による補正を掛けたものとする。タグが無ければ `A2B0`、それも無ければ行列と TRC を使う。
- `UseBlackPtComp`（[ADR 0064](0064-graphics-state-dictionaries-and-device-parameters.md)）は、黒点の補正として読む。
  `/ON` なら、PCS の黒をプロファイルの黒点から D50 の黒に写す。
  `/OFF` と `/Default` は写さない。
- 一つの色の変換は、入力の成分から 8 ビットの RGB までの関数で、同じ入力に同じ出力を返す。画像では、入力の組ごとの結果を表に持ち、同じ組を二度求めない（表は画像ごとに 2^16 項目まで）。

### 出力インテント

- 文書の `OutputIntents` は、今は使わない。DeviceCMYK は、今のとおり [ADR 0005](0005-device-colors-and-cmyk-conversion.md) の式で変換する。

## 実装しないこと

- 出力インテントによる DeviceCMYK と DeviceRGB の変換。
- 色域外の警告や、ソフトプルーフ。
- `B2A` のタグ（出力の向き）を使う変換。sRGB への変換は shem の行列で行う。
- ICC v5（iccMAX）のプロファイル。

## 不変条件

- `I1`: プロファイルが sRGB（IEC 61966-2-1 の行列と階調）なら、`ICCBased` の RGB の色は、今の読み替えの色と 1 以内で合う。
- `I2`: 灰色のプロファイルで階調が `γ = 1` なら、出力の灰色は、入力の灰色に sRGB の階調を掛けたものと 1 以内で合う。
- `I3`: 読めないプロファイルは、`Alternate` か今の読み替えで描き、エラーにしない。
- `I4`: 同じ色と同じプロファイルとインテントには、どの機械でも同じ RGB を返す。
- `I5`: `ICCBased` を使わない PDF の出力は、今と同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| sRGB の v2 プロファイル | 今と 1 以内 | `I1` |
| sRGB の v4 プロファイル（`para`） | 今と 1 以内 | `I1` |
| `γ = 1` の灰色のプロファイル | sRGB の階調と 1 以内 | `I2` |
| `lut16Type` の CMYK のプロファイル、`Perceptual` | `A2B0` で変換 | `I4` |
| `lutAtoBType` の CMYK、`RelativeColorimetric` | `A2B1` で変換 | `I4` |
| `A2B2` の無いプロファイル、`Saturation` | `A2B0` で変換 | `I4` |
| 壊れたプロファイル、`Alternate` あり | `Alternate` で描く | `I3` |
| 壊れたプロファイル、`Alternate` なし | `N` で読み替える | `I3` |
| 2^24 + 1 バイトのプロファイル | 読めないものとして扱う | `I3` |
| DeviceCMYK だけの PDF | 今と同じ | `I5` |

## 受けいれ条件

- `A1`: 境界の表のプロファイルを、テストの中で作るか、自由なライセンスで配られているものを `tests/fixtures/icc/` に置いて、テストで確かめる。
- `A2`: Golem の fixture を描き、`ICCBased` の画像を持つページだけが変わることを確かめる。
  変わった画素は、RGB のプロファイル（obj 46）の画像では 1 以内、灰色のプロファイル（obj 37）の画像では 9 以内とする（手で確かめる。手順はテスト設計）。
- `A3`: 印刷向けの CMYK のプロファイルを持つ PDF を手で作り、PDFKit の描画と並べて、色が近いことを目で確かめる（手で確かめる）。

## テスト設計

テストの名前は `adr0066_i1_…` の形とする。
`I5` のほかは、実装の前に書いて失敗を確かめる。

- `I1`、`I2`: 乱数の入力で比べる。
- `I3`: 境界の表の壊れた行の PDF を描く。
- `I4`: 同じ入力を二度変換して比べ、テストに書いた表の値とも比べる。
- `I5`: 既存のゴールデンのうち、`ICCBased` を使わないものを通す。
- `A2`: main とブランチのリリースビルドで Golem の fixture を描き、`shem diff` で差の画素の最大を数える。
- `A3`: 手で確かめる。

## 前の ADR の変更と仕様書の更新

- [ADR 0027](0027-images-and-figures.md) の「`ICCBased` を `N` で読み替える」決まりを、この ADR で置き換える。
  採択の後に、[ADR 0027](0027-images-and-figures.md) のステータスに記録する。
- 仕様書の「色」の節の `ICCBased` の項目を書き直す。

## トレードオフ

- Golem の PDF の `ICCBased` の画像の色が変わる。RGB のプロファイルでは最大で 1、γ ≈ 2.2 の灰色のプロファイルでは最大で 9 である。
  灰色の差は、今の読み替えがプロファイルの階調を無視していたことによるもので、変換の後の色がプロファイルの意図に合う。
  ゴールデンを作りなおす。
- 出力インテントを使わないので、PDF/X の DeviceCMYK は、印刷の見本の色とは違う。今の [ADR 0005](0005-device-colors-and-cmyk-conversion.md) の式を保ち、出力を変えない。
- CMM を自前で書くので、Little CMS などとは最下位で違うことがある。決定性を優先する。

## 参考文献

- [ADR 0005](0005-device-colors-and-cmyk-conversion.md)
- [ADR 0027](0027-images-and-figures.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0064](0064-graphics-state-dictionaries-and-device-parameters.md)
- [ADR 0065](0065-color-spaces-and-pdf-functions.md)
- ICC.1:2022（v4.4）、ICC.1:2001-04（v2）
- IEC 61966-2-1:1999（sRGB）
- ISO 32000-2:2020 8.6.5.5（ICCBased）
