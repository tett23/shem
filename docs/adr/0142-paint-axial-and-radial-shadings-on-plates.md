# ADR 0142: 軸方向と放射状のシェーディングを、色空間の成分のまま版に描く

Status: accepted-pending

## 文脈

分版は、`sh` でグラデーションを描くページで止まる。
分版とは、ページをインキごとの版に分けた 16 ビットの画素を作る処理で、`shem separate`、`shem rip`、wasm の分版プレビューが同じ経路を使う。
この経路は、描く `sh` に出会うと `unsupported in page separations: shading` を返し、版を一つも公開しない。

一方、通常の RGB 描画は、型 1 から 7 までのシェーディングを描く（[ADR 0072](0072-shadings-and-patterns.md)）。
RGB 描画は、シェーディングの色を求めた後、その色を sRGB に直して画素に重ねる。
そのため、RGB の画素から版の値を取り出すことはできない。

そこで、この ADR は、軸方向（`ShadingType` 2）と放射状（`ShadingType` 3）のシェーディングを、色空間の成分のまま版に描くと決める。
対象の色空間は DeviceCMYK、Separation、DeviceN とする。
型をこの二つに絞るのは、Golem が線形と放射状のグラデーションを型 2 と型 3 で書くからである（[ADR 0033](0033-draw-golem-gradient-shadings.md)）。
Separation と DeviceN を含めるのは、特色の濃度の変化を版で確かめるためである。

## 調査した事項

コードは `8dda40d` で読んだ。
ISO 32000 の規定は、公開されている ISO 32000-1:2008（PDF 1.7）の本文で確かめた。
ISO 32000-2:2020 の本文は確かめていない。

### 今の振る舞い

