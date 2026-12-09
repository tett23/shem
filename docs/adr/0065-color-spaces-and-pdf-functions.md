# ADR 0065: 色空間と PDF の関数

Status: accepted-pending

## 文脈

shem は、DeviceGray、DeviceRGB、DeviceCMYK、`ICCBased`（`N` で Device の色に読み替える）、限られた Separation と、画像の Indexed を読む（[ADR 0005](0005-device-colors-and-cmyk-conversion.md)、[0027](0027-images-and-figures.md)、[0038](0038-draw-pdf-path-aliases-and-device-colors.md)）。
汎用の PDF には、CalGray、CalRGB、Lab、DeviceN、塗りの Indexed、一般の Separation と、型 0 と 4 の関数がよく出る。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 2d にあたる。
ICC のプロファイルによる変換は [ADR 0066](0066-icc-color-management-and-rendering-intents.md)、パターンの色空間は [ADR 0072](0072-shadings-and-patterns.md) で決める。

## 調査した事項

- 画像の色空間は、DeviceGray、DeviceCMYK と `ICCBased` だけを読み、画像の Separation はエラーにする（[src/color.rs:97-116](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/color.rs#L97-L116)）。
- Separation の代替の色空間は DeviceGray と DeviceCMYK だけで（[src/color.rs:149-160](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/color.rs#L149-L160)）、関数は型 2 だけを読む（[src/color.rs:166-177](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/color.rs#L166-L177)）。
- `Pattern` の色空間は `invalid ColorSpace` として扱う（[src/pdf/mark.rs:95](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/pdf/mark.rs#L95)）。
- `DefaultGray`、`DefaultRGB`、`DefaultCMYK` があるときにデバイス色を選ぶとエラーにする（[src/render.rs:1683-1689](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/render.rs#L1683-L1689)、[ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md)）。
- シェーディングの関数は、型 2 と型 3 を読む（[ADR 0033](0033-draw-golem-gradient-shadings.md)）。
- 数は Q32.32 の固定小数点で持つ（`src/fixed.rs`）。

## 実装すること

### 共通

- どの変換も、整数と固定小数点（Q32.32、途中は i128）で行う。
  冪、指数、対数、三角関数は、固定小数点の関数をクレートの中に一度だけ書き、色空間と関数とで共有する。
  各関数は、結果を 2^−32 の単位に、最も近い値に丸め（同じ近さなら偶数）、誤差の上限をテストで確かめる。
- 最後の 8 ビットへの丸めは、今の `round(x × 255)`（同じ近さなら偶数）を使う。
- 変換の先は、今と同じく RGB（[ADR 0005](0005-device-colors-and-cmyk-conversion.md) の式で、色の管理はしない）とする。
- CIE の色（CalGray、CalRGB、Lab）は、色空間の `WhitePoint` の XYZ を求め、Bradford の順応で `WhitePoint` から D65 に写し、IEC 61966-2-1 の行列と階調で sRGB にする。

### 色空間

| 色空間 | 扱い |
| --- | --- |
| `CalGray` | `A^Gamma` を `WhitePoint` の X、Y、Z の各成分に掛けて XYZ にし、sRGB にする。`BlackPoint` は読み、使わない |
| `CalRGB` | 各成分を `Gamma` の冪にし、`Matrix` で XYZ にして sRGB にする |
| `Lab` | `Range` に切り詰め、CIE の式で XYZ にして sRGB にする |
| `Indexed` | 塗りと線でも使う。`lookup` は文字列とストリームを読み、番号を `hival` に切り詰める |
| `Separation` | 代替の色空間は、この ADR と [ADR 0066](0066-icc-color-management-and-rendering-intents.md) で読むどの色空間でもよい。関数は型 0、2、3、4 を読む。名前が `All` なら、代替の色空間によらず濃度 `t` を灰色 `1 − t` で描く。`None` なら描かない |
| `DeviceN` | 代替の色空間と関数で変換する。`Colorants`、`Process`、`MixingHints` は読み、使わない。色材の名前がどれも `None` なら描かない |
| `DefaultGray`、`DefaultRGB`、`DefaultCMYK` | 資源にあれば、対応するデバイス色の代わりに使う（ISO 32000-2 8.6.5.6）。今のエラーをやめる |

- `scn` と `SCN` は、どの色空間でも、その成分の数の数を取る（`Pattern` は [ADR 0072](0072-shadings-and-patterns.md)）。
- `sc` と `SC` は、ISO 32000-2 のとおり、Separation、DeviceN、Pattern では今のとおりエラーにする。ほかの色空間では、成分の数の数を取る。
- 画像の色空間も、上の色空間を読む（画像の `Decode` は [ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)）。
- 色空間を選んだ直後の色は、ISO 32000-2 の各色空間の初期値（Lab は `[0 0 0]` を `Range` に切り詰めたもの、Indexed は 0、Separation と DeviceN は 1）とする。

### 関数

| 型 | 扱い |
| --- | --- |
| 0（標本） | `Size`、`BitsPerSample`（1、2、4、8、12、16、24、32）、`Encode`、`Decode` を読み、多重線形補間する。`Order 3` は 1 と同じに扱う |
| 2（指数） | 今の `N` 1 の制限をやめ、一般の `N` を冪で求める |
| 3（区間） | シェーディングと同じ規則を、色空間でも使う |
| 4（PostScript の計算機） | 演算子をすべて読み、スタックを固定小数点の数と真偽値で計算する |

- 関数の入れ子（型 3 の `Functions`）は 8 段まで、型 4 の演算は一つの呼び出しで 2^16 個まで、型 0 の標本は 2^24 個までとし、超えれば `function too complex` のエラーにする。
- 型 4 の整数と実数は区別せず、固定小数点で持つ。`cvi` は 0 に向けて切り捨て、`idiv` と `mod` は被演算子を整数に切り捨ててから行う。0 での割り算は `undefined result in a PostScript function` のエラーにする。

## 実装しないこと

- ICC のプロファイルによる変換（[ADR 0066](0066-icc-color-management-and-rendering-intents.md)）。
- 色の管理をしない Device の色の式の変更（[ADR 0005](0005-device-colors-and-cmyk-conversion.md) のまま）。
- `Order 3` の三次の補間。

## 不変条件

- `I1`: 今描ける PDF の出力は、今と同じである。
- `I2`: 型 2 の関数で `N = 1` なら、今の Separation と同じ色になる。
- `I3`: CalRGB の `Gamma [1 1 1]`、`Matrix` が sRGB の行列、`WhitePoint` が D65 なら、成分 `(r, g, b)` の色は、sRGB の階調を掛けた `(r, g, b)` と 1 以内で合う。
- `I4`: 型 4 の関数は、同じ式を型 0 の関数にした標本の点で、同じ値を返す。
- `I5`: Indexed の番号 `i` の色は、`lookup` の `i` 番めの組を基の色空間で変換した色と同じである。
- `I6`: 色空間と関数の変換は、どの機械でも同じ値を返す（浮動小数点数を使わない）。
- `I7`: 型 4 の 0 での割り算と、上限を超える関数は、決まった文のエラーになる。
- `I8`: Separation `All` の濃度 `t` は、灰色 `1 − t` で描き、色材がすべて `None` の Separation と DeviceN は画素を変えない。
- `I9`: 資源に `DefaultGray`、`DefaultRGB`、`DefaultCMYK` があれば、対応するデバイス色の演算子は、その色空間を選んだのと同じ画素を描く。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 既存の fixture | 今と同じ | `I1` |
| Separation、DeviceCMYK、型 2、`N 1` | 今と同じ | `I2` |
| Separation、DeviceRGB の代替、型 4 | 描ける | `I4`, `I6` |
| DeviceN 4 色、代替は DeviceCMYK、型 0 | 描ける | `I6` |
| DeviceN の色材がすべて `None` | 描かない | `I8` |
| Separation `All`、濃度 0.25 | 灰色 0.75（RGB は 191） | `I8` |
| CalRGB の sRGB 相当 | sRGB と 1 以内 | `I3` |
| Lab `[50 0 0]`、`WhitePoint` が D50 | `(119, 119, 119)`、誤差 1 まで | `I6` |
| 塗りの Indexed、`hival` を超える番号 | `hival` の色 | `I5` |
| 型 4 の `1 0 div` | `undefined result in a PostScript function` | `I7` |
| 型 3 の入れ子 9 段 | `function too complex` | `I7` |
| `DefaultRGB` が CalRGB で、`rg` を使う | CalRGB で描く | `I9` |

## 受けいれ条件

- `A1`: 境界の表の行の PDF をテストの中で作って描く。
- `A2`: 型 4 の関数の演算子ごとに、手で求めた値と比べるテストを置く。
- `A3`: DeviceN と Lab を使う PDF を手で作り、PDFKit の描画と並べて、色の向き（色相と明るさ）が合うことを目で確かめる（手で確かめる）。

## テスト設計

テストの名前は `adr0065_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 既存のゴールデンを通す。
- `I2`、`I5`: 単体のテストで比べる。
- `I3`: 乱数の `(r, g, b)` で比べる。
- `I4`: 乱数の式（加減乗除と比較と分岐）を型 4 で書き、同じ式で求めた型 0 の標本と比べる。
- `I6`: 冪、指数、対数、三角関数の固定小数点の関数の値を、テストに書いた表と比べ、誤差の上限を確かめる。
- `I7`、`I8`、`I9`: 境界の表の行の PDF で確かめる。
- `A3`: 手で確かめる。

## 前の ADR の変更と仕様書の更新

- 採択の後に、次の ADR のステータスに、この ADR による置き換えを記録する。
  - [ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md) の `DefaultGray`、`DefaultRGB`、`DefaultCMYK` をエラーにする決まり
  - [ADR 0027](0027-images-and-figures.md) の画像の色空間の制限と、Separation の代替の色空間と関数の制限
  - [ADR 0033](0033-draw-golem-gradient-shadings.md) の関数の型 2 の `N 1` の制限
- 仕様書の「色」の節を書き直す。

## トレードオフ

- CIE の色は sRGB に変換するが、Device の色は [ADR 0005](0005-device-colors-and-cmyk-conversion.md) の式のままなので、同じ見た目の色を別の色空間で書くと、shem の出力では違う色になりうる。[ADR 0066](0066-icc-color-management-and-rendering-intents.md) で ICC のプロファイルを使うようになっても、Device の色は変えない。
- 固定小数点の超越関数は、浮動小数点の実装と最下位で違うことがある。決定性を優先する。
- `Order 3` を線形で補間するので、三次の補間を前提にした標本の関数は、なめらかさが落ちる。

## 参考文献

- [ADR 0005](0005-device-colors-and-cmyk-conversion.md)
- [ADR 0027](0027-images-and-figures.md)
- [ADR 0033](0033-draw-golem-gradient-shadings.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md)
- ISO 32000-2:2020 7.10（関数）、8.6（色空間）
- IEC 61966-2-1:1999（sRGB）
