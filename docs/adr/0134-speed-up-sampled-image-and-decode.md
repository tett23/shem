# ADR 0134: 画像デコードとサンプリング描画を高速化する

Status: accepted-pending

## 文脈

画像と図版を多く含む PDF の描画では、画像の復号とサンプリング処理が全体の実行時間を支配している。
ブランチ `origin/docs/research-builtin-profiler-findings` にある調査文書 `docs/research/2026-12-18-builtin-profiler-findings.md` の `--profile json` 計測（`figures.pdf`、9 ページ、144 dpi PNG、`--jobs 1`）によると、総経過時間 1.99 s（`totalUs`）のうち `renderToWorkspaceUs` が 1.81 s（90.9%）を占めた。
一方、同じ計測における `canvasFillUs` は 0.02 s（1.2%）、`encodePngUs` は 0.15 s（7.7%）、`checkPagesUs` は 0.01 s、`writeFileUs` は 0.02 s に過ぎなかった。

そのため、`figures.pdf` のような画像主体の入力を高速化するには、文字主体の入力で律速していたパス塗りや PNG 圧縮ではなく、画像デコードとサンプリング描画を最適化する必要がある。
ただし、[ADR 0027](0027-images-and-figures.md) および [ADR 0061](0061-interpolate-image-colors-weighted-by-opacity.md) が定めた整数固定小数点演算と双線形補間の出力仕様は変えず、出力バイト列が 1 バイトも変わらない範囲で高速化する。

## 調査した事項

画像描画の経路とホットスポットを特定するため、[src/render.rs](../../src/render.rs)、[src/picture.rs](../../src/picture.rs)、[src/render/separation.rs](../../src/render/separation.rs)、[src/picture/contone.rs](../../src/picture/contone.rs)、および [src/jpeg.rs](../../src/jpeg.rs) を調査した。

