# グリフ共有、ラスタライズ、PNG エンコードの CPU 最適化調査

## 概要

本調査では、[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)〜0122 反映後の最新コミット（`9cd6f7e`）を対象に、`xctrace` Time Profiler による CPU ホットスポット分析とソースコード精査を行い、次の 3 領域における最適化余地を調べた。

1. **よく使うグリフ輪郭やビットマップの共有方法**
2. **`Canvas::fill` 以降のラスタライズ処理**
3. **`png::encode_png` 側の CPU 処理（`zlib` / `choose_filter_into` / `adler32`）**

`kanikosen.pdf`（129 ページ、144 dpi PNG、`--jobs 1`）を計測した結果、`shem::main` の総サンプル 1,440 のうち **`png::encode_png` が 51.9%（内 `png::zlib` が 42.7%）**、**`Renderer::draw_glyph_outline` が 33.3%（内 `Canvas::fill` が 21.4%、曲線平坦化が 6.5%）** を占めた。一方、フォントと輪郭キャッシュの `OnceLock` 初期化は 0.7%〜0.8% に留まり、スレッド間ロック競合は支配的ではない。

したがって、出力バイト完全一致（[ADR 0001](../adr/0001-scope-golem-contract-and-determinism.md) および [ADR 0011](../adr/0011-speed-up-without-changing-bytes.md)）を保ったまま効く改善として、**ワーカーローカルの厳密位相グリフキャッシュ**、**`Canvas::fill` の垂直線分専用化と 0/255 ラン合成および定数乗算シフト化**、**`deflate_with` のハッシュ表再利用と 2 バイト先行比較および `row == prev` 時のフィルタ種別 2 即決** が有望である。出力バイト変更を許容する新 ADR を設ける場合は、`deflate_with` の `MAX_CHAIN` 短縮（128→8〜32）やフィルタ候補限定が大きい効果を持つ。各改善案の試作ベンチマーク、300 dpi での最新 `xctrace` 再計測、および実文書でのグリフ位相ヒット率実測は本調査では未実施である。

## 範囲と方法

基準コミットは `main` の `9cd6f7e`（[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)、[0121](../adr/0121-reduce-check-pages-allocations.md)、[0122](../adr/0122-optimize-raster-row-piece-and-flatten.md) 反映後）である。実行環境は macOS arm64（Apple M1 Max、メモリ 64 GiB、`rustc 1.100.1 (20ddd0171 2026-11-25)`）である。

プロファイル計測では、`CARGO_PROFILE_RELEASE_DEBUG=1` 付きでビルドした release バイナリに対し、`xcrun xctrace record --template 'Time Profiler'` で `tests/fixtures/golem/kanikosen.pdf`（129 ページ、`--dpi 144 --format png --jobs 1`）を実行し、`shem::main` を含むサンプル数 1,440（全体 1,442）の inclusive サンプル数と self サンプル数を集計した。対象外とした項目は、300 dpi での最新トレース採取、musl 環境での計測、各最適化案の試作実装とベンチマーク比較である。

## 最新プロファイル分析（`9cd6f7e`）

[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)、[ADR 0121](../adr/0121-reduce-check-pages-allocations.md)、[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md) の適用により、`Session::check_pages` は旧調査の 12.3% から 5.0% へ、`choose_filter_into`（旧 `choose_kind` + `filter_into`）は 11.1% から 6.1% へ、`flate::adler32` は 3.1% から 1.2% へ低下した。その結果、CPU 負荷は `png::zlib` と `draw_glyph_outline` の 2 箇所へ一段と集中している。

