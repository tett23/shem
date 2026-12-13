# ADR 0068: インライン画像、マスク、残りの画像の形

Status: superseded-pending [{"part":"受けいれ条件 A2 の SOF11","by":["docs/adr/0085-decode-jpeg-sof11-with-a-test-encoder.md"],"kind":"replace"}]

## 文脈

shem は、`Do` の画像 XObject のうち、DeviceGray、DeviceCMYK、`ICCBased`、Indexed の色と、`SMask` を持つものを描く（名前の `DeviceRGB` の画像はエラーにする）（[ADR 0027](0027-images-and-figures.md)、[0029](0029-details-left-open-by-images-and-forms.md)、[0061](0061-interpolate-image-colors-weighted-by-opacity.md)）。
汎用の PDF には、インライン画像（`BI`、`ID`、`EI`）、ステンシルマスク（`ImageMask true`）、色キーと明示のマスク（`Mask`）、`Matte` を持つ `SMask` が多く出る。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 3a にあたる。
画像の色空間を広げること（名前の `DeviceRGB` を含む）は [ADR 0065](0065-color-spaces-and-pdf-functions.md) で決め、この ADR はそれを前提にする。
CCITT、JBIG2、JPEG 2000 の復号器は [ADR 0069](0069-ccittfax-decoder.md)、[0070](0070-jbig2-decoder.md)、[0071](0071-jpx-decoder.md) で決める。

## 調査した事項