1. **画像配置と `PictureCache` からの描画経路**:
   [Renderer::xobject](../../src/render.rs#L1596-L1628) は `PictureCache::cached` で `PictureKey { num, rendering }` を照合し、キャッシュにあれば [Renderer::place](../../src/render.rs#L1849-L1892) へ進み、なければ [Renderer::load_xobject](../../src/render.rs#L1640-L1681) から [picture::load_with](../../src/picture.rs#L543-L683) を呼んで `PictureCache::get` に登録する。
   [PictureCache](../../src/picture.rs#L925-L993) は変換済みの 8 ビット RGB 配列 `Picture::rgb` と不透明度配列を保持しているが、通常描画の [picture::draw](../../src/picture.rs#L1279-L1346) は変換行列の形に関わらず常に `Mapping::new` と `visit_rows` を経由し、1 画素ずつ [picture::sample](../../src/picture.rs#L1213-L1247) で双線形補間と不透明度合成を行う。
   また、分版出力（`self.separation.is_some()`）時は [src/render.rs](../../src/render.rs#L1660) と [同 L1924](../../src/render.rs#L1924) から [Renderer::sampled_image](../../src/render/separation.rs#L559-L655) が呼ばれ、`ContoneImage::load` と `visit_coverage` を経由する。

2. **サンプリングおよび座標計算ループのオーバーヘッド**:
   [picture::draw](../../src/picture.rs#L1279-L1346) は、スパンごとに [Axis::at](../../src/picture.rs#L1084-L1087) 経由で [mul_div](../../src/picture.rs#L1030-L1050)（43 回のビット演算ループを含む `i128` 除算）を `u` と `v`（マスクがあればさらに `mu` と `mv`）に対して実行する。
   スパン内の各画素では `sample`（[src/picture.rs](../../src/picture.rs#L1213-L1247)）が毎回 `corners` と `split`（`i128` のユークリッド除算と剰余、および 4 隅の境界クランプ）を呼び、さらに [bilinear](../../src/picture.rs#L1180-L1187) を R、G、B の 3 成分ごとに独立して呼び出し、同じ補間重み計算を 3 回繰り返している。
   CTM が軸整列（`b == 0 && c == 0`）のとき、逆写像の成分 `syu` と `sxv` は 0 になるため、`v` 座標およびマスクの `mv` は同一行内で定数となり、`u` 座標および `mu` は行に依存しないが、現状は全行および全画素で再計算を行っている。
   拡大縮小なしの整数格子整列かつ不透明な配置でも、平行四辺形ラスタライズと 4 点補間および画素単位の合成分岐を通っている。
   さらに、分版経路の [ContoneImage::sample](../../src/picture/contone.rs#L134-L175) と [Renderer::sampled_image](../../src/render/separation.rs#L603-L650) は `Axis::next` を使わず全画素で `mapping.u.at(x, y)`、`mapping.v.at(x, y)`、および `clip.span(y, x, x + 1)` を呼んでいる。

3. **画像デコードおよび色変換ループの冗長分岐**:
   [picture::load_with](../../src/picture.rs#L629-L668) は全画素を 1 画素ずつ走査し、画素ループの内側で `match &space`、`for k in 0..n` 内の `match &samples`、クロージャ `raw(i, k)`（[src/picture.rs](../../src/picture.rs#L580-L586)）内の `match &samples` と `i / width` および `i % width` の除算と剰余、さらに `eight_bits` と `decoding.device` の判定を毎回実行している。
   `Space::Other` で使う [Colors::get](../../src/picture.rs#L496-L513) はハッシュ表のキーに `Vec<u8>` を用いており、キャッシュミスごとに `comps.to_vec()` と `Vec<Fixed>` のヒープ確保が発生する。
   [load_mask_with](../../src/picture.rs#L843-L848)、[key_mask](../../src/picture.rs#L753-L760)、および [stencil](../../src/picture.rs#L905-L910) も同様に毎画素 `i / width` と `i % width` の除算と剰余を行っており、8 ビット無変換のマスクでも `packed` と `eight_bits` を通している。
   [jpeg::assemble_image](../../src/jpeg.rs#L1446-L1470) でも行内の全画素ループ `0..w` の内側で `match transform` と [to_eight_bits](../../src/jpeg.rs#L245-L251) の `precision == 8` 判定を毎画素および毎成分で評価している。

## 実装すること

出力バイト列の完全一致、外部クレートへのゼロ依存、および安全な Rust の維持（`unsafe` 不使用）を前提として、以下の 3 項目を実装する。

1. **拡大縮小なし、整数格子整列、不透明画像の直接コピー高速パス**:
   `PictureCache` が保持する変換済み RGB 配列 `Picture::rgb` を直接参照し、CTM が軸整列、整数格子整列、拡大縮小なし（X 軸および Y 軸の倍率がそれぞれ画像幅と高さの画素数に等しい）、かつ `alpha` なし（不透明）で `capture.is_none()` の場合は、`Mapping::new`、`visit_rows`、および `sample` を通さず、`Clip` とキャンバス境界で切り取った整数矩形範囲に対して行単位の直接コピーまたは反転コピーを行う。
2. **軸整列画像のライン単位事前計算と `sample` の補間統合**:
   直接コピーに該当しない軸整列画像（拡大縮小あり、端数平行移動、またはマスクあり）では、垂直座標 `v`（`j0`, `j1`, `fy` およびマスクの `mv`）を行単位で 1 回だけ計算し、水平座標 `u`（`i0`, `i1`, `fx` およびマスクの `mu`）は描画幅分の 1 次元テーブルとして `Scratch` の再利用バッファへ事前計算した上で各行から参照する。
   回転やシアーを含む一般経路でも、`sample`（[src/picture.rs](../../src/picture.rs#L1213-L1247)）内で 4 隅のオフセットと 2 次元重みを 1 画素につき 1 回だけ算出し、R、G、B の 3 成分をまとめて補間する（`fx == 0 && fy == 0` 時は単一サンプルを即返す）。
   また、不透明スパンの書き込みで画素ごとの `match opacity` を省き、分版経路の [Renderer::sampled_image](../../src/render/separation.rs#L559-L655) と [ContoneImage::sample](../../src/picture/contone.rs#L134-L175) も `visit_rows` と `Axis::next` および行単位 `Clip::span` へ置き換える。
3. **画像デコードと色変換ループの冗長分岐削減**:
   [picture::load_with](../../src/picture.rs#L543-L683)、[load_mask_with](../../src/picture.rs#L843-L848)、[key_mask](../../src/picture.rs#L753-L760)、および [stencil](../../src/picture.rs#L905-L910) で画素ループの外側に行ループ `0..height` を置き、`i / width` と `i % width` の除算と剰余を廃止する。
   色空間、ビット深度、および `Decoding::Identity` と `matte` の有無を画素ループの外側で分岐し、最頻出の 8 ビット、`Decoding::Identity`、`matte` なしの経路（`DeviceRgb` のスライスコピー、`DeviceGray` の 3 バイト複製、`DeviceCMYK` の減算変換、`Indexed` のパレット参照、および 8 ビット `SMask` の直接コピー）へ専用ループを設ける。
   [Colors::get](../../src/picture.rs#L496-L513) は固定長配列キー `[u8; MAX_COMPONENTS]`（成分数と組み合わせ）とスタック配列ベースの変換バッファを使い、サンプルごとのヒープ確保をなくす。
   [jpeg::assemble_image](../../src/jpeg.rs#L1446-L1470) では、`transform` と `precision == 8` の分岐を行内ピクセルループの外側へ引き上げる。

## 実装しないこと

- 双線形補間、固定小数点 2^−16 単位の丸め規則、ties to even 丸め、縁のクランプ、不透明度重み付け、`SMask` 補間、および色変換仕様の変更。
- `/Interpolate` への別アルゴリズム適用や面積平均による縮小など、出力画素が変わり得る近似最適化。
- `unsafe` コードや外部クレートの追加。
- JPEG のハフマン復号テーブルや逆 DCT アルゴリズムそのものの変更。

## アルゴリズム

### 直接コピー高速パスの判定と走査

直接コピー高速パスは、CTM の 6 要素 `[a, b, c, d, e, f]`（Q32.32 固定小数点、1 画素は `2^32`）が以下の条件をすべて満たすときだけ選択する。

1. `picture.mask.is_none()` かつ `!picture.stencil` かつ `capture.is_none()` である。
2. `b.raw() == 0 && c.raw() == 0` であり、回転およびシアーがない。
3. `(e.raw() & ((1 << 32) - 1)) == 0 && (f.raw() & ((1 << 32) - 1)) == 0` であり、平行移動の始点が整数画素境界上にある。
4. `a.raw().unsigned_abs() == (picture.width as u128) << 32` かつ `d.raw().unsigned_abs() == (picture.height as u128) << 32` であり、各画素中心が正確に標本中心 `fx == 0, fy == 0` へ写る。
5. CTM の各要素の絶対値が `RAW_BOUND` 以下であり、写像後の矩形座標が整数範囲に収まる。

この条件を満たすとき、単位正方形の 4 辺はすべて整数画素境界上に乗るため、領域内のカバレッジは全画素で 255、領域外は 0 となる。
そのため、キャンバス `[0..canvas.width, 0..canvas.height]` と配置矩形の交差領域 `[x0..x1, y0..y1]` を求め、各行 `y` に対応する画像行 `j`（`d < 0` なら正立の `y - y_top`、`d > 0` なら上下反転の `height - 1 - (y - y_top)`）を選択する。
`a > 0` かつ `clip` が `None` であれば画像行の該当スライスを `canvas.pixels` へ直接コピーし、`a < 0` の場合は 3 バイト単位で左右反転して書き込む。
`clip` がある場合は `clip.span(y, x0, x1)` のスパンごとに、覆い 255 の区間を直接コピーし、部分覆い `1..255` の画素にだけ `composite` を適用する。

### 軸整列ライン単位事前計算

直接コピーに該当しない軸整列画像（`b.raw() == 0 && c.raw() == 0`）では、`Mapping::new` の式より逆写像の成分 `syu = 0` および `sxv = 0` が成り立つ。
したがって、`u`（およびマスクの `mu`）は `y` に依存せず `x` のみの関数となり、`v`（およびマスクの `mv`）は `x` に依存せず `y` のみの関数となる。
描画開始時に `visit_rows` へ渡すバウンディング横幅 `x_min..x_max` の各 `x` について、`Axis::at(x_min, 0)` と `Axis::next` で求めた `(i0, i1, fx)`（およびマスクの `(mi0, mi1, mfx)`）を `Scratch` の再利用バッファへ一度だけ格納する。
各スキャンライン `y` では、行先頭で `v`（および `mv`）の `(j0, j1, fy)` を 1 回だけ計算して画像行スライスを確定し、スパン内の各画素 `x` では事前計算済みの横方向インデックスと重みを参照して補間する。

## 不変条件

- I1: 任意の入力画像（1×1 画像、回転あり、端数拡大縮小、マスク付き、不透明軸整列、および `Clip` 境界を含む）に対する [picture::draw](../../src/picture.rs#L1279-L1346)、[picture::load_with](../../src/picture.rs#L543-L683)、および [Renderer::sampled_image](../../src/render/separation.rs#L559-L655) の出力画素とエラー有無は、変更前の汎用実装と全バイトで一致する。
- I2: `figures.pdf` を含む全ゴールデンおよび Golem fixture テストの出力バイト列が変更前と 1 バイトも違わない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 1×1 画素の画像（拡大配置および等倍配置） | 境界クランプを含む全画素が変更前と完全一致する | I1 |
| 回転およびシアーを含む CTM で配置した画像 | 一般補間経路へ進み、変更前と全画素が一致する | I1 |
| 端数平行移動または端数拡大縮小を含む軸整列画像 | ライン単位事前計算の結果が 1 画素ずつの `sample` と全画素一致する | I1 |
| `SMask`（同寸および異寸）、色キー `Mask`、または `ImageMask` 付き画像 | 不透明度重み付け補間と覆い合成が変更前と全画素一致する | I1 |
| 不透明かつ拡大縮小なし、整数格子整列の画像（正立、X 反転、Y 反転） | 直接コピー高速パスで変更前と全画素一致する | I1 |
| 一部または境界が部分覆いの `Clip` で切り抜かれた画像 | `Clip` 境界上の覆い乗算と画素値が変更前と完全一致する | I1 |
| `figures.pdf` を含む全ゴールデンおよび fixture PDF（72、144、150、300 dpi） | 既存のゴールデン出力と 1 バイトも違わず全件一致する | I2 |

## 受けいれ条件

- A1: 既存の全テスト（`picture::`、`sampled_image`、および `figures.pdf` を含む全ゴールデンと fixture テスト）と本 ADR で追加するテストがすべて合格する。
- A2: `figures.pdf`（9 ページ、144 dpi PNG、`--jobs 1`）のリリースビルド比較計測で、`--profile json` の `renderToWorkspaceUs` および通常実行の経過時間が実装前より短縮され、その結果が `docs/benchmarks/` に記録されている。

## テスト設計

- `adr0134_i1_direct_copy_and_axis_aligned_exact`: 1×1 画像、不透明軸整列の整数格子配置（正立、X 反転、Y 反転、キャンバス外はみ出し）、端数平行移動、端数拡大縮小、同寸と異寸の `SMask`、および部分覆い `Clip` 境界の各入力について、変更後の `picture::draw` および `Renderer::sampled_image` が変更前の汎用 `sample` 参照実装と全画素で一致することを確かめる。
- `adr0134_i1_rotated_and_decode_variants_exact`: 回転とシアーを含む CTM、各色空間（`DeviceGray`, `DeviceRGB`, `DeviceCMYK`, `Indexed`, `ICCBased`, `CalRGB`, `Lab`）、1, 2, 4, 8, 16 ビット深度、`Decode` 配列、`Matte` 付き `SMask`、および JPEG（`None`, `YCbCr`, `Ycck`、8 ビットと 12 ビット）について、変更前の復号および描画結果と全バイトで一致することを確かめる。
- `adr0134_i2_golden_and_fixtures_identical`: `cargo test --locked --offline` で `figures.pdf` を含む全ゴールデンおよび fixture テストを実行し、全件が合格することを確かめる。
- A2 のベンチマークは、リリースビルドで `figures.pdf`（9 ページ、144 dpi PNG、`--jobs 1`）に対し、`--profile json` 有効時の `renderToWorkspaceUs` と無効時の経過時間を実装前後で交互に 3 回以上計測し、中央値の短縮を `docs/benchmarks/` に記録する。

## トレードオフ

軸整列画像の水平座標テーブル事前計算では、`Scratch` 上に描画幅分の作業バッファを持つ必要がある。
しかし、スレッドごとに使い回す `Workspace` の領域を流用するため、描画回数や画素数に比例する新規ヒープ確保を増やさずに済む。

一方、色空間やビット深度ごとのループ特化はコード行数をやや増やす。
ただし、共通の行ループ骨格を共有し、ベンチマークで効果が確認できた施策のみを残すことで保守負担を抑える。

## 参考文献

- ブランチ `origin/docs/research-builtin-profiler-findings` の `docs/research/2026-12-18-builtin-profiler-findings.md`（組み込みプロファイラによる `figures.pdf` 9 ページ、144 dpi PNG、`--jobs 1` の実測結果）。
- [ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md)。
- 関連 ADR: [ADR 0027](0027-images-and-figures.md)、[ADR 0061](0061-interpolate-image-colors-weighted-by-opacity.md)、[ADR 0066](0066-icc-color-management-and-rendering-intents.md)、[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)。
- ソースコード: [src/render.rs](../../src/render.rs)、[src/picture.rs](../../src/picture.rs)、[src/render/separation.rs](../../src/render/separation.rs)、[src/picture/contone.rs](../../src/picture/contone.rs)、[src/jpeg.rs](../../src/jpeg.rs)。
