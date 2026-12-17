# ADR 0128: 曲線平坦化とグリフ描画のディスパッチをバイト一致のまま局所最適化する

Status: accepted-pending

## 文脈

[ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md) の `xctrace` Time Profiler 計測によると、144 dpi の `kanikosen.pdf`（129 ページ、`--format png --jobs 1`）において `render::interpret_ops` は CPU サンプルの 47.2% を占めている。
その内部では `Renderer::draw_glyph_outline` が 36.9%、`curve_to_flat_limited` と `split` が 7.1%（300 dpi ではそれぞれ 28.8% と 4.1%）を占めており、同調査の候補 5 として挙げられた分散ホットパスを形成している。

一方、[ADR 0001](0001-scope-golem-contract-and-determinism.md) と [ADR 0011](0011-speed-up-without-changing-bytes.md) は、同じ入力に対してバイト単位で同一の画素出力を保つことと、外部クレートへ依存しないことを定めている。
平坦化の許容誤差を変えれば描画結果が変わるため、既存のゴールデン画像を書き換えずに速度を引き上げるには、幾何的な定義と丸め規則を変えない局所最適化が必要である。

そのため、本 ADR では出力バイト完全一致を維持したまま、`try_flatten_curve_into` のホットループ整理と `draw_glyph_outline` 内の境界判定およびディスパッチ整理を実装する。

## 調査した事項