- `BI` は知っている演算子の一覧にあり（[src/content.rs:431](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/content.rs#L431)）、解釈しないので `unsupported operator BI` のエラーになる。
- 画像と `SMask` の辞書の項目は表で決め、`ImageMask` と `Interpolate` は `false` だけを許し、`Mask`、`Matte`、`SMaskInData` などほかの項目はエラーにする（[src/picture.rs:203-232](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/picture.rs#L203-L232)）。
- 代わりの表示（[ADR 0053](0053-mark-unrenderable-static-content.md)）の画像の検査は、`ImageMask`、`Mask`、`SMaskInData` を読み、`Mask` の成分の数とビットの数も確かめる（[src/picture.rs:890-1000](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/picture.rs#L890-L1000)）。
- JPEG の復号器は、SOF0、SOF1、SOF2 の Huffman の 8 と 12 ビットを読み、次をエラーにする。
  - SOF3、SOF5〜7、SOF9〜11、SOF13〜15（[src/jpeg.rs:1043-1045](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/jpeg.rs#L1043-L1045)）
  - 高さ 0 の DNL（[src/jpeg.rs:476-477](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/jpeg.rs#L476-L477)）
  - 成分の数が 1、3、4 のほか（[src/jpeg.rs:479-480](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/jpeg.rs#L479-L480)）

## 実装すること

### インライン画像

- `BI` から `ID` までの辞書を読み、略した名前（`W`、`H`、`BPC`、`CS`、`F`、`DP`、`D`、`IM`、`I`、`L`）と略した値（`G`、`RGB`、`CMYK`、`I`、`AHx`、`A85`、`LZW`、`Fl`、`RL`、`CCF`、`DCT`）を、画像 XObject の名前に直す。
- `CS` の名前が略した値でも Device の名前でもなければ、資源の `ColorSpace` から引く。
- データの終わりは、次の順で決める。
  1. `L`（PDF 2.0 の `Length`）があれば、その長さとする。
  2. フィルタがあれば、フィルタを順に復号して、要る標本の数に達した位置（最後のフィルタが EOD の印を持てば、その印の直後）とする。
  3. フィルタが無ければ、標本の数から求めた長さとする。
- データの終わりの後は、任意の空白、`EI`、空白か区切りの文字かファイルの終わり、の順でなければならない。違えば `malformed inline image` のエラーにする。
- インライン画像は、画像 XObject と同じ規則で描く。画像のキャッシュ（[ADR 0027](0027-images-and-figures.md)）には入れない。
- インライン画像のデータは 2^20 バイトまでとし（ISO 32000-2 は 4 KiB 以下を勧める）、超えれば `inline image too large` のエラーにする。

### ステンシルマスク

- `ImageMask true` の画像は、1 ビットの標本を覆いとし、今の塗りの色で塗る。`Decode [0 1]` は 0 を、`[1 0]` は 1 を塗る標本とする。
- 色は、塗りの色空間のどの色でもよい（`Pattern` は [ADR 0072](0072-shadings-and-patterns.md)）。
- 拡大と縮小の覆いは、今の画像の補間（[ADR 0027](0027-images-and-figures.md)、[ADR 0061](0061-interpolate-image-colors-weighted-by-opacity.md)）と同じ規則で、0 か 1 の標本を不透明度 0 か 255 として補間する。

### `Mask`

- 色キーのマスク（`Mask` が `[min0 max0 …]` の配列）は、各成分が範囲の中にある標本を透明にする。範囲は `Decode` を掛ける前の標本の値で比べる。
- 明示のマスク（`Mask` がステンシルマスクのストリーム）は、1 ビットの標本を不透明度（標本 0 を 255 にして画像を描き、標本 1 を 0 にして描かない。`Decode [1 0]` なら逆にする）にして、`SMask` と同じ規則（大きさが違えば [ADR 0061](0061-interpolate-image-colors-weighted-by-opacity.md) の表）で描く。
- `SMask` と `Mask` を両方持てば、`SMask` を使う（ISO 32000-2 8.9.6.1）。

### `Matte`

- `SMask` の `Matte` を読み、標本の色を `c = m + (c' − m) / α` で戻してから描く（`α` が 0 なら色は `m`）。計算は整数で、0 から 255 に切り詰め、最も近い値に丸める（同じ近さなら偶数）。

### そのほかの項目

| 項目 | 扱い |
| --- | --- |
| `Interpolate true` | 今の補間で描き、`false` と同じ画素にする |
| `SMaskInData` | JPX の画像（[ADR 0071](0071-jpx-decoder.md)）で読む。JPX でなければ読み飛ばす |
| `Decode` | 色空間のどの成分にも、一般の範囲（逆向きを含む）を掛ける |
| `BitsPerComponent` | 1、2、4、8、16 を、どの色空間でも読む。8 ビットにする式は今の `div_round(v × 255, 2^b − 1)` とする |
| `SMask` の `BitsPerComponent` | 1、2、4、8、16 を読む。式は画像と同じ |
| `Alternates`、`Name`、`StructParent`、`ID`、`OPI`、`Metadata`、`OC`、`Measure`、`PtData`、`AF` | 読み飛ばす（`OC` は [ADR 0074](0074-optional-content.md) で読む） |

### 残りの JPEG の形

- 算術符号（SOF9、SOF10）を読む（ISO/IEC 10918-1 付録 D の QM-coder）。
- 可逆（SOF3、SOF11）を読み、精度 `p` の標本を `div_round(v × 255, 2^p − 1)` で 8 ビットにする。
- 階層（SOF5〜7、SOF13〜15）と、成分の数が 2 か 5 以上のものは、今のとおりエラーにする。
- DNL で高さを決める画像を読む。最初の走査を読み終えて高さを決め、高さは 2^16 − 1 までとする。

## 実装しないこと

- JPEG の階層の形。
- 2、5 以上の成分の JPEG。
- 画像の `Alternates` から別の画像を選ぶこと。

## 不変条件

- `I1`: 今描ける PDF の出力は、今と同じである。
- `I2`: 同じ画像をインライン画像と画像 XObject で書けば、同じ画素になる。
- `I3`: `Interpolate true` の画像は、`false` の画像と同じ画素になる。
- `I4`: 明示のマスクは、同じ覆いを 1 ビットの `SMask` で書いたものと同じ画素になる。
- `I5`: `Matte` で書いた `SMask` の画像は、戻した色の画像と 1 以内で合う。
- `I6`: 算術符号の JPEG は、同じ係数を Huffman で符号化した JPEG と同じ画素になる。
- `I7`: 可逆の JPEG の復号した標本は、元の標本を `div_round` で 8 ビットにしたものと同じである。
- `I8`: 色キーのマスクは、`Decode` を掛ける前の各成分が、範囲の両端を含めて範囲の中にある標本だけを透明にする。
- `I9`: ステンシルマスクは、`Decode [0 1]` なら標本 0 を、`[1 0]` なら標本 1 を、今の塗りの色で塗る。
- `I10`: `SMask` と `Mask` を両方持つ画像は、`SMask` だけを持つ画像と同じ画素になる。
- `I11`: 上限を超える入力と、読まない JPEG の形は、決まった文のエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 既存の fixture | 今と同じ | `I1` |
| 2 × 2 の RGB のインライン画像と XObject | 同じ画素 | `I2` |
| フィルタ `AHx` のインライン画像、`>` の直後に `EI` | 読む | `I2` |
| `L` を持つインライン画像で、データの中に `EI` の並び | `L` の長さで読む | `I2` |
| 2^20 + 1 バイトのインライン画像 | `inline image too large` | `I11` |
| `ImageMask true`、`Decode [1 0]` | 1 の標本を塗る | `I9` |
| 色キーのマスク、範囲がちょうど標本の値 | 透明 | `I8` |
| `Mask` と `SMask` の両方 | `SMask` を使う | `I10` |
| `Matte [1 1 1]`、`α = 0` | 色は白 | `I5` |
| `Interpolate true` | `false` と同じ | `I3` |
| SOF10 の算術符号の JPEG | 描ける | `I6` |
| SOF3 の 16 ビットの JPEG | 元の標本と同じ | `I7` |
| SOF5 の JPEG | `unsupported JPEG SOF5` | `I11` |

## 受けいれ条件

- `A1`: 境界の表の行の PDF をテストの中で作って描く。
- `A2`: 算術符号と可逆の JPEG を、libjpeg-turbo 3.0 以降の `cjpeg -arithmetic` と `cjpeg -lossless <予測子>` で手で作り、`tests/fixtures/` に置いて、テストで描く（作るのは手で、テストは自動）。
  算術符号のものは、`jpegtran` で同じ係数のまま Huffman に直したものも置く。

## テスト設計

テストの名前は `adr0068_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 既存のゴールデンを通す。
- `I2`: 乱数の小さな画像を、インライン画像と XObject の二つの PDF にして描き比べる。
- `I3`: 同じ画像を `Interpolate` の二つの値で描き比べる。
- `I4`: 乱数の覆いを、明示のマスクと 1 ビットの `SMask` で描き比べる。
- `I5`: 乱数の色と `α` で、`Matte` の戻しを確かめる。
- `I6`: `A2` の算術符号の JPEG と、同じ係数の Huffman の JPEG を描き比べる。
- `I7`: `A2` の可逆の JPEG を、元の画像の標本と比べる。
- `I8`、`I9`、`I10`、`I11`: 境界の表の行の PDF で確かめる。

## 前の ADR の変更と仕様書の更新

- [ADR 0027](0027-images-and-figures.md) と [ADR 0029](0029-details-left-open-by-images-and-forms.md) の、`ImageMask`、`Mask`、`Matte`、`Interpolate`、`Decode`、`SMask` の `BitsPerComponent`、JPEG の SOF と DNL の制限を、この ADR で置き換える。
  採択の後に、それぞれのステータスに記録する。
- 仕様書の「画像」と「JPEG」の節と、解釈する演算子の一覧（`BI`、`ID`、`EI`）を書き直す。

## トレードオフ

- `Interpolate` を読み飛ばすので、補間を切りたい PDF（ドット絵など）も補間して描く。shem はいつも同じ補間で描き、出力を決めたままにする。
- インライン画像の終わりを、フィルタの復号で決めるので、壊れたデータでは終わりを誤りうる。`L` があればそれを使う。

## 参考文献

- [ADR 0027](0027-images-and-figures.md)
- [ADR 0029](0029-details-left-open-by-images-and-forms.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0047](0047-render-embedded-simple-truetype-fonts.md)
- [ADR 0061](0061-interpolate-image-colors-weighted-by-opacity.md)
- ISO 32000-2:2020 8.9（画像）、8.9.6（マスク）、8.9.7（インライン画像）、11.6.5.3（`Matte`）
- ISO/IEC 10918-1:1994（JPEG）