```mermaid
flowchart LR
  Main["shem::main (1,440 samples = 100%)"] --> RenderPages["Session::render_pages: 94.0% (1,354)"]
  Main --> CheckPages["Session::check_pages: 5.0% (72)"]
  RenderPages --> EncodePng["png::encode_png: 51.9% (748)"]
  RenderPages --> Interpret["interpret_ops / render_to_workspace: 41.0% / 36.5%"]
  EncodePng --> Zlib["png::zlib (deflate_with + match_length): 42.7% (615)"]
  EncodePng --> Filter["png::choose_filter_into: 6.1% (88)"]
  EncodePng --> Adler["flate::adler32: 1.2% (17)"]
  EncodePng --> Chunk["png::chunk: 1.2% (17)"]
  Interpret --> DrawGlyph["Renderer::draw_glyph_outline: 33.3% (480)"]
  DrawGlyph --> CanvasFill["Canvas::fill: 21.4% (308)"]
  DrawGlyph --> Flatten["curve_to_flat_limited / split: 6.5% (93)"]
  DrawGlyph --> Transform["trace_outline + to_device_fitting + concat: ~5.3%"]
  CanvasFill --> RowPiece["render_row_piece: 9.7% (140)"]
  CanvasFill --> PaintRun["paint_run (fill closure): 3.3% (48)"]
```

| 関数・処理（デマングル後） | Inclusive (割合) | Self (割合) | 位置と主な役割 |
| --- | ---: | ---: | --- |
| `Session::render_pages` | 1,354 (94.0%) | — | ページ描画と PNG 出力全体 |
| `png::encode_png` | 748 (51.9%) | — | PNG フィルタ・圧縮・チャンク生成 |
| `png::zlib`（内 `match_length` 含む） | 615 (42.7%) | 549 (38.1%) + 65 (4.5%) | 固定 Huffman Deflate と Adler-32 連結 |
| `png::choose_filter_into` | 88 (6.1%) | 87 (6.0%) | 行単位の 1 パスフィルタ選択（[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)） |
| `png::chunk` | 17 (1.2%) | 15 (1.0%) | CRC-32 計算とチャンク書出し |
| `flate::adler32` | 17 (1.2%) | 17 (1.2%) | 32 レーン Adler-32 計算（[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)） |
| `Renderer::draw_glyph_outline` | 480 (33.3%) | 23 (1.6%) | グリフ座標変換・平坦化・塗り |
| `Canvas::fill` | 308 (21.4%) | 120 (8.3%) | スキャンライン変換と画素合成 |
| `raster::render_row_piece` | 140 (9.7%) | 134 (9.3%) | 行内線分のセルカバレッジ計算（[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md)） |
| `Canvas::fill::{closure#0}` (`paint_run`) | 48 (3.3%) | 48 (3.3%) | α ランから RGB 画素への合成 |
| `curve_to_flat_limited` / `split` | 93 (6.5%) | 9 + 82 (6.3%) | 3 次ベジェ曲線の再帰平坦化 |
| `draw_glyph_outline::{closure#1}::{closure#0}` | 34 (2.4%) | 34 (2.4%) | `to_device_fitting` と境界検査 |
| `Font::outline_and_extent` | 25 (1.7%) | 4 (0.3%) | グリフ未変換輪郭の `OnceLock` 取得 |
| `Session::check_pages` | 72 (5.0%) | — | 全ページ事前検査（[ADR 0121](../adr/0121-reduce-check-pages-allocations.md)） |
| `cli::write_file` | 50 (3.5%) | — | 一時ファイル作成・書出し・リネーム |

この分布から、すでに `Font::outline_and_extent` や `FontCache::get` の `OnceLock` 初期化は合計 2% 未満であり、フォント共有のロックを嫌ってフォント自体をスレッド別に複製する理由はないと分かる。むしろ、1 グリフごとに輪郭取得後に行っている座標変換、曲線平坦化、`Canvas::fill`（計 33.3%）と、`png::zlib`（42.7%）が主要な削減対象である。

## 詳細 1: よく使うグリフ輪郭やビットマップの共有方法

### 現状の共有単位と毎回の再計算コスト