[src/raster.rs](../../src/raster.rs#L413-L446) の `try_flatten_curve_into` は、入口で `frame.reaches(p0, p1, p2, p3)` を呼んで `frame: Option<&Frame>` を作り、再帰関数 `split` へ渡している。
しかし、`frame` が `Some` のとき、`split` の深さ 0 では `flatness(p0, p1, p2, p3)` を計算した後に `f.holds(p0, p1, p2, p3)` で再び `Frame::bounds(p0, p1, p2, p3)` を求めている。
さらに、親の制御点の一部が `Frame` の境界外にあり `frame` が `Some` になった場合でも、再帰の途中で部分曲線 `[a, b, c, d]` が `Frame` の内側に収まった後に、その子孫全体で `f.holds` の判定を続けている。

これに対し、[src/raster.rs](../../src/raster.rs#L267-L272) の `mid` は `((i64::from(a.0) + i64::from(b.0)) >> 1) as i32` により整数床除算の 2 分点を求めるため、中点は常に両端の最小値と最大値の間に収まる。
したがって、分割後の部分曲線の制御点はすべて元の制御点のバウンディングボックス `[xlo, xhi] × [ylo, yhi]` の内部にあり、[Frame::reaches](../../src/raster.rs#L362-L365) が `false`（すなわち `ylo > top && yhi < bottom && xhi < right && xlo > left` で完全に内側）であれば、子孫の部分曲線で [Frame::holds](../../src/raster.rs#L347-L350) が `true` になることはない。
逆に、`Frame::holds` が `true` になる場合は深さ上限や `flatness` に関わらず即座に終点 `d` を出力して終了するため、`flatness` の評価を省いても出力は変わらない。

また、[src/raster.rs](../../src/raster.rs#L231-L258) の `Path::curve_to_flat_limited` は、状態を保持するクロージャで `first` フラグと `max_points` を管理し、出力される全頂点ごとに閉パス判定と残余容量判定を実行している。
特に、[curve_to_flat_within](../../src/raster.rs#L219-L228) およびクリッピング以外の `draw_glyph_outline` 呼び出しでは `max_points` が `usize::MAX` であり、2 点目以降の処理は単純な `Vec::push` と変わらない。

他方、[src/render.rs](../../src/render.rs#L1450-L1571) の `draw_glyph_outline` では、文字ごとに [fits_with_extent](../../src/render.rs#L164-L166) を呼び、さらにユーザー空間パス構築を行わない線描画条件（局所変数 `stroke && !affine`）では [fits_within](../../src/render.rs#L171-L187) を異なる上限 `reach` で再度呼び出している。
両関数が計算する `u128` 乗算によるアフィン上限 `bound(m.a, m.c, m.e)` と `bound(m.b, m.d, m.f)` は行列と `extent` のみに依存し、`reach` には依存しないため、同じ行列積の境界計算が 1 字あたり 2 回走っている。

さらに、`draw_glyph_outline` は `point` と `curve` のクロージャを [trace_outline](../../src/render.rs#L564-L600) へ渡し、輪郭の各頂点ごとにループ不変の `fits` 分岐、`!within` 分岐、`Result` の生成と伝播、および `build` と `max_points` の検査を実行している。
加えて、[to_device_fitting](../../src/render.rs#L131-L139) と [round_shift_i64](../../src/render.rs#L142-L151) に `#[inline]` 指定がなく、大部分を占める通常描画経路（`draw_outline && fits && within` かつ非クリッピング）で変換演算が輪郭ループへ展開されにくい構造になっている。

## 実装すること

決定性と誤差条件を一切変えずに、以下の 2 領域の局所最適化を実装する。

### 1. `try_flatten_curve_into` と `curve_to_flat_limited` のホットループ整理

`try_flatten_curve_into` の入口で `Frame::bounds(p0, p1, p2, p3)` を一度だけ計算し、領域外完全包含、領域内完全包含、境界横断の 3 通りに短絡分岐させる。
`Frame::holds` を満たす領域外完全包含の場合は、`flatness` を計算せず即座に `emit(p3)` を呼んで終了する。
`!Frame::reaches` を満たす領域内完全包含の場合は、`Frame::holds` を一切評価しない専用ループまたは専用再帰関数へ直接渡す。

境界横断の経路から始まった場合でも、分割後の部分曲線が `Frame` 内に完全包含された時点（`!frame.reaches`）で、その部分木を `Frame::holds` 判定なしの専用経路へ切り替える。
あわせて、`split` を固定長スタック（深さ上限 `MAX_DEPTH` に応じた配列）による反復ループまたは `Frame` ありなしの専門化関数へ整理し、左子 `[a, ab, abc, m]` を先に処理する既存の訪問順、分割条件（`depth >= MAX_DEPTH || flatness(a, b, c, d) <= limit`）、および `mid` の `>> 1` 丸め規則をそのまま保つ。

さらに、`Path::curve_to_flat_limited` では、1 点目の `line_to` と閉パス時の `added = 2` 検査を最初の 1 点のみに分離するか、`max_points == usize::MAX` 経路を専門化して、2 点目以降の頂点追加から `first` 分岐を取り除く。

### 2. `draw_glyph_outline` の境界判定統合と高速パス専門化

[src/render.rs](../../src/render.rs#L164-L187) に、行列と `extent` からアフィン上限の組 `(bx, by)` を 1 回だけ計算する補助関数を設け、`draw_glyph_outline` で `fits` と `within` の判定に共通利用する。
`stroke && !affine` が偽の通常塗り経路では `within` が常に真となるため `fits` の上限比較のみを行い、真の線描画経路でも `stroke_half_width` の既存のエラー扱い（`Err` 時はマージン 0 として後段の `stroke_path` に委ねる）を保ったまま、同一の `(bx, by)` に対して `reach` と `i32::MAX` の閾値比較だけを行う。

また、`draw_outline && fits && within` を満たす通常の高速経路では、`to_device_fitting` を直接呼んで `Result` 包装や `if fits` および `if !within` の頂点ごとの分岐を行わない専用の輪郭走査経路を設ける。
あわせて、`!clipping`（`max_points == usize::MAX`）時には毎セグメントの点数上限検査を省き、`to_device_fitting` と `round_shift_i64` に `#[inline]` を付与して変換行列の `i128` 展開をコンパイラがループ外へ括り出せる形に整える。

## 実装しないこと

- 曲線の平坦化許容誤差 `FLATNESS`（`ONE64 / 16`）、最大再帰深さ `MAX_DEPTH`（`16`）、および `mid` の `>> 1` 丸め規則の変更。
- `to_device`、`to_device_fitting`、`fits_within`、`stroke_margin` における固定小数点演算の順序、丸め規則、およびオーバーフロー判定基準の変更。
- 出力バイト列を変える曲線近似やグリフ座標の簡易丸め（[ADR 0001](0001-scope-golem-contract-and-determinism.md) と [ADR 0011](0011-speed-up-without-changing-bytes.md) を遵守する）。
- `Canvas::fill` の密グリッド直合成、`png::zlib`、`choose_filter_into`、および `cff::gid` のキャッシュ設計（別 ADR の範囲とする）。
- [Cargo.toml](../../Cargo.toml) への外部クレート追加。

## 不変条件

- I1: 任意の始点、制御点列、`Frame`、`flatness` 上限、および `max_points` 上限（直線退化曲線、画面内完全包含曲線、画面外横断曲線、および領域外完全包含曲線を含む）に対して、変更後の `try_flatten_curve_into` と `Path::curve_to_flat_limited` が生成する頂点列と戻り値 `bool` は、変更前の実装と全要素で完全に一致する。
- I2: 任意のフォント、文字、テキスト描画モード（`Tr` 0 から 7）、および座標変換行列（座標オーバーフロー境界のグリフを含む）に対して、変更後の `Renderer::draw_glyph_outline` を経由する描画の成否、エラーメッセージ、PPM 出力バイト列、および PNG 出力バイト列は、変更前の実装と 1 バイトも違わない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 直線退化曲線（零長曲線、共線制御点、`flatness == limit` および `limit + 1` 境界） | `try_flatten_curve_into` と `curve_to_flat_limited` の頂点列および戻り値が変更前と完全一致する | I1 |
| 画面内完全包含曲線（入口で `!frame.reaches` を満たす曲線および細分途中で `Frame` 内に収まる曲線） | `Frame::holds` 短絡後も全細分頂点と `max_points` 打ち切り位置が変更前と完全一致する | I1 |
| 画面外横断曲線と領域外完全包含曲線（`frame.holds` を満たす曲線、左領域往復曲線、境界接触曲線） | 領域外曲線は終点 1 点に短絡され、横断曲線は変更前と同一の頂点列を出力する | I1 |
| 座標オーバーフロー境界のグリフ（`fits_with_extent` の境界、`Tr 1` と `Tr 2` の `reach` 境界、および `text_clip` 上限境界） | `fits` と `within` の判定、エラー発生の有無と文言、および画素出力が変更前と一致する | I2 |

## 受けいれ条件

- A1: 144 dpi の `kanikosen.pdf`（129 ページ、`--format ppm --jobs 1` および `--jobs 4`）をリリースビルドで変更前後交互に 3 回以上計測し、経過時間の中央値が短縮されることを確認して結果を `docs/benchmarks/` に記録する。
- A2: ゴールデンファイル（`tests/golden/*.png` および `tests/fixtures/golem/*.sha256`）を一切変更せずに `cargo test --locked --offline` の全テストが合格する。

## テスト設計

- `adr0128_i1_curve_flatten_matches_previous`: 直線退化曲線、画面内完全包含曲線、画面外横断曲線、領域外完全包含曲線、および `Frame` 境界座標を含む擬似乱数曲線群に対して、`max_points` を `0`、`1`、`2`、途中値、および `usize::MAX` に変えながら `try_flatten_curve_into` と `Path::curve_to_flat_limited` を呼び出し、変更前実装と出力頂点列および戻り値が完全一致することを検証する（`I1`）。
- `adr0128_i2_glyph_outline_dispatch_matches_previous`: `fits_with_extent` と `fits_within` の境界値付近の変換行列、座標オーバーフロー境界のグリフ、およびテキスト描画モード 0 から 7 の組み合わせについて、変更後の `draw_glyph_outline` を通じた描画出力、クリッピングパス、および `glyph stroke outside the range of coordinates` 等のエラー有無と文言が変更前と一致することを検証する（`I2`）。
- `A1` のベンチマーク計測: リリースビルドの `shem render --dpi 144 --format ppm` を `--jobs 1` と `--jobs 4` の双方で `kanikosen.pdf` に対して変更前後交互に 3 回以上実行し、経過時間の中央値と全ページ PPM 出力のバイト一致を確認して `docs/benchmarks/` に記録する（`A1`）。
- `A2` の回帰確認: `tests/golden/` と `tests/fixtures/` に変更がない状態で `cargo test --locked --offline` を実行し、単体テストと統合テストの全件合格を確認する（`A2`）。

## トレードオフ

`try_flatten_curve_into` の領域内外経路の分離と `draw_glyph_outline` の高速パス専門化により、関数内の分岐構造とソースコード行数はわずかに増える。
しかし、既存の分割条件、固定小数点の丸め規則、およびオーバーフロー検査の定義は変えないため、挙動の乖離や新たな近似誤差は生じない。

また、出力バイト完全一致の制約内で対象となるホットスポット比率が 144 dpi で数%規模に限られるため、単独での絶対短縮幅は控えめになる。
そのため、ベンチマーク（`A1`）で明確な短縮が実測されない箇所については無理に残さず、効果が確認された最適化のみを取り込む判断をとる。

## 参考文献

- [ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md)
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0011: 出力のバイト列を変えない高速化（フォントの使い回しなど）](0011-speed-up-without-changing-bytes.md)
- [ADR 0015: PNG の書き出し、描画、Flate の展開を、バイト列を変えずに速くする](0015-faster-png-render-and-decoding.md)
- [ADR 0022: キャンバスの外の線分と曲線に、バイト列を変えずに時間をかけない](0022-no-work-for-geometry-off-the-canvas.md)
- [ADR 0122: ラスタライズの微小線分処理と曲線平坦化を高速化する](0122-optimize-raster-row-piece-and-flatten.md)
- [src/raster.rs](../../src/raster.rs#L231-L446)
- [src/render.rs](../../src/render.rs#L131-L187)
- [src/render.rs](../../src/render.rs#L564-L600)
- [src/render.rs](../../src/render.rs#L1450-L1571)