- 分版は、`sh` の内容を読む前に、[エラーを返す](https://github.com/tett23/shem/blob/8dda40de09e8fda067ae57cdce71f43c34caf674/src/render.rs#L2746-L2749)。描かない `sh`（非表示のオプショナルコンテンツの中など）は、このエラーの対象にならない。
- 緑の特色の見本の本を `shem separate --dpi 144 --box trim` にかけると、`page 7: object 69: offset 91: unsupported in page separations: shading` で終わり、出力のディレクトリはできなかった。この PDF の本文には `ShadingType 2` と `ShadingType 3` の記述が 2 つずつある。
- RGB 描画は、画素の中心の位置からシェーディングの色の成分を求め、[同じ関数の中で sRGB に直す](https://github.com/tett23/shem/blob/8dda40de09e8fda067ae57cdce71f43c34caf674/src/render/shading.rs#L277-L298)。成分は Q32.32 の固定小数点で持つ。
- 分版の塗りは、[指定した版を値で置き換え、指定していない版を、オーバープリントでなければ 0 にする](https://github.com/tett23/shem/blob/8dda40de09e8fda067ae57cdce71f43c34caf674/src/render/separation.rs#L309-L335)。まだ現れていない特色の版の分は、控えの版に同じ操作をする。
- 分版の標本画像は、`OPM` が 1 でも [4 つのプロセス版をすべて塗り替える](https://github.com/tett23/shem/blob/8dda40de09e8fda067ae57cdce71f43c34caf674/src/render/separation.rs#L642-L644)。
- `shem rip` の入力の検査は、[シェーディングの色空間の色材名も集める](https://github.com/tett23/shem/blob/8dda40de09e8fda067ae57cdce71f43c34caf674/src/rip_input/pdfx4.rs#L321-L330)。シェーディングだけに現れる特色も、版の一覧に入る。
- [ADR 0087](0087-planar-rip-and-tiff.md) は、値 0 の成分を保つ `OPM` 1 の規則を、シェーディングに適用しないと定めている。

### ISO 32000-1 の規定

| 節 | 規定 | 原文 |
| --- | --- | --- |
| 8.7.4.2 | `sh` は現在のクリップの中に描き、現在色を使わない | "subject to the current clipping path. The current colour in the graphics state is neither used nor altered." |
| 8.7.4.2 | `sh` は `Background` を使わない | "The Background entry, if present, is ignored." |
| 8.6.7 | オーバープリントが無効なら、指定していない色材を消す | "painting a colour in any colour space shall cause the corresponding areas of unspecified colorants to be erased" |
| 8.6.7 | `OPM` 1 の規則は、現在色を使う操作だけに適用する | "It shall not apply to the painting of images or to any colours that are the result of a computation, such as those in a shading pattern" |
| 8.6.5.6 | シェーディング辞書の色空間も、`DefaultCMYK` などの置き換えの対象である | "a colour space given as an entry in an image XObject, inline image, or shading dictionary. Regardless of how the colour space is specified, it shall be subject to remapping" |

8.6.7 の `OPM` の規定は、例としてシェーディングのパターンを挙げ、`sh` を名指ししていない。
しかし、`sh` は現在色を使わず、その色は関数の計算の結果である。
したがって、`sh` にも `OPM` 1 の規則は適用されないと読む。

### 試作の結果

この ADR の規則を実装した試作で、次のことを確かめた。

手で書いた PDF を 72 dpi で分版し、全画素の版の値を、有理数で求めた成分の値と比べた。
表の数は、差の最大である。

| 色空間 | 軸方向（16 ビット） | 中心の同じ円（16 ビット） | 中心の違う円（16 ビット） | 8 ビットに直した差 |
| --- | ---: | ---: | ---: | ---: |
| DeviceCMYK | 0 | 0 | 0 | 0 |
| Separation | 0 | 0 | 0 | 0 |
| DeviceN（特色 2 つ） | 0 | 1 | 0 | 0 |
| DeviceN（Black、Cyan、特色 2 つ、`None`） | 0 | 1 | 0 | 0 |

緑の特色の見本の本は、144 dpi で 18 ページすべての版を書き出した。
7 ページ目の 4 つのシェーディングの内側の画素（1 版あたり 265,894 画素）を、PDF の座標と関数の値から別に計算した値と 8 ビットで比べると、4 つのプロセス版のどれでも差は 0 だった。

変更の前と後の release ビルドで、リポジトリの試料と Golem の PDF、合わせて 145 個を 36 dpi で描き比べた。
`shem render` の出力とエラーの文は、すべて一致した。
`shem separate` の出力とエラーの文は、139 個で一致した。
残りの 6 個は、変更の前にシェーディングで止まっていた PDF である。
このうち 5 個は、全ページの版を書き出すようになった。
あとの 1 個（`golem-suite-slides.pdf`）は、対象の外の色空間のシェーディングを持つので、理由を示すエラーで止まる。

## 実装すること

### 対象

描く `sh` のうち、次の二つの条件を満たすものを版に描く。

- `ShadingType` が 2 か 3 である。
- `ColorSpace` が DeviceCMYK、Separation、DeviceN のどれかである。

どちらかを満たさなければ、`unsupported in page separations: ` に続けて、次の理由を付けたエラーにする。

| 入力 | 理由の文 |
| --- | --- |
| `ShadingType` が 1、4、5、6、7 | `a shading of type <型>` |
| 対象の外の色空間 | `a shading color space other than DeviceCMYK, Separation and DeviceN` |
| DeviceCMYK で、資源の `DefaultCMYK` が DeviceCMYK 以外の空間を指す | `a DeviceCMYK shading with DefaultCMYK` |

`DefaultCMYK` があるときに止めるのは、色空間が置き換わると、成分を版の値として使えなくなるからである。
描かない `sh` の扱いは変えない。

### 版の値

版の値は、画素の中心の位置で関数を評価して得た色空間の成分から、直接に求める。
代替色、出力プロファイル、RGB は経由しない。
位置、`Domain`、`Extend`、関数の計算は、RGB 描画と同じコードを使う。

1. 画素の中心を今の変換行列の逆でシェーディングの空間に戻し、位置 t を求める。`Extend` が伸ばさない範囲の画素は描かない。
2. 関数を t で評価し、成分を Q32.32 で得る。
3. 成分を 0 から 1 に収め、65535 を掛けて最近接偶数に丸める。

成分と版の対応は、同じ色空間で塗るときと同じにする。

- DeviceCMYK の成分は、C、M、Y、K の版に対応する。
- DeviceN の色材名のうち、プロセスの色材名と、属性の `Process` が挙げる名前は、プロセスの版に対応する。残りの名前は、特色の版に対応する。
- `None` の成分は、どの版にも描かない。`None` だけの空間は、何も描かない。
- Separation の `All` は、まだ現れていない特色を含むすべての版に描く。加工の版を持つ製版で、不透明度が 0 でない画素に `All` を描くときは、塗りと同じエラーにする。

### 重ねかた

`sh` は線の操作ではないので、塗りの設定に従う。

- オーバープリントには `op` を、不透明度には `ca` を使う。
- `op` が無効なら、描く画素で、成分のない版を 0 にする（ノックアウト）。有効なら、成分のない版を残す。
- `OPM` が 1 でも、値が 0 の成分を版に描く。塗りの DeviceCMYK とは、この点だけが違う。

画素の不透明度は、クリップの値と `ca` の積とし、各版で `(1−a)旧値+a新値` を最近接偶数に一度だけ丸める。
`BBox` は、今の変換行列で置いた矩形として、クリップに加える。
シェーディングが描かない画素では、ノックアウトのときも、すべての版を残す。
放射状のシェーディングの円の縁は、RGB 描画と同じく、画素の中心で内か外かを決める。

DeviceCMYK を明示した隔離グループの中では、[ADR 0105](0105-composite-isolated-cmyk-rip-groups.md) のレイヤーに、同じ不透明度で合成する。
特色のシェーディングは、特色の塗りと同じく、このグループの中ではエラーにする。

### 文書

[docs/specifications.md](../specifications.md) の「版別の連続階調」に、対象と重ねかたの規則を書き、シェーディングを一律にエラーとする記述を直す。
README.md の、分版が対応しない内容の説明（2 箇所）を同じ範囲に直し、README.ja.md に訳す。

## 実装しないこと

- 型 1 と、型 4 から 7 までのメッシュ。Golem 自身のグラデーションはこれらを使わない。図版として取り込んだ PDF には現れうるが、範囲を小さく保つため、引き続き止める。
- パターン（`PatternType` 1 と 2）。パターンは別の理由のエラーのままとする。
- ICCBased、DeviceGray、DeviceRGB、CalGray、CalRGB、Lab、Indexed のシェーディング。Golem の RGB のグラデーションは ICCBased の空間で書かれるので、これに当たる。DeviceGray のほかは、版の値を求めるのに色変換が要る。DeviceGray は K の版に対応づけられるが、使う入力が見つかるまで足さない。
- RGB 描画で `DefaultCMYK` などをシェーディングに適用すること。今の RGB 描画は適用しない（[docs/specifications.md](../specifications.md)）。
- 縁のアンチエイリアス（`AntiAlias`）と、`SM` による近似の精度の指定。

## 不変条件

以下で「成分の値」は、画素の中心で評価した関数の値を、0 から 1 に収めたものとする。

- `I1`: 不透明度が 1 の画素では、成分を持つ版の値は、成分の値を有理数で求めて 65535 を掛けた数との差が 1 以内で、8 ビットに直しても差が 1 以内である。
- `I2`: どの位置でも同じ色になるシェーディングをクリップの中に描いた版は、クリップと同じパスを、同じ色空間の同じ色で塗った版と、すべての画素で等しい。ただし、`op` が有効で `OPM` が 1 の DeviceCMYK を除く。
- `I3`: 成分のない版は、`op` が無効なら描いた画素で消え、有効なら残る。値が 0 の成分を持つ版は、`OPM` が 1 でも 0 になる。
- `I4`: クリップの外、`BBox` の外、`Extend` が伸ばさない範囲の画素は、すべての版で元の値を保つ。
- `I5`: Separation の `All` は、後から現れる特色を含むすべての版に描き、`None` はどの版も変えない。
- `I6`: DeviceCMYK の隔離グループの中のシェーディングは、同じ色の塗りと同じ版になり、特色のシェーディングはエラーになる。
- `I7`: 対象の外のシェーディング、宣言のない特色、加工の版を持つ製版に触れる `All` は、理由を示すエラーになり、版を公開しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 1 成分、2 成分、4 成分、5 成分の色空間 | どの成分も有理数の値と 1 以内で合う | `I1` |
| 三次の濃度変換を持つ Separation | 版の値は、代替色の曲線に影響されない | `I1` |
| 2 区間をつないだ関数と、`[1 3]` の `Domain` | 区間の境の両側と、`Domain` で写した位置の値になる | `I1` |
| 始点と終点が同じ色 | 塗りと等しい | `I2` |
| 画素の途中で切れるクリップと、0.4 の `ca` | 塗りと等しい | `I2` |
| 値が 0 の成分と `OPM` 1 | その版は 0 になる | `I3` |
| `Extend` の四つの組 | 伸ばさない側の画素は元の値 | `I4` |
| `BBox` がシェーディングの一部だけを含む | `BBox` の外は元の値 | `I4` |
| `All` を描いた後に初めて現れる特色 | 前の `All` の濃度を持つ | `I5` |
| `None` だけの Separation | どの版も変わらない | `I5` |
| クリップの外だけにある `All` と、加工の版 | エラーにならない | `I7` |
| 型 1、型 4、DeviceRGB、DeviceGray、Lab、`DefaultCMYK` のある DeviceCMYK | エラー | `I7` |

## 受けいれ条件

- `A1`: DeviceCMYK、Separation、二つの特色の DeviceN、プロセスの色材名と特色名が混ざる DeviceN の、軸方向と放射状のシェーディングが、`I1` を満たす。
- `A2`: シェーディングを含まない既存の PDF で、`shem separate` の版の PNG と `shem render` の PNG が、変更の前と 1 バイトも変わらない。エラーになる PDF では、エラーの文も変わらない。
- `A3`: シェーディングを含む PDF で、`shem render` の PNG が、変更の前と 1 バイトも変わらない。
- `A4`: 緑の特色の見本の本が、`shem separate --dpi 144 --box trim` で全ページの版を書き出す。

## テスト設計

テストは `src/render/separation/shading_tests.rs` に置く。
期待値は、テストの中で整数の有理数と整数の平方根から求め、実装の補間を呼ばない。

- `adr0142_i1_axial_plates_are_the_interpolated_components`、`adr0142_i1_concentric_plates_are_the_interpolated_components`、`adr0142_i1_two_circles_plates_are_the_interpolated_components` は、4 種類の色空間を、軸方向、中心の同じ円、中心の違う円で描き、全画素の差の最大を調べる（`A1`）。Separation の濃度変換は 3 乗、DeviceN の濃度変換は定数にし、代替色を経由した実装なら失敗するようにする。
- `adr0142_i1_stitched_stops_and_a_domain` は、つないだ関数と `Domain` を調べる。
- `adr0142_i2_a_flat_shading_is_the_fill_of_its_clip` は、色空間とオーバープリントの設定の組ごとに、塗りの版と比べる。
- `adr0142_i3_opm1_paints_the_zero_components_of_a_shading` と `adr0142_i3_knockout_and_overprint_of_the_other_plates` は、版の抜きと残りを調べる。
- `adr0142_i4_pixels_that_the_shading_does_not_paint_keep_their_plates` は、`Extend`、`BBox`、クリップを調べる。
- `adr0142_i5_all_reaches_every_plate_and_none_no_plate` と `adr0142_i6_an_isolated_cmyk_group_takes_a_cmyk_shading` は、特別な色材名と隔離グループを調べる。
- `adr0142_i7_other_shadings_stop_the_page` と `adr0142_i7_production_stops_on_undeclared_spots_and_finishing_all` は、エラーの文を調べる。

`A2` と `A3` は、変更の前と後の release ビルドで、リポジトリの試料と Golem の PDF を描き、出力のハッシュとエラーの文を比べて確かめる。
`A4` は、見本の本を手元で分版して確かめる。
`A2` から `A4` までの確かめは手で行い、CI には入れない。

## トレードオフ

シェーディングの計算を RGB 描画と共有するので、位置と `Extend` の規則は二つの経路で一致する。
その代わり、RGB 描画のコードも変わるため、`A2` と `A3` で出力が変わらないことを確かめる。

ノックアウトの範囲は、シェーディングが描く画素の全体である。
このため、成分が 0 に近い部分でも、`op` が無効なら、下の版は抜ける。
これは塗りの規則と同じであり、下の版を残したい文書は `op` を指定する。

版の値は丸めた 16 ビットで持ち、ディザを加えない。
長いグラデーションを 8 ビットの PNG に書くと、段が見えることがある。

範囲を狭くしたので、ICCBased やメッシュのシェーディングを含む PDF は、引き続き止まる。
誤った版を書くより、止めて理由を示すほうを選ぶ。

## 参考文献

- [ISO 32000-1:2008](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf) 8.6.5.6、8.6.6.4、8.6.6.5、8.6.7、8.7.4.2、8.7.4.5.3、8.7.4.5.4
- [ADR 0072](0072-shadings-and-patterns.md)、[ADR 0086](0086-webgl2-separation-preview-and-soft-proof.md)、[ADR 0087](0087-planar-rip-and-tiff.md)、[ADR 0105](0105-composite-isolated-cmyk-rip-groups.md)、[ADR 0137](0137-write-separation-plates-per-page.md)
