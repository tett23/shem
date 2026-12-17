# shem のさらなる高速化余地に関するプロファイルとアロケーション調査

## 概要

[前回のボトルネック調査](../research/2026-12-17-speedup-and-test-profiling.md) に基づく一連の施策（`golem_fixtures` と `golden` の並列化、[ADR 0116](../adr/0116-reduce-ci-job-stages-and-concurrency.md)、[ADR 0117](../adr/0117-split-remaining-heavy-tests.md)、[ADR 0118](../adr/0118-benchmark-test-profile-optimization.md)、[ADR 0119](../adr/0119-consolidate-integration-test-binaries.md)）を反映したうえで、製品バイナリ（`release`）にさらなる高速化の余地があるかをプロファイラ（`xcrun xctrace` の Time Profiler）と `GlobalAlloc` 計測で調べた。
結果、製品バイナリは 144 dpi の `kanikosen.pdf`（129 ページ）の PPM 出力が `--jobs 1` で 0.80 秒（`--jobs 4` で 0.39 秒）なのに対し、PNG 出力は `--jobs 1` で 1.81 秒（`--jobs 4` で 0.54 秒）であり、**PNG エンコードが 144 dpi で CPU サンプルの 41.5%、300 dpi で 50.2% を占める最大のホットスポット**であることが分かった。
また、アロケーション計測では `Session::render_pages` がワークスペース再利用により 129 ページ合計 2,716 回（3.08 MiB）に抑えている一方、`encode_png` は 129 ページで合計 430.13 MiB（出力 PNG 合計 21.16 MiB の約 20 倍）と 903 回の `realloc` を発生させており、`Session::check_pages` も 66,234 回（18.64 MiB）のアロケーションを行っていることを確認した。

## 範囲と方法

基準コミットは `main`（`8abc8a1`〜`1b60391`、PR #167 反映時点）とする。
実行環境は macOS arm64（Apple M1 Max、64 GiB）である。
CPU ホットスポットは `CARGO_PROFILE_RELEASE_DEBUG=1 cargo build --release --locked --offline` で生成したシンボル付きバイナリに対し、`xcrun xctrace record --template 'Time Profiler'` で `kanikosen.pdf`（129 ページ、`--jobs 1`、`--format png`、144 dpi と 300 dpi）を計測し、`xctrace export` の `tagged-backtrace` を集計した（`shem::main` の総サンプル数を 100% として比率を算出）。
アロケーション回数、`realloc` 回数、および合計確保バイト数は、一時的な計測バイナリに `GlobalAlloc` カウンタを組み込んで `kanikosen.pdf`（129 ページ）、`complex-vertical.pdf`（26 ページ）、`figures.pdf`（9 ページ）の 144 dpi 処理を測定した。

```mermaid
flowchart LR
  Main["shem render (144dpi PNG, 129p, 1.81s)"] --> Check["check_pages: 12.3% CPU / 66,234 allocs"]
  Main --> Render["render_to_workspace: 43.5% CPU / 2,716 allocs"]
  Main --> PNG["encode_png: 41.5% CPU / 430.13 MiB, 903 reallocs"]
  Render --> Glyph["draw_glyph_outline: 38.2% CPU"]
  Glyph --> Fill["Canvas::fill: 25.2% CPU"]
  Fill --> RowPiece["render_row_piece: 11.8% CPU"]
  Fill --> Flatten["try_flatten_curve_into: 8.0% CPU"]
  PNG --> Zlib["png::zlib: 25.2% CPU"]
  PNG --> Choose["choose_kind: 8.2% CPU"]
  PNG --> Adler["adler32: 3.1% CPU (300dpi で 8.4%)"]
```

## 詳細

### 1. CPU ホットスポット（`xctrace` Time Profiler、`kanikosen.pdf` 129 ページ）