`src/font.rs` の `FontCache`（[src/font.rs:1594](../../src/font.rs#L1594)）は文書内の間接参照フォントを `Arc<Font>` として共有し、各 `Font` は `Outlines = Arc<[OnceLock<Result<OutlineAndExtent>>]>`（[src/font.rs:100](../../src/font.rs#L100)）に未変換の `Arc<[Segment]>` と XY 最大絶対値を GID ごとに保持する。また、代替フォントや Unicode 描画の輪郭は `Programs::substitutes`（[src/font.rs:430](../../src/font.rs#L430)）を通じてドキュメント全体で共有される。

一方で、`Renderer::draw_glyph_outline`（[src/render.rs:1450-1505](../../src/render.rs#L1450-L1505)）では `Outlines` とスレッド単位の `Workspace` バッファ（`glyph`、`segments`、`scratch`）しか再利用していない。そのため、同じ文字を同じ大きさおよび同じ向きで描画する場合でも、1 グリフごとに `glyph_to_device` 行列合成、`trace_outline` による全制御点のデバイス座標変換、`curve_to_flat_limited` による 3 次ベジェ平坦化、`Canvas::fill` によるラスタライズを毎回やり直している。

### 改善案と決定性・並列性の制約

| 案 | キャッシュ内容とキー | 削減できるコスト | 制約・注意点 |
| --- | --- | --- | --- |
| A. カバレッジビットマップキャッシュ | `(Outlines識別子, GID, 線形部(a,b,c,d), サブピクセル位相(frac(e), frac(f)), flatness)` をキーに `(w, h, ox, oy, alphas: Arc<[u8]>)` を保持 | 座標変換・曲線平坦化・セル化・`alpha()` 算出をすべて省略（`paint_run` のみ実行） | `render_mode == 0`（塗りのみ）かつ画面外 1 線分化（`Frame::holds`）が効かない画面内グリフに限定。`Paint::Rgb` / `Ink` / `Pattern` / `Capture` / `Clip` のいずれにも合成流用可能 |
| B. 平坦化済み相対 `Path` キャッシュ | A と同じキーで、整数平行移動を除いた平坦化済み `Path` を保持 | 座標変換・`curve_to_flat_limited` を省略 | `stroke` や `text_clip`（`render_mode >= 4`）にも使えるが、`Canvas::fill`（21.4%）は残る |
| C. 事前ウォームアップ | 描画前の `Outlines` やビットマップ先読み | 初回展開の平準化 | `Session::check_pages` が全ページの `Outlines` を既に解釈済みのため輪郭面の効果は薄い。ビットマップは変換行列の事前予測が困難 |
| D. スレッド別フォントコピー | フォントや `Outlines` をスレッドごとに複製 | `OnceLock` / `Mutex` の同期排除 | `FontCache::get` はセル取得時のみロックし、`Outlines` は初期化後ロックフリーであるため、複製は重複解釈とメモリ増を招く（非推奨） |

案 A と案 B で最も重要な制約は、[ADR 0001](../adr/0001-scope-golem-contract-and-determinism.md) と [ADR 0011](../adr/0011-speed-up-without-changing-bytes.md) が要求する**出力バイト完全一致（決定性）**である。`to_device_fitting`（[src/render.rs:131](../../src/render.rs#L131)）は `t.raw()` の全下位ビットを含めて丸めるため、サブピクセル位相を 1/4 px や 1/16 px へ量子化するとピクセル値が変化し得る。バイト一致を保つには、**平行移動 `(e, f)` の小数部が厳密に一致し、整数ピクセル分だけずれた再利用**に限定する必要がある。通常横書きでは文字送り幅の端数で X 位相が毎文字ずれる場合がある一方、日本語縦書きのように X 座標や行送りが整数境界や同一位相に揃う文書では厳密位相でも高いヒット率が期待できる。

並列設計では、`Session` 共有の `Mutex` テーブルへ 1 グリフごとにアクセスすると文字単位のロック競合を招く可能性がある。`Workspace`（ワーカーローカル、[src/render.rs:2686](../../src/render.rs#L2686)）に容量上限（例: 数 MiB）付きの小さな LRU キャッシュを置けば、ロック不要かつ `--jobs` 数非依存の決定性を保ったまま、同一ページ内の頻出文字から順にカバレッジ再利用を行える。

## 詳細 2: `Canvas::fill` 以降のラスタライズ処理

### 現状の経路と残るボトルネック

`src/raster.rs` の `Canvas::fill`（[src/raster.rs:1910](../../src/raster.rs#L1910)）は `visit_rows`（[src/raster.rs:998](../../src/raster.rs#L998)）を呼び、`grid_bounds`（[src/raster.rs:934](../../src/raster.rs#L934)）の面積 `rows * cols <= MAX_GRID`（65,536）なら密グリッド経路、超過時は疎セル経路を通る。[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md) では `render_row_piece`（[src/raster.rs:805](../../src/raster.rs#L805)）に単一列高速パスが入り、PPM `--jobs 4` で 10.65% の短縮を得たが、プロファイル上は依然として `Canvas::fill` 全体が 21.4%（`render_row_piece` 9.7%、`Canvas::fill` 本体 8.3%、`paint_run` 3.3%）を占める。

| 対象箇所 | 現状のボトルネック要因 | 改善案 | 決定性・注意点 |
| --- | --- | --- | --- |
| `render_line` / `render_row_piece`（`src/raster.rs:774, 805`） | 水平線分（`y0 == y1`）のみ早期リターンし、垂直線分（`x0 == x1`）でも `crossings_within` と `Carrier` 補間を実行している。また `render_row_piece` 内で毎回 `ay.min(by).div_euclid(ONE64)` を計算している | `x0 == x1` の垂直線分専用パスを設け、行跨ぎごとに `row` を増減させてセル加算する。一般線分でも `render_line` 側で `row` を引き継ぐ | 垂直線分は補間誤差がないため出力完全一致。負座標や終端境界での `div_euclid` と一致する境界処理が必要 |
| `visit_rows` 密経路と `paint_run`（`src/raster.rs:1018, 2075`） | `grid`（`(i64, i64)` 16B/cell）→ `alphas: Vec<u8>` 書き出し → `paint_run` の 2 パスになる。`paint_run` は 1 画素ずつ `a == 0`/`255` 分岐と `/ 255` 除算（`composite`, `paint_black`）を実行する | `alphas` を経由せずスパン走査から直接合成する、または `0` ランのスキップ・`255` ランの一括塗りつぶしを行う。`/ 255` は `[0..=255]` で厳密一致する乗算シフト（例: `(n * 0x8081) >> 23`）や SIMD 化へ置き換える | `/ 256` 等の近似丸めは全 fixture バイト一致（[ADR 0001](../adr/0001-scope-golem-contract-and-determinism.md)）に反するため不可 |
| `Scratch::grid` と疎セル経路（`src/raster.rs:1018, 1079`） | 密グリッドは `(i64, i64)` で最大 1 MiB と大きく L1 に乗りづらい。疎経路は `cells`（24B/cell）全ソート後に `pixels`（24B/px）→ `alphas` の 3 段コピーが発生する | 座標幅・エッジ数が安全域内のときに `grid` を `(i32, i32)` へ狭幅化する。疎経路を行バケット化して `pixels` 中間配列を省く | `i32` 化には多重重なり・巨大座標でのオーバーフロー防止ガードが必須 |
| `try_flatten_curve_into`（`src/raster.rs:413`） | 再帰 `split` と毎段の `flatness`・`frame.holds` 判定が CPU の約 6.5% を占める | Wang 式等による事前等分割見積もりは **非推奨** | `try_flatten_curve_into` は整数右シフト `>> 1` の de Casteljau 中点と `flatness` / `frame.holds` 打ち切りで 1/256 px 単位の頂点が決まるため、別式は丸め差を生む |

## 詳細 3: `png::encode_png` 側の CPU 処理（`zlib` / `choose_filter_into` / `adler32`）

### [ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md) 後の現状とコスト要因

`src/png.rs` の `encode_png`（[src/png.rs:860-888](../../src/png.rs#L860-L888)）は、[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md) により `choose_filter_into` + `filter_row_and_cost` の 1 パス化と 32 レーン `adler32` を導入済みである。その結果、144 dpi における `choose_filter_into` は 6.1%、`adler32` は 1.2% まで下がり、残る最大ボトルネックは **`png::zlib`（42.7%：ほとんどが `deflate_with` と `match_length`）** となった。

`deflate_with`（[src/png.rs:479-633](../../src/png.rs#L479-L633)）が重い主因は 4 点ある。第 1 に、一致探索が `MAX_CHAIN = 128`（[src/png.rs:253](../../src/png.rs#L253)）まで `prev` 配列を辿るため、文字縁のアンチエイリアスやフィルタ残差のように完全一致が伸びない箇所でランダムアクセスと分岐予測ミスが多発する。第 2 に、長い一致が見つかった区間 `i..i+best_len` でもすべての 3 バイトウィンドウで `hash3` 計算と `head` / `prev` 更新を行っている。第 3 に、ページごとに `head` / `prev`（各 65,536 要素、計 256 KiB）を確保および初期化している。第 4 に、`zlib`（[src/png.rs:647-652](../../src/png.rs#L647-L652)）が `deflate` の戻り値 `Vec` を別 `Vec` へコピーし、`adler32` が完了後の `raw` 全体を再走査している。

### 高速化手法と出力バイト一致への影響

| 分類 | 最適化手法 | 期待効果と根拠 | 影響・制約 |
| --- | --- | --- | --- |
| バイト一致を維持 | `row == prev` 時のフィルタ種別 2（Up）即決 | `choose_filter_into`（[src/png.rs:802](../../src/png.rs#L802)）で `best_cost > 0` かつ `row == prev` なら種別 2 が必ず費用 0 で勝つため、種別 1・3・4 の計算を丸ごと省ける | 出力完全一致（先頭から最小種別が勝つ規約とも整合） |
| バイト一致を維持 | `adler32` の行単位ストリーミング化 + `zlib` 出力のゼロコピー化 | `encode_png` で行確定直後（L1 上）に `adler32` を更新し、`deflate_with` が `0x78 0x01` ヘッダ付きバッファへ直接書けば `raw` 再走査とコピーを廃止できる | 出力完全一致。300 dpi で特に効く |
| バイト一致を維持 | `deflate_with` の `head`/`prev` 再利用（世代タグ）と `match_length` 前段の 2 バイト先行比較 | `head`/`prev` 256 KiB のページ毎確保・ゼロ初期化を省き、連鎖探索時の不要な `match_length` 呼出を減らす | 出力完全一致。探索ロジックを変えない範囲で適用可 |
| バイト列変更あり（要新 ADR） | `MAX_CHAIN` 短縮（128 → 32 / 16 / 8）または遅延一致削減 | `deflate_with`（42.7%）の探索長を直接減らせる。[ADR 0016](../adr/0016-options-past-byte-identical-speed.md) の試作では `MAX_CHAIN` 短縮により PNG 書出しが最大 35% 高速化（サイズ +1.1%〜+9.0%） | 出力バイトが変わるため `tests/golden/*.png`・`reference_tests`・[ADR 0007](../adr/0007-png-output-resolution-and-cli.md)・[ADR 0015](../adr/0015-faster-png-render-and-decoding.md)・[ADR 0019](../adr/0019-faster-deflate-sweep-and-operands.md) の更新と新 ADR が必要 |
| バイト列変更あり（要新 ADR） | フィルタ候補限定（例: `None`/`Up`/`Sub` のみ、Paeth 除外） | `choose_filter_into` の最重量種別 `paeth` を省ける | 出力サイズ増とのトレードオフ。新 ADR が必要 |

## 優先度整理と再現手順・残る問い

直近の実装優先度は、バイト完全一致を保ったまま単体効果が見込める順に、(1) **`png::encode_png` と `deflate_with` のバイト一致維持改善**（`row == prev` 即決、ハッシュ表再利用、2 バイト先行比較、`adler32` 行ストリーミング＋ゼロコピー）、(2) **`Canvas::fill` の垂直線分専用化と 0/255 ランおよび定数乗算シフト合成**、(3) **ワーカーローカルの厳密位相グリフキャッシュ**（縦書き等での実効ヒット率を先に計測してから採否判定）とするのが合理的である。出力サイズ増を許容できる場合は `MAX_CHAIN` 短縮が最も大きく効くため、新 ADR として別途検討に値する。

### 再現手順（`9cd6f7e` 上の `xctrace` 計測）

```sh
CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_DEBUG=1 cargo build --release --locked --offline
xcrun xctrace record --template 'Time Profiler' --output /tmp/shem_trace_latest.trace --launch -- \
  ./target/release/shem render --dpi 144 --format png --jobs 1 tests/fixtures/golem/kanikosen.pdf /tmp/shem_out_latest
xcrun xctrace export --input /tmp/shem_trace_latest.trace \
  --xpath '/trace-toc/run[@number="1"]/data/table[@schema="time-profile"]' > /tmp/shem_profile.xml
```

### 残る問い

- 300 dpi における `9cd6f7e` 時点の `xctrace` ホットスポット比率（`adler32` や `try_flatten_curve_into` の割合変化）。
- `kanikosen.pdf`（縦書き）および `complex-vertical.pdf` における厳密サブピクセル位相でのグリフキャッシュ実効ヒット率と速度差。
- `deflate_with` の世代タグ付きハッシュ表再利用と 2 バイト先行比較、および `Canvas::fill` の垂直線分専用化・0/255 ラン合成の試作実測値。

## 参考文献

- [P1] shem コミット `9cd6f7e` に対する `xcrun xctrace` Time Profiler 計測結果（2026-12-17 実施、Apple M1 Max、macOS arm64、`tests/fixtures/golem/kanikosen.pdf` 129 ページ、144 dpi PNG、`--jobs 1`、`main_samples=1,440`）。
- [P2] shem ソースコード（`9cd6f7e`）: [src/font.rs](../../src/font.rs#L100)、[src/font.rs:430](../../src/font.rs#L430)、[src/font.rs:1486-1532](../../src/font.rs#L1486-L1532)、[src/font.rs:1594-1635](../../src/font.rs#L1594-L1635)。
- [P3] shem ソースコード（`9cd6f7e`）: [src/render.rs:1450-1555](../../src/render.rs#L1450-L1555)、[src/render.rs:2686](../../src/render.rs#L2686)、[src/render.rs:3355](../../src/render.rs#L3355)。
- [P4] shem ソースコード（`9cd6f7e`）: [src/raster.rs:231](../../src/raster.rs#L231)、[src/raster.rs:413](../../src/raster.rs#L413)、[src/raster.rs:774-889](../../src/raster.rs#L774-L889)、[src/raster.rs:998-1112](../../src/raster.rs#L998-L1112)、[src/raster.rs:1910](../../src/raster.rs#L1910)、[src/raster.rs:2075-2100](../../src/raster.rs#L2075-L2100)。
- [P5] shem ソースコード（`9cd6f7e`）: [src/png.rs:253](../../src/png.rs#L253)、[src/png.rs:479-652](../../src/png.rs#L479-L652)、[src/png.rs:766-888](../../src/png.rs#L766-L888)、[src/flate.rs:12-45](../../src/flate.rs#L12-L45)。
- [P6] 関連 ADR: [ADR 0001](../adr/0001-scope-golem-contract-and-determinism.md)、[ADR 0011](../adr/0011-speed-up-without-changing-bytes.md)、[ADR 0016](../adr/0016-options-past-byte-identical-speed.md)、[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)、[ADR 0121](../adr/0121-reduce-check-pages-allocations.md)、[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md)。
- [P7] 前回調査: [shem のさらなる高速化余地に関するプロファイルとアロケーション調査](2026-12-17-further-speedup-opportunities.md)。
