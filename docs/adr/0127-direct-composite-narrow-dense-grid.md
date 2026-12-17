# ADR 0127: 密グリッドの i32 狭幅化と Canvas::fill の直接合成によりラスタライズを高速化する

Status: accepted-pending

## 文脈

[ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md) の `xctrace` Time Profiler によると、`kanikosen.pdf`（129 ページ）を描画する際の CPU サンプルのうち、`Canvas::fill` は 144 dpi で 25.1%、300 dpi で 20.8% を占めている。
[ADR 0123](0123-reduce-deflate-max-chain.md) によって Deflate 探索を短縮した現在、描画側の最大ホットスポットは `Canvas::fill` とその内部の密グリッド経路（`rows * cols <= MAX_GRID`）に移っている。

一方、[ADR 0001](0001-scope-golem-contract-and-determinism.md)、[ADR 0011](0011-speed-up-without-changing-bytes.md)、および [ADR 0122](0122-optimize-raster-row-piece-and-flatten.md) が定めるとおり、描画経路の高速化では全画素と全出力バイト列を 1 バイトも変えてはならない。
現在の密グリッド経路は各セルに 16 バイトの `(i64, i64)` を確保して走査し、さらに算出された不透明度をいったん `alphas: Vec<u8>` へ書き出してから `Canvas::fill` のクロージャで読み戻している。

そのため、出力バイト列の完全一致を保ったまま、密グリッド経路の作業メモリ帯域と中間配列の往復を削減する余地がある。
本 ADR では、オーバーフローしない安全域で `Scratch::grid` を 8 バイトの `(i32, i32)` へ狭幅化し、あわせて `Canvas::fill` の密グリッド走査から中間配列 `alphas` を経由せず直接ピクセル合成する設計を定める。

## 調査した事項