| 処理と関数 | 144 dpi PNG (`n=552`) | 300 dpi PNG (`n=735`) | 主な内容とソース箇所 |
| --- | ---: | ---: | --- |
| `Session::render_pages` 全体 | 86.1% (475) | 91.0% (669) | 描画と PNG エンコードの全体 |
| `png::encode_png` 全体 | **41.5% (229)** | **50.2% (369)** | [src/png.rs:796-822](../../src/png.rs#L796-L822) |
| `png::zlib`（内 `match_length` 含む） | 25.2% (139) | 24.6% (181) | [src/png.rs:647-652](../../src/png.rs#L647-L652) |
| `png::choose_kind` | 8.2% (45) | 11.3% (83) | [src/png.rs:765-777](../../src/png.rs#L765-L777) |
| `flate::adler32` | 3.1% (17) | 8.4% (62) | [src/flate.rs:12-65](../../src/flate.rs#L12-L65) |
| `png::filter_into` | 2.9% (16) | 3.0% (22) | [src/png.rs:754-760](../../src/png.rs#L754-L760) |
| `Session::render_to_workspace` | **43.5% (240)** | **40.0% (294)** | ページ描画本体 |
| `Renderer::draw_glyph_outline` | 38.2% (211) | 35.0% (257) | グリフ輪郭描画 |
| `Canvas::fill` | 25.2% (139) | 22.0% (162) | パスとグリフの塗りつぶし |
| `raster::render_row_piece` | 11.8% (65) | 11.3% (83) | ラスター行合成 |
| `raster::try_flatten_curve_into` | 8.0% (44) | 8.3% (61) | 曲線分割（`curve_to_flat_limited`） |
| `Session::check_pages` | 12.3% (68) | 7.6% (56) | 全ページ事前検査 |

### 2. アロケーション回数と確保バイト数（144 dpi、`--jobs 1`）

| 試料 | フェーズ | 時間 (秒) | `alloc` 回数 | `realloc` 回数 | 確保バイト数 |
| --- | --- | ---: | ---: | ---: | ---: |
| `kanikosen` (129p) | `Document::parse` | 0.001 | 61 | 2 | 1.20 MiB |
| `kanikosen` (129p) | `Document::pages` | 0.010 | 8,944 | 2,761 | 8.95 MiB |
| `kanikosen` (129p) | `Session::check_pages` | 0.899 | **66,234** | 833 | 18.64 MiB |
| `kanikosen` (129p) | `Session::render_pages` | 7.526 | **2,716** | 155 | **3.08 MiB** |
| `kanikosen` (129p) | `render_page_with` ループ | 6.741 | 67,136 | 4,321 | 333.93 MiB |
| `kanikosen` (129p) | `encode_png` 全ページ | 9.817 | 1,032 | **903** | **430.13 MiB**（出力 21.16 MiB） |
| `complex-vertical` (26p) | `Session::check_pages` | 0.010 | **52,234** | 691 | 9.28 MiB |
| `complex-vertical` (26p) | `Session::render_pages` | 0.313 | 2,715 | 192 | 16.37 MiB |
| `complex-vertical` (26p) | `encode_png` 全ページ | 0.743 | 208 | 182 | 77.63 MiB（出力 2.00 MiB） |
| `figures` (9p) | `Session::check_pages` | 0.003 | **24,523** | 547 | 3.44 MiB |
| `figures` (9p) | `Session::render_pages` | 1.353 | 703 | 174 | 17.41 MiB |
| `figures` (9p) | `encode_png` 全ページ | 0.959 | 72 | 63 | 33.46 MiB（出力 0.51 MiB） |

注記: 上表の時間は `Counting` アロケータによる原子加算（`fetch_add`）を含むため、実時間比較には [プロファイル無し計測値](#1-cpu-ホットスポットxctrace-time-profilerkanikosenpdf-129-ページ)（`kanikosen` 144 dpi PNG `--jobs 1` で 1.81 秒、PPM で 0.80 秒）を参照すること。

### 3. さらなる高速化とアロケーション削減の余地

実測から、以下の 4 点に明確な改善余地がある。

1. **`encode_png` と `zlib` の中間バッファ再利用および事前容量確保（最優先）**:
   [src/png.rs:796-822](../../src/png.rs#L796-L822) の `encode_png` は、ページごとに `raw` バッファ（`(stride + 1) * rows.len()`）を確保したうえで、`zlib`（[src/png.rs:647-652](../../src/png.rs#L647-L652)）で `vec![0x78, 0x01]` を `deflate` 戻り値で伸ばし、さらに `out`（初期容量 8）へ `IDAT` を書き込むため 1 ページあたり 7 回の `realloc` と最終出力の約 20 倍（430 MiB）の確保が起きている。
   `encode_png_into`（`Workspace` へのバッファ組み込み、または `raw` と `zlib` 出力バッファの事前容量確保と直接書き込み）に改めれば、`realloc` とページ単位の巨大確保をほぼゼロにできる。
2. **PNG フィルタ選択（`choose_kind` + `filter_into`）の 1 パス化または高速化**:
   `encode_png` は 144 dpi で 11.1%、300 dpi で 14.3% の CPU 時間を `choose_kind`（5 フィルタ分のコスト試算）と `filter_into`（再計算）に費やしている。
   候補フィルタのバッファ再利用や、直前行との比較と `filter_into` の統合により、高解像度 PNG 出力の CPU 負荷を下げられる。
3. **`Session::check_pages` の `content::parse` 等による 24,000〜66,000 回のアロケーション削減**:
   `Session::render_pages` はワークスペース再利用で 129 ページあたり 2,716 回（3.08 MiB）まで抑えている一方、`Session::check_pages` は全ページで `Op` ベクタ等を毎回新しく確保しており、66,234 回（`kanikosen`）、52,234 回（`complex-vertical`）のアロケーションが発生している。
   `check_pages` 側でも `Workspace` の `Op` バッファや一時ベクタを再利用すれば、チェック時のアロケーションを大幅に減らせる。
4. **`try_flatten_curve_into` と `adler32` の最適化（高 DPI 向け）**:
   300 dpi では `flate::adler32` が 8.4%、`raster::try_flatten_curve_into` が 8.3% を占める。`adler32` の SIMD 活用またはチャンク展開、および曲線平坦化の分割判定最適化が 300 dpi 以上のスループット向上に効く。

## 再現と検証結果

```sh
CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_DEBUG=1 cargo build --release --locked --offline
xcrun xctrace record --template 'Time Profiler' --output /tmp/trace.trace --launch -- \
  ./target/release/shem render --dpi 144 --format png --jobs 1 tests/fixtures/golem/kanikosen.pdf /tmp/out_png
```

### `encode_png` バッファ再利用の検証（残る問いの計測）

一時的な検証用 worktree 上で `PngWorkspace`（`raw`, `head`, `prev`, `deflate_out`, `png_out`）を再利用する `encode_png_with` を試作し、`main`（`1b60391`）と決定性（`diff -r` による全 129 ページ一致）、アロケーション、および CLI 実測時間を比較した。

1. **アロケーション削減（`kanikosen.pdf` 129 ページ、144 dpi）**:
   `encode_png` は `alloc` 1,032 回、`realloc` 903 回、合計 430.13 MiB だったのに対し、試作版 `encode_png_with` は **`alloc` 5 回、`realloc` 1 回、合計 2.95 MiB**（-99.3%）へ激減した（出力 PNG 合計は 22,186,123 バイトで完全一致）。
2. **CLI 実測時間（`kanikosen.pdf` 129 ページ PNG 書き出し、交互 3 回中央値）**:

| 条件 | `main` 中央値 (秒) | 試作版中央値 (秒) | 差 |
| --- | ---: | ---: | ---: |
| 144 dpi, `--jobs 1` | 8.917 | 9.105 | +0.188 (+2.1%) |
| 144 dpi, `--jobs 4` | 3.856 | 4.093 | +0.237 (+6.1%) |
| 300 dpi, `--jobs 1` | 38.745 | 38.914 | +0.169 (+0.4%) |
| 300 dpi, `--jobs 4` | 10.897 | 12.959 | +2.062 (+18.9%) |

macOS（Apple M1 Max、APFS 上への 129 ファイル書き出し）では、確保回数を 99% 以上減らしてもファイル I/O と試作版での毎ページ `resize(..., 0)` / `fill(NONE)` による初期化コストにより、実時間の短縮には結びつかなかった。
したがって、macOS 環境の速度改善には単なるバッファ再利用よりも、`choose_kind` + `filter_into` の 1 パス化や `deflate` / `adler32` の CPU 処理削減の方が優先度が高く、バッファ再利用は musl 環境（アロケータロック競合が起きる環境）やメモリ確保削減を目的とする場合に限定して検討すべきである。

## 参考文献

- [P1] 本調査の `xcrun xctrace` Time Profiler および `GlobalAlloc` 計測結果（2026-12-17 実施）。
- [P2] [src/png.rs](../../src/png.rs#L635-L830)、[src/flate.rs](../../src/flate.rs#L10-L45)。
- [P3] [shem のビルド、テスト、実行速度のボトルネック調査と高速化方針](2026-12-17-speedup-and-test-profiling.md)。
