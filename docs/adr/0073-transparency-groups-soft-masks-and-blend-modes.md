# ADR 0073: 透明グループ、ソフトマスク、ブレンドモード

Status: accepted-pending

## 文脈

shem は、画像の `SMask` の不透明度だけを扱い、ほかの透明を描かない（[ADR 0029](0029-details-left-open-by-images-and-forms.md)、[0061](0061-interpolate-image-colors-weighted-by-opacity.md)）。
汎用の PDF には、`ExtGState` の `CA`、`ca`、`BM`、`SMask`、フォームの透明グループ（`Group` の `S /Transparency`）がよく出る。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 3c にあたる。
`gs` の読み方は [ADR 0064](0064-graphics-state-dictionaries-and-device-parameters.md) で決め、透明の項目の効き目をこの ADR で決める。

## 調査した事項

- フォーム XObject の `Group`、`Ref`、`OC` は、`unsupported <項目>` のエラーにする（[src/render.rs:1165-1172](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/render.rs#L1165-L1172)）。
- ページの辞書の `Group` は読まない（`src` に、ページの `Group` を引く箇所が無い。`rg -n '"Group"' src` の結果はフォームの検査だけ）。
- 出力は、不透明度を持たない 8 ビットの RGB である（[docs/specifications.md](../specifications.md) の「wasm のモジュール」の RGBA は、描いた RGB に不透明度 255 を足したもの）。

## 実装すること

### 合成の計算

- ISO 32000-2 11.3 の基本の合成の式（`αr = αb + αs − αb·αs`、`Cr = (1 − αs/αr)·Cb + αs/αr·((1 − αb)·Cs + αb·B(Cb, Cs))`）を使う。
- 計算は、成分と不透明度を 0〜65535 の整数（`u16`）で持ち、積と商は `u32` と `u64` で求め、最も近い値に丸める（同じ近さなら偶数）。
- 値は次の式で `u16` にする。
  - 8 ビットの成分、アンチエイリアスの覆い、画像の `SMask` の不透明度は、`v × 257`。
  - PDF の数の `CA`、`ca` は、`round(q × 65535)`（同じ近さなら偶数）。
- 一つの画素の源の不透明度は、覆い、画像の `SMask`、ソフトマスク、定数の不透明度の順に、`div_round(a × b, 65535)` で掛ける。
- ページの画像に書くときに、`div_round(v × 255, 65535)` で 8 ビットにする。
- 合成の色空間は、いつも RGB（[ADR 0005](0005-device-colors-and-cmyk-conversion.md) と 0066 で求めた RGB）とする。グループの `CS` は読み、合成には使わない。
- 不透明な塗り（`ca 1`、`BM /Normal`、`SMask /None`、グループの外）は、今の経路で描き、合成の計算を通さない。

### 不透明度とブレンドモード

- `CA` と `ca` は、線と塗り（文字、画像、シェーディングを含む）の定数の不透明度とする。
- `BM` は、分離型の 12（`Compatible` は `Normal` と同じに扱う。`Normal`、`Compatible`、`Multiply`、`Screen`、`Overlay`、`Darken`、`Lighten`、`ColorDodge`、`ColorBurn`、`HardLight`、`SoftLight`、`Difference`、`Exclusion`）と、非分離型の 4（`Hue`、`Saturation`、`Color`、`Luminosity`）を読む。配列なら、知っている最初の名前を使う。知らない名前と、知っている名前を持たない配列は `Normal` とする（ISO 32000-2 の規定）。`SoftLight` の平方根は、整数の平方根で求める。
- `AIS` は、`true` なら、ソフトマスクと定数の不透明度を形（shape）として扱う。
- `TK` が `true`（既定）なら、一つの文字のオブジェクト（`BT` から `ET`）のグリフの覆いを一つに合わせて（重なりは大きいほうの覆い）から、一度だけ合成する。`false` なら、グリフを一つずつ合成する。

### 透明グループ

- フォームの `Group` が `S /Transparency` なら、内容を、透明な一時の画像（グループの `BBox` と今のクリップの交わりの大きさ）に描いてから、グループの不透明度とブレンドモードでページに合成する。
- `I`（isolated）が `true` なら、一時の画像を透明から始める。`false` なら、背景の色と不透明度を写して始め、合成の後に背景の寄与を除く（ISO 32000-2 11.4.8）。
- `K`（knockout）が `true` なら、グループの中の各オブジェクトを、グループの初めの背景に対して合成する。
- ページの内容は、不透明な白の背景に直に合成する（白を背景とする non-isolated の合成）。ページの `Group` は読み、合成を変えない。
  そのため、ページの直下の `Normal` でないブレンドモードは、白を背景として効く（白の上の赤を `Difference` で描けば、シアンになる）。
- グループの入れ子は 16 段までとし、超えれば `transparency groups nested too deeply` のエラーにする。一時の画像の画素の合計は、ページの画素の 16 倍までとし、超えれば `transparency groups too large` のエラーにする。

### ソフトマスク

- `SMask` の辞書の `S /Alpha` は、`G` のグループを描いた不透明度を、`S /Luminosity` は、`BC` の背景の上に描いた色の輝度（`0.30 R + 0.59 G + 0.11 B` を整数の重みで）を、マスクの値とする。
- `BC` は、`G` のグループの `CS` の成分で書かれるので、その色空間で RGB にする。`CS` が無ければ、`BC` の成分の数（1、3、4）で DeviceGray、DeviceRGB、DeviceCMYK とみなす。`BC` が無ければ黒とする。
- `TR` があれば、マスクの値を関数（[ADR 0065](0065-color-spaces-and-pdf-functions.md)）に通す。`Identity` は通さない。
- マスクは、`gs` を実行したときの CTM で `G` を置き、`gs` で別の `SMask` を設定するまで、`q` と `Q` に従って残る。
- マスクの画像は、今のクリップの境界の箱の大きさで、一度だけ描いて使う。

### 透明の項目の既定（[ADR 0064](0064-graphics-state-dictionaries-and-device-parameters.md)）

- [ADR 0064](0064-graphics-state-dictionaries-and-device-parameters.md) が、この ADR の実装までエラーにするとした透明の項目を、この ADR の実装で読む。

## 実装しないこと

- グループの `CS` による合成の色空間の切り替え（CMYK での合成）。
- 分版を前提にしたオーバープリントと透明の組み合わせ（ISO 32000-2 11.7.4）。
- 不透明度を持つ出力（PNG の不透明度の成分）。

## 不変条件

- `I1`: 透明の項目を使わない PDF の出力は、今と同じである。
- `I2`: `ca 1`、`BM /Normal` の isolated で knockout でないグループは、グループの内容を直に描いたものと同じ画素になる。
- `I3`: `ca 0` の塗りは画素を変えない。
- `I4`: 分離型のブレンドモードは、ISO 32000-2 の式を有理数で求めた値と、`u16` の丸めの 1 以内で合う。
- `I5`: `S /Alpha` のソフトマスクで、`G` が全面を不透明に塗るなら、マスクの無いときと同じ画素になる。
- `I6`: 合成の計算は、どの機械でも同じ値を返す（浮動小数点数を使わない）。
- `I7`: `S /Luminosity` のソフトマスクで、`G` が全面を白で塗るなら、マスクの無いときと同じ画素になる。
- `I8`: 非分離型のブレンドモードは、ISO 32000-2 の式を有理数で求めた値と、`u16` の丸めの 1 以内で合う。
- `I9`: knockout のグループの中の各オブジェクトは、グループの初めの背景に対して合成され、前のオブジェクトと合成されない。
- `I10`: `TR` で `1 − x` を通したマスクは、通さないマスクの値 `m` を `65535 − m` にしたものと同じ画素になる。
- `I11`: 上限を超えるグループは、決まった文のエラーになる。
- `I12`: ページの直下の塗りは、白の背景（不透明度 1）に対して合成される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 既存の fixture | 今と同じ | `I1` |
| `ca 0.5` の赤を白の上に | `(255, 127, 127)`（`αs` は 32768、緑は 32767 で、8 ビットで 127） | `I6` |
| `ca 0` | 変えない | `I3` |
| `Normal` で `ca 1` の isolated のグループ | 直に描いたものと同じ | `I2` |
| `Multiply` で灰色 128 を灰色 128 の上に | 64 | `I4` |
| `Screen`、`Difference` | 式どおり | `I4` |
| `Hue`、`Luminosity` | 式どおり | `I8` |
| ページの直下の `Difference` の赤、白の上 | シアン | `I12` |
| `TK false` の重なる二つのグリフ、`ca 0.5` | 重なりは二度合成 | `I9` |
| knockout のグループで重なる二つの半透明の円 | 重なりは後の円だけ | `I9` |
| non-isolated のグループの `Multiply` | 背景と掛ける | `I4` |
| `S /Luminosity`、`BC [0 0 0]`、白の `G` | マスクなしと同じ | `I7` |
| `TR` で反転したマスク | 逆の覆い | `I10` |
| 入れ子 17 段のグループ | `transparency groups nested too deeply` | `I11` |
| 一時の画像の合計がページの 16 倍と 1 画素 | `transparency groups too large` | `I11` |

## 受けいれ条件

- `A1`: 境界の表の行の PDF をテストの中で作って描く。
- `A2`: ブレンドモード 16 種と、isolated と knockout の 4 つの組を並べた PDF を手で作り、PDFKit の描画と並べて目で確かめる（手で確かめる）。
- `A3`: 透明を使う 1 ページの PDF を描く時間と、確保の最大を、透明を使わない同じ図形と比べて PR に書く（手で確かめる）。

## テスト設計

テストの名前は `adr0073_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 既存のゴールデンを通す。
- `I2`、`I3`、`I5`: 乱数の図形で、透明の有無を描き比べる。
- `I4`: 乱数の色の組で、テストの中に有理数で書いた式と比べる。
- `I6`: 合成の関数の値を、テストに書いた表と比べる。
- `I7`、`I9`、`I10`、`I11`、`I12`: 境界の表の行の PDF で確かめる。
- `I8`: 乱数の色の組で、テストの中に有理数で書いた式と比べる。
- `A2`、`A3`: 手で確かめる。

## 前の ADR の変更と仕様書の更新

- [ADR 0027](0027-images-and-figures.md) のフォームの `Group` をエラーにする決まりと、[ADR 0064](0064-graphics-state-dictionaries-and-device-parameters.md) の透明の項目の暫定のエラーを、この ADR で置き換える。
  採択の後に、それぞれのステータスに記録する。
- 仕様書の「フォーム」と「画像を描く」の節に、透明の合成を書く。

## トレードオフ

- ページを白に直に合成するので、ページの `Group` を isolated として扱うビューアーとは、ページの直下の `Normal` でないブレンドモードの色が違う。
- 合成をいつも RGB で行うので、CMYK のグループの `Multiply` などは、CMYK で合成するビューアーと色が違う。出力が RGB であることに合わせる。
- 透明グループとソフトマスクは一時の画像を使うので、記憶と時間が増える。一時の画像を `BBox` とクリップの交わりに限り、入れ子と合計の大きさに上限を置く（記憶を入力の大きさに沿って抑える方針）。

## 参考文献

- [ADR 0005](0005-device-colors-and-cmyk-conversion.md)
- [ADR 0029](0029-details-left-open-by-images-and-forms.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0061](0061-interpolate-image-colors-weighted-by-opacity.md)
- [ADR 0064](0064-graphics-state-dictionaries-and-device-parameters.md)
- [ADR 0065](0065-color-spaces-and-pdf-functions.md)
- [ADR 0066](0066-icc-color-management-and-rendering-intents.md)
- ISO 32000-2:2020 11（透明）