[src/raster.rs](../../src/raster.rs#L897-L906) では、`Scratch` が `grid: Vec<(i64, i64)>`、`spans: Vec<(i64, i64)>`、および `alphas: Vec<u8>` を保持し、密グリッドの最大セル数は `MAX_GRID: i64 = 1 << 16`（65,536 セル）と定義されている。
1 セルあたり 16 バイトを要するため、最大グリッド時の `grid` の作業領域は 1 MiB に達し、セル加算、スパン走査、および走査後の `.fill((0, 0))` ゼロクリアのすべてで 16 バイト単位の読み書きが発生している。

また、[visit_rows](../../src/raster.rs#L998-L1078) の密グリッド経路は、各行の走査範囲 `first..=hi` に対して `alpha(cover * 2 * ONE64 - area, rule)` を計算して `alphas: Vec<u8>` に詰め、[Canvas::fill](../../src/raster.rs#L1910-L1923) のコールバックで [paint_run](../../src/raster.rs#L2075-L2081) を通じて `self.pixels` へ合成している。
さらに、走査後の右端領域（`tail < w` かつ `a > 0`）でも `alphas.clear()` と `alphas.resize((w - tail) as usize, a)` によって同一値の `u8` を配列へ書き出してから再読込している。

なお、密グリッドの各セルに足される `cover` と `area` の大きさは、[render_line](../../src/raster.rs#L774-L796)、[render_row_piece](../../src/raster.rs#L805-L862)、および [cell](../../src/raster.rs#L866-L877) の計算構造によって厳密に上界が定まる。
`render_line` は線分を行境界 `k * ONE64`（`ONE64 = 256`）で分割し、`render_row_piece` は `0 <= row < area.height` の行内に収まる区間だけを処理するため、1 回の `add` 呼び出しにおける高さの変化量は常に `|height| <= ONE64 = 256` に収まる。
`cell` における水平相対位置 `fx0` と `fx1` も `[0, 256]` の範囲にあるため、1 辺が 1 セルへ加える値の絶対値は `|cover| <= 256`、`|(fx0 + fx1) * height| <= 512 * 256 = 131_072 = FULL`（[src/raster.rs](../../src/raster.rs#L19)）となる。
キャンバスの左外（`col == -1`）は `area = 0` で `|cover| <= 256` のみを加える。

さらに、[for_each_edge](../../src/raster.rs#L921-L928) が生成する線分は、2 点以上を含む部分パスごとにその頂点数と同数であるため、パス全体の総辺数は常に `path.points().len()` 以下である。
1 本の直線分は同一の行を最大 1 回、その行内の同一の列を最大 1 回しか通過しないため、1 本の辺が同一セルへ加算する回数は高々 1 回に限られる。
したがって、総頂点数が `MAX_DENSE_POINTS = (i32::MAX as usize) / (FULL as usize) = 16_383` 以下であれば、すべてのセルで `|cover| <= 16_383 * 256 = 4_194_048` かつ `|area| <= 16_383 * 131_072 = 2_147_352_576 <= i32::MAX`（`2_147_483_647`）が成り立ち、各セルの積算値が `i32::MIN..=i32::MAX` から溢れることはない。

一方、[visit_rows](../../src/raster.rs#L998-L1005) は `Canvas::fill` だけでなく [Canvas::fill_within](../../src/raster.rs#L1928-L1952)、[Capture::fill](../../src/raster.rs#L2035-L2055)、[visit_coverage](../../src/raster.rs#L978-L993)、[Clip::intersect_into](../../src/clip.rs#L113)、[Mask::from_path](../../src/render/pattern.rs#L420)、および [picture::draw](../../src/picture.rs#L1293) からも呼ばれている。
これらの呼び出し元は行スライス `&[u8]` を前提とする既存インタフェースを維持する必要があるため、`Canvas::fill` に専用の直接合成経路を設けつつ、汎用 `visit_rows` でも同じ狭幅化グリッドと安全域判定を共有できる。

## 実装すること

決定性と出力バイト完全一致を一切変えずに、以下の 3 点を実装する。

### 1. `Scratch::grid` の `(i32, i32)` 狭幅化

[Scratch](../../src/raster.rs#L897-L903) の `grid` フィールドを `Vec<(i64, i64)>` から `Vec<(i32, i32)>` へ変更し、1 セルあたりの記憶幅を 16 バイトから 8 バイトへ半減させる。
スパン走査時の行累積 `cover` は 64 ビットレジスタの `let mut cover: i64 = 0;` として保持し、各スロットの `(c, area): (i32, i32)` を `i64::from` で拡張して既存の式 `alpha(cover * 2 * ONE64 - i64::from(area), rule)` を計算する。
走査後のゼロクリアも `(0i32, 0i32)` の充填へ変更する。

### 2. オーバーフロー防止の安全条件と `i64` 疎セル経路へのフォールバック

密グリッド経路（`Scratch::grid`）に入る前の事前判定として、以下の静的条件をすべて満たす場合のみ `(i32, i32)` 密グリッドを使用する。

- **グリッド寸法上限**: `grid_bounds(path, width, height)` が返す範囲について、`rows.checked_mul(cols).is_some_and(|n| n <= MAX_GRID)` を満たすこと。`rows >= 1` かつ `cols >= 1` であるため、この条件は格子添字が `0..65_536` の範囲に収まることを保証する。
- **座標幅の独立性**: `Point` は `i32` であり、`render_line` と `render_row_piece` が `i64`（必要に応じて `i128`）でキャンバス範囲 `0..height` と `0..width` にクリップしてからセルを生成するため、極端な座標（`i32::MIN..=i32::MAX`）を含むパスであっても 1 辺 1 セルあたりの寄与は `|cover| <= 256`、`|area| <= 131_072` に保たれる。
- **頂点数と辺数の上限**: `path.points().len() <= MAX_DENSE_POINTS`（`MAX_DENSE_POINTS = (i32::MAX as usize) / (FULL as usize) = 16_383`）を満たすこと。これにより、部分パス数や辺の重なり方によらず、すべてのセル積算値および行累積 `cover` が確実に `i32::MIN..=i32::MAX` の安全域に収まる。デバッグビルドでは `add` クロージャ内の `checked_add` を `debug_assert!` で検査し、不変条件を常時検証する。

上記の静的条件のいずれかを超過した場合（`rows * cols > MAX_GRID` または `path.points().len() > MAX_DENSE_POINTS`、すなわち 16,384 辺以上の多重重なりを含みうる場合）は、密グリッドを使わず直ちに既存の `i64` 疎セル経路（`cells: Vec<Cell>`、`Cell = (i32, i32, i64, i64)` の並べ替え、マージ、および `sweep_into`）へフォールバックする。
これにより、ホットパスの `add` クロージャ内に `checked_add` の分岐やロールバック処理を持ち込むことなく、全入力でオーバーフローを完全に防ぐ。

### 3. `Canvas::fill` 密グリッド経路の直接ピクセル合成

[Canvas::fill](../../src/raster.rs#L1910-L1923) では、上記の密グリッド条件を満たす場合に `alphas: Vec<u8>` への書き出しと読み戻しを行わず、スパン走査ループ内で直接 `self.pixels` を合成する。
具体的には、密グリッドの構築と行スパン管理を共通ヘルパとして切り出し、`Canvas::fill` の走査では次のとおり処理する。

- **アクティブスパン（`first..=hi`）**: 各セル `(c, area)` から `a = alpha(cover * 2 * ONE64 - i64::from(area), rule)` を求め、`alphas` へ積まずにその場で対応画素 `&mut self.pixels[(row * width + x) * 3..][..3]` へ `paint_black`（`rgb == [0, 0, 0]` の場合）または `paint_bytes`（それ以外の色の場合）を適用する。
- **右端の連続領域（`tail < w` かつ `a > 0`）**: `alphas.resize` を行わず、`&mut self.pixels[(row * width + tail) * 3..(row * width + width) * 3]` の各 3 バイト画素に対して定数 `a = alpha(cover * 2 * ONE64, rule)` を直接合成する。`a == 255` のときは画素ごとの分岐を省いて `[0, 0, 0]` または `rgb` を直接書き込む。
- **フォールバック経路および他の呼び出し元**: `Canvas::fill` で疎セル経路へフォールバックした場合、および `visit_rows` を呼ぶ他の機能（`Canvas::fill_within`、`Capture::fill`、`visit_coverage`、`Clip`、`Mask`、`picture::draw`）は、従来どおり `alphas: Vec<u8>` を介した行単位の走査または既存の `sweep_into` を用いる。`visit_rows` の密グリッド経路自体は狭幅化後の `Scratch::grid: Vec<(i32, i32)>` と `MAX_DENSE_POINTS` 判定を共有する。

## 実装しないこと

- `Canvas::fill_within`、`Capture::fill`、`Clip::intersect_into`、`Mask::from_path`、および `picture::draw` における `alphas` 経由の呼び出し規約変更（プロファイル上の支配割合が小さく、影響範囲を抑えるため `Canvas::fill` に限定する）。
- `Scratch::spans` の要素型変更や `unsafe` による境界チェック省略および SIMD 組み込み関数の導入。
- `alpha` の丸め規則、`composite`、`paint_bytes`、`paint_black` の算術式変更、および `MAX_GRID` の閾値変更。

## 型とデータ構造

[src/raster.rs](../../src/raster.rs#L897-L906) の `Scratch` と定数を次のように定義する。`MAX_DENSE_POINTS` は `FULL` と `i32::MAX` からコンパイル時に算出する定数とし、安全域の上限をコード上で明示する。

```rust
pub struct Scratch {
    cells: Vec<Cell>,
    grid: Vec<(i32, i32)>,
    spans: Vec<(i64, i64)>,
    pixels: Vec<(usize, usize, u8)>,
    alphas: Vec<u8>,
}

/// The largest number of points allowed in the `(i32, i32)` dense grid
/// so that accumulated cell `area` (`<= FULL` per edge) never overflows `i32`.
const MAX_DENSE_POINTS: usize = (i32::MAX as usize) / (FULL as usize); // 16_383
```

## 不変条件

- I1: 任意の `Path`、`FillRule`、`rgb`、および `Canvas` 寸法に対して、本変更後の `Canvas::fill` および `visit_rows` が生成する全画素と全出力バイト列は、既存の `(i64, i64)` 密グリッドと `alphas` 経由の実装が生成する出力と 1 バイトも違わない。
- I2: `rows * cols > MAX_GRID` となるパス、`path.points().len() > MAX_DENSE_POINTS`（16,384 辺以上の多重重なりを含む）となるパス、および `i32::MIN..=i32::MAX` の極端な座標を含むパスに対して、密グリッド経路は `i32` オーバーフローを起こさずに `i64` 疎セル経路へフォールバックし、既存の `i64` 実装と一致する正しい画素を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空パス（頂点数 0、1 点のみの部分パス、およびキャンバス外のみのパス） | どの画素も変更せず、既存実装と完全一致する | I1 |
| `1×1` の `Canvas`（列 `-1` のみにセルが入るパス、および列 `0` にセルが入るパス） | 左外カバーの引き継ぎと尾行処理を含めて既存実装と 1 バイトも違わない | I1 |
| 密グリッド上限 `MAX_GRID`（`rows * cols == 65_536` と超過境界 `65_537`） | `65_536` では `(i32, i32)` 密グリッドを通り、`65_537` では疎セル経路へ移り、双方とも既存実装と完全一致する | I1, I2 |
| 多重重なりで `i32` 境界付近（同一セルに 16,383 辺を重ねた入力と 16,384 辺を重ねた入力） | 16,383 辺では `i32` 安全域内（`±2,147,352,576`）で処理し、16,384 辺では疎セル経路へフォールバックして `NonZero` と `EvenOdd` の双方で正しい画素を返す | I1, I2 |
| 疎セル経路フォールバック（`rows * cols > MAX_GRID`、`points.len() > 16_383`、および `i32::MIN..=i32::MAX` 座標交差） | パニックや桁溢れを起こさず既存の `i64` 疎セル経路の結果と一致する | I1, I2 |

## 受けいれ条件

- A1: `kanikosen.pdf`（129 ページ）の 144 dpi PPM 出力（`--format ppm --jobs 1` および `--jobs 4`）をリリースビルドで変更前後と交互に 3 回以上計測し、単独ベンチマーク結果（壁時計時間、ユーザー CPU 時間、および全 129 ページ PPM のバイト一致確認）を `docs/benchmarks/` に記録する。
- A2: ゴールデン画像（`tests/golden/*.png`）および SHA-256 一覧（`tests/fixtures/golem/*.sha256`）を一切変更せずに、`cargo test --locked --offline`（`raster::`、`golden`、`fixtures` を含む全テスト）がすべて合格する。

## テスト設計

- `adr0127_i1_dense_direct_composite_matches_reference`: 空パス、1 点のみの部分パス、`1×1` キャンバス（列 `-1` のみと列 `0` を含む場合）、黒と任意色 RGB、`NonZero` と `EvenOdd`、右端連続領域（`tail < width`）、および `rows * cols == MAX_GRID` の境界パスを含む入力群に対し、変更後の `Canvas::fill` と `visit_rows` が従来の `(i64, i64)` 密グリッドと `alphas` 経由の参照実装と全画素で完全一致することを検証する（`I1`）。
- `adr0127_i2_dense_grid_i32_boundary_and_sparse_fallback`: 同一セルへ 16,383 辺を重ねて積算 `area` を `±2,147,352,576` に到達させるパス、16,384 辺を重ねて `MAX_DENSE_POINTS` を 1 点超過させるパス、`rows * cols == MAX_GRID + 1` のパス、および `i32::MIN..=i32::MAX` 座標を持つ交差パスについて、`NonZero` と `EvenOdd` の双方でオーバーフローやパニックを起こさず既存の `i64` 疎セル経路と同じ画素を返すことを検証する（`I2`）。
- `A1` の確認: リリースビルドの `shem render --dpi 144 --format ppm`（`--jobs 1` と `--jobs 4`）を基準版と変更後で交互に 3 回以上実行して出力ディレクトリの `diff -rq` 一致を確かめ、経過時間とユーザー CPU 時間の中央値を `docs/benchmarks/` に記録する。
- `A2` の確認: `git status` で `tests/golden/` と `tests/fixtures/golem/*.sha256` に変更がないことを確認した上で `cargo test --locked --offline` を実行し、全テストの合格を確かめる。

## トレードオフ

`Scratch::grid` を `(i32, i32)` に狭幅化し、`Canvas::fill` で `alphas` 配列を経由せず直接合成することで、最大 1 MiB あった密グリッドの読み書き帯域を半減させ、さらにスパン走査と尾行ランでの `u8` 書き込みと再読込を省ける。
また、安全域の判定を `path.points().len() <= MAX_DENSE_POINTS`（16,383 点以下）という `O(1)` の事前検査に限定したため、ホットパスである `add` クロージャ内に `checked_add` やロールバック用の分岐を増やさずに済む。

その一方で、総頂点数が 16,383 点を超える複雑なパスは、実際には同一セルに重ならなくても `rows * cols <= MAX_GRID` かどうかを問わず疎セル経路へ回る。
しかし、144 dpi や 300 dpi の本文描画における主要な呼び出し元はグリフアウトラインであり、通常のグリフ頂点数は数十から数百点程度であるため、この上限で密グリッドから外れる実用上の不利益は極めて小さい。
万一ベンチマーク（`A1`）で単独の短縮効果が認められない場合でも、出力バイト列が変わらない局所変更であるため容易に差し戻しまたは調整を判断できる。

## 参考文献

- [ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md)
- [src/raster.rs](../../src/raster.rs#L897-L1096)、[src/raster.rs](../../src/raster.rs#L1910-L1923)
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0011: 出力のバイト列を変えない高速化（フォントの使い回しなど）](0011-speed-up-without-changing-bytes.md)
- [ADR 0014: スレッドごとの作業用の場所を持ち、検査と塗りを速くする](0014-thread-workspaces-and-faster-check-and-fill.md)
- [ADR 0015: PNG の書き出し、描画、Flate の展開を、バイト列を変えずに速くする](0015-faster-png-render-and-decoding.md)
- [ADR 0019: Deflate の探索、密な格子の掃き出し、演算子の数を、バイト列を変えずに速くする](0019-faster-deflate-sweep-and-operands.md)
- [ADR 0022: キャンバスの外の線分と曲線に時間をかけない](0022-no-work-for-geometry-off-the-canvas.md)
- [ADR 0122: ラスタライズの微小線分処理と曲線平坦化を高速化する](0122-optimize-raster-row-piece-and-flatten.md)
