# ADR 0071: JPXDecode（JPEG 2000）の復号器

Status: superseded-pending [{"part":"受けいれ条件 A1","by":["docs/adr/0082-download-jpeg-2000-conformance-codestreams.md"],"kind":"replace"}]

## 文脈

`JPXDecode` は、JPEG 2000 の符号で画像を圧縮するフィルタである。
PDF/A や、写真と地図の PDF に出る。
shem は、今はこのフィルタをエラーにするか、`--on-unsupported mark` で代わりの表示にする（[ADR 0053](0053-mark-unrenderable-static-content.md)）。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 3a の復号器のうち、JPEG 2000 をこの ADR で決める。
依存を増やさない方針（CLAUDE.md）に従い、復号器を自前で書く。

## 調査した事項

- 最後のフィルタが `JPXDecode` なら、代わりの表示の対象の機能 `UnsupportedFeature::Jpx` にする（[src/pdf/filter.rs:199](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/pdf/filter.rs#L199)）。
- 代わりの表示の画像の検査は、JPX の画像で `ColorSpace` と `BitsPerComponent` を省くことと、`SMaskInData` の 0〜2 を許す（[src/picture.rs:900-962](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/picture.rs#L900-L962)）。
- ISO 32000-1:2008 の表 89（画像の辞書）は、次のとおり定める（Adobe の配る写しを `pdftotext` で文字にして読んだ）。
  - `Decode`: 「If the image uses the JPXDecode filter and ImageMask is false, Decode shall be ignored」。
  - `SMaskInData`: 「If this entry has a nonzero value, SMask shall not be specified」。値 2 は、背景と前もって混ぜた色と、不透明度の成分を持つ。
- ISO 32000-1:2008 の 7.4.9 は、`ColorSpace` があればそれで標本を解釈し、JPEG 2000 の中の色の指定を無視すると定める。

## 実装すること

### 符号の形

- JP2 のファイル（`jP  ` の箱で始まるもの）と、生の符号の流れ（`FF4F` で始まるもの）を読む。JPX の拡張の箱は、`jp2h` の中の色の箱だけを読み、ほかは読み飛ばす。
- ISO/IEC 15444-1 の第 1 部を読む。
  - 可逆の 5/3 と非可逆の 9/7 のウェーブレット。9/7 は、固定小数点（Q16 以上）の持ち上げの演算で行う。
  - 全ての進行の順（LRCP、RLCP、RPCL、PCRL、CPRL）と、タイル、精度、領域、コードブロックの分け方。
  - EBCOT の符号のパスと、MQ-coder（[ADR 0070](0070-jbig2-decoder.md) と共有）。コードブロックの形式の選択（`BYPASS`、`RESET`、`TERMALL`、`VSC`、`PTERM`、`SEGMARK`）。
  - 成分の変換（RCT と ICT）。ICT は固定小数点で行う。
  - 量子化（なし、スカラーの導出、スカラーの明示）。
  - 成分ごとのサブサンプリング（`XRsiz`、`YRsiz`）。小さな成分は、最も近い標本で広げる。
  - 1〜16 ビットの精度と、符号付きの成分。
- 復号するのは、最高の解像度と、全ての質の層である。

### 色

- 画像の辞書に `ColorSpace` があれば、それを使い、JP2 の色の箱を使わない（ISO 32000-1:2008 7.4.9）。
- 無ければ、JP2 の `colr` の箱の列挙の色空間（sRGB、灰色、sYCC）か、埋め込んだ ICC のプロファイル（[ADR 0066](0066-icc-color-management-and-rendering-intents.md)）を使う。`pclr` の箱はパレットとして読む。
- `SMaskInData` が 1 なら、`cdef` の箱が不透明度とする成分を `SMask` として使う。2 なら、乗算済みの不透明度として、[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md) の `Matte` と同じ規則で、`m` の各成分を 0 として色を戻す。
- `SMaskInData` が 0 でなく、画像の辞書に `SMask` もあれば、`SMask with SMaskInData` のエラーにする（ISO 32000-1 は、この組を書いてはならないと定める）。
- 精度 `p` の標本は、今の画像と同じく `div_round(v × 255, 2^p − 1)` で 8 ビットにする。
- `Decode` は読み飛ばす（`ImageMask` が false の JPX の画像の `Decode` は無視すると、ISO 32000-1 が定める）。
- `ImageMask true` の JPX の画像は、`unsupported ImageMask with JPXDecode` のエラーにする。
- `SMaskInData` が 1 か 2 で、不透明度の成分が無い（生の符号の流れで `cdef` の箱が無いか、`cdef` が不透明度の成分を示さない）なら、`SMaskInData` を 0 として描く。

### 上限

- 画像の幅と高さは 2^16 まで、タイルの数は 2^16 まで、コードブロックの数は 2^22 までとし、超えれば `JPEG 2000 image too large` のエラーにする。復号した標本の量は、伸長の上限（[ADR 0021](0021-limits-on-hostile-input.md)）に数える。
- 代わりの表示の対象から `JPXDecode` を除く。

## 実装しないこと

- JPEG 2000 の第 2 部以降の拡張（任意のウェーブレット、多成分の変換、非線形の変換）。現れれば `unsupported JPEG 2000 extension` のエラーにする。
- 低い解像度だけを復号する速い縮小。

## 不変条件

- `I1`: 5/3 の可逆の符号を復号すると、元の標本と同じになる。
- `I2`: 9/7 の符号の復号は、どの機械でも同じ標本を返す（浮動小数点数を使わない）。
- `I3`: 同じ画像を異なる進行の順とタイルの分け方で符号化しても、可逆なら復号した標本は同じである。
- `I4`: `ColorSpace` がある画像は、JP2 の色の箱によらず同じ画素になる。
- `I5`: `JPXDecode` を使わない PDF の出力は、今と同じである。
- `I6`: サブサンプリングした成分は、最も近い標本で広げた成分と同じ値になる。
- `I7`: 精度 `p` の標本は `div_round(v × 255, 2^p − 1)` で 8 ビットになる。
- `I8`: `pclr` のパレットの画像は、パレットの色を引いた画像と同じ画素になり、`SMaskInData 1` の画像は、不透明度の成分があればそれを `SMask` にした画像と、無ければ `SMaskInData 0` の画像と同じ画素になる。
- `I9`: 上限を超える画像、第 2 部の拡張、`SMask` と 0 でない `SMaskInData` の組、`ImageMask true` は、決まった文のエラーになる。
- `I10`: `Decode` の有無と値は、画素を変えない。
- `I11`: `SMaskInData 2` の画像は、色の成分を `c' / α`（`α` が 0 なら 0）に戻した画像を、不透明度の成分を `SMask` にして描いたものと同じ画素になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 1 × 1 の灰色、5/3 | 元と同じ | `I1` |
| 3 成分、RCT、5/3、LRCP と CPRL | 同じ標本 | `I1`, `I3` |
| 2 × 2 のタイル、5/3 | 元と同じ | `I3` |
| 9/7、ICT | 期待の標本の表と同じ | `I2` |
| 4:2:0 のサブサンプリング | 最も近い標本で広げる | `I6` |
| 16 ビットの精度、v = 511 | 2 | `I7` |
| `pclr` のパレット | パレットの色 | `I8` |
| `SMaskInData 1` | 不透明度の成分で描く | `I8` |
| `ColorSpace` と `colr` が違う | `ColorSpace` を使う | `I4` |
| 2^16 + 1 の幅 | `JPEG 2000 image too large` | `I9` |
| 第 2 部の `MCT` | `unsupported JPEG 2000 extension` | `I9` |
| `SMask` と `SMaskInData 1` | `SMask with SMaskInData` | `I9` |
| `ImageMask true` | `unsupported ImageMask with JPXDecode` | `I9` |
| `Decode [1 0 1 0 1 0]` | `Decode` の無いものと同じ | `I10` |
| `SMaskInData 2` | 戻した色を不透明度で描く | `I11` |
| `SMaskInData 1`、`cdef` の無い生の符号の流れ | 不透明で描く | `I8` |

## 受けいれ条件

- `A1`: ISO/IEC 15444-4 の適合の試験の符号の流れ（クラス 0 と 1）のうち、ライセンスで置けるものを `tests/fixtures/jpx/` に置き、試験の画像と比べる。可逆のものは一致、非可逆のものは試験の許容の誤差の中とする。
- `A2`: OpenJPEG の `opj_compress` で、可逆と非可逆の符号を作り、PDF にして描いた画像を `opj_decompress` の出力と比べ、可逆なら一致、非可逆なら最大の差が 2 以下であることを確かめる（作るのは手で、テストは自動）。

## テスト設計

テストの名前は `adr0071_i1_…` の形とする。
`I5` のほかは、実装の前に書いて失敗を確かめる。

- `I1`、`I3`: `A2` の可逆の符号で確かめる。
- `I2`: 9/7 の符号の復号の結果を、テストに書いた標本の表と比べる。
- `I4`: 同じ符号を、`ColorSpace` の有無で PDF にして描き比べる。
- `I6`、`I7`、`I8`、`I9`、`I10`、`I11`: 境界の表の行の符号を `A2` の手順で作って確かめる。
- `I5`: 既存のゴールデンを通す。

## 前の ADR の変更と仕様書の更新

- [ADR 0053](0053-mark-unrenderable-static-content.md) の代わりの表示の対象から `JPXDecode` を除く。
  採択の後に、[ADR 0053](0053-mark-unrenderable-static-content.md) のステータスに記録する。
- 仕様書の「静的コンテンツの代替表示」と「画像」の節を書き直す。

## トレードオフ

- 9/7 を固定小数点で行うので、浮動小数点の復号器（OpenJPEG）とは最下位で違う。`A2` の許容の誤差で守り、決定性を優先する。
- 最高の解像度を常に復号するので、大きな画像を小さく描くときも、時間と記憶は画像の大きさに比例する。

## 参考文献

- [ADR 0021](0021-limits-on-hostile-input.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0053](0053-mark-unrenderable-static-content.md)
- [ADR 0066](0066-icc-color-management-and-rendering-intents.md)
- [ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)
- [ADR 0070](0070-jbig2-decoder.md)
- ISO 32000-1:2008 7.4.9（JPXDecode）、表 89（画像の辞書）
- ISO 32000-2:2020 7.4.9（JPXDecode）
- ISO/IEC 15444-1:2019（JPEG 2000 第 1 部）
- ISO/IEC 15444-4（適合の試験）
