# 最近実装した機能（[ADR 0124](../adr/0124-skip-deflate-match-hash-updates.md)〜0130）のボトルネック調査

## 概要

本調査では、直近で実装した `ADR 0124〜0128`（PNG Deflate・フィルタ最適化とラスタライズ高速化）、`ADR 0129`（階層 JPEG 残フレーム `SOF6`, `SOF7`, `SOF13〜15`）、および `ADR 0130`（3D 製本プレビューの回転拡張とローカルビューアー）について、プロファイラ（`xcrun xctrace` Time Profiler）とソースコード精査の両面から残余ボトルネックを調べた。

`ADR 0124〜0128` 反映後の `kanikosen.pdf`（129 ページ、`--jobs 1`）を計測した結果、総サンプル数は 144 dpi で 1,380 → **861（-37.6%）**、300 dpi で 3,604 → **1,920（-46.7%）** へ半減近くまで減少した。これにより 144 dpi では `render::interpret_ops`（**54.4%**）が `png::encode_png`（**35.8%**）を逆転して最大ボトルネックとなった。また、コード精査では階層 JPEG の多重バッファ確保・1 画素毎分岐と、3D プレビューの毎ページ RGBA コピーおよび WebGL2 コンテキスト生成・破棄が主要な改善対象として特定された。

一方、既存環境には CLI や Wasm 上でフェーズ別時間とアロケーション内訳を直接出力する内蔵プロファイラがなく、毎回 macOS 専用 `xctrace` と一時的なコード改変に頼らざるを得ないため、プロファイラ整備の ADR（`ADR 0131`）の起案が必要である。

## 範囲と方法

- **プロファイル対象**: `origin/impl/0124-0128`（コミット `7135231`）、Apple M1 Max、macOS arm64、`tests/fixtures/golem/kanikosen.pdf`（129 ページ、144 dpi / 300 dpi PNG、`--jobs 1`）。
- **コード調査対象**: `origin/impl/0124-0128`（`src/png.rs`, `src/raster.rs`, `src/render.rs`）、`origin/impl/0129-hierarchical-jpeg`（`713da2a`、`src/jpeg.rs`, `src/jpeg/hierarchy.rs`, `src/jpeg/arith.rs`, `src/jpeg/lossless.rs`）、`origin/impl/0130-book-preview-3d`（`wasm/book-pdf.ts`, `wasm/proof.ts`, `src/wasm.rs`）。

## プロファイル比較（[ADR 0123](../adr/0123-reduce-deflate-max-chain.md) → [ADR 0124](../adr/0124-skip-deflate-match-hash-updates.md)〜0128）

```mermaid
flowchart LR
  Main["shem::main (7135231)"] --> Render["interpret_ops: 144dpi 54.4% / 300dpi 41.8%"]
  Main --> PNG["png::encode_png: 144dpi 35.8% / 300dpi 51.7%"]
  Main --> Check["check_pages: 144dpi 7.2% / 300dpi 3.2%"]
  Render --> DrawGlyph["draw_glyph_outline: 144dpi 44.0% / 300dpi 37.0%"]
  DrawGlyph --> Fill["Canvas::fill: 144dpi 27.6% / 300dpi 28.8%"]
  DrawGlyph --> Flatten["curve_to_flat_limited: 144dpi 10.6% / 300dpi 6.0%"]
  Fill --> Dense["build_dense_grid / row_piece: 144dpi 17.3% / 12.0%"]
  PNG --> Zlib["png::zlib: 144dpi 28.6% / 300dpi 38.5%"]
  PNG --> Filter["choose_filter_into: 144dpi 2.3% / 300dpi 5.9%"]
```

| 関数・処理（デマングル後） | 144 dpi (`08060e6` → `7135231`) | 300 dpi (`08060e6` → `7135231`) | 変化の要点 |
| --- | ---: | ---: | --- |
| `shem::main` 総サンプル数 | 1,380 → **861** (-37.6%) | 3,604 → **1,920** (-46.7%) | 全体処理量が大幅に減少 |
| `png::encode_png` | 46.9% → **35.8%** | 62.2% → **51.7%** | 144 dpi で描画を下回る |
| `png::zlib` | 36.2% → **28.6%** | 43.7% → **38.5%** | ハッシュ更新省略（[ADR 0124](../adr/0124-skip-deflate-match-hash-updates.md)）が効いた |
| `png::choose_filter_into` | 7.3% → **2.3%** | 13.9% → **5.9%** | `Paeth` 除外と `Up` 即決で半減以下 |
| `render::interpret_ops` | 47.2% → **54.4%** | 33.1% → **41.8%** | **144 dpi の新最大ボトルネック** |
| `Canvas::fill` | 25.1% → **27.6%** | 20.8% → **28.8%** | 内 `build_dense_grid` 17.3% / 13.9% |
| `curve_to_flat_limited` | 7.1% → **10.6%** | 4.1% → **6.0%** | 比率が相対上昇（`split_plain` 8.2% / 5.3%） |

## 最近実装した機能別のコードボトルネック

| 領域 | 該当箇所・シンボル | ボトルネック要因 | 改善の方向性 |
| --- | --- | --- | --- |
| **PNG** (`ADR 0124〜0126`) | `src/png.rs:310-327` `deflate_with`、`79-97` `BitWriter::put` | 毎ページ `head` / `prev` 計 256 KiB をゼロ確保・使い捨て、`BitWriter` が 32 bit 毎に `extend_from_slice` | `PngScratch` のスレッド再利用、8 byte 一括書込や `choose_filter_into` での `row == prev` 判定前倒し |
| **Raster** (`ADR 0127〜0128`) | `src/raster.rs:2241-2310` `fill_dense_direct`、`446-477` `split_plain`、`1125` `visit_sparse_rows` | `fill_dense_direct` が 1 px 毎に `alpha()` と `/ 255` 除算を実行、`split_plain` が毎回スタック配列をゼロ初期化、`visit_sparse_rows` に 3 段コピーが残存 | 0/255 ラン一括処理と `/ 255` 乗算シフトの `fill_dense_direct` 統合、`MaybeUninit` 相当または小スタック化、疎経路行バケット化 |
| **階層 JPEG** (`ADR 0129`) | `src/jpeg.rs:595-620` `Frame::allocate`、`src/jpeg/hierarchy.rs:123-240`、`lossless.rs:55-117`、`arith.rs:243-289,661-717` | `EXP` と `complete`/`finish`/`assemble_image` で `Vec<u16>`・`Vec<Vec<u16>>` を多重確保コピー。1 画素毎に `Option` 解決・境界検査・剰余除算を実行 | 階層間バッファ再利用、in-place クランプ、`lossless`/`arith` のスキャン前テーブル解決と行特化ループ |
| **3D プレビュー Wasm** (`ADR 0130`) | `src/wasm.rs:189-217`、`wasm/book-pdf.ts:84-133`、`wasm/proof.ts:139-160,236-458` | `shem_render` 後に `Uint8ClampedArray.slice()` + `ImageData` + `putImageData` で多重コピー。ソフトプルーフ時は 1 ページ毎に WebGL2 生成・シェーダー再コンパイル・`loseContext()` を実行 | 共有オフスクリーン WebGL2 コンテキストとシェーダーキャッシュの再利用、Wasm メモリから直接 `ImageData` 構築（コピー削減） |

## 既存プロファイラの不足点

1. **フェーズ・スレッド内訳の直接取得手段がない**: `scripts/ci/benchmark.sh` は `wall` 時間のみ（macOS 非対応）で、PDF 解析・`check_pages`・`interpret_ops`・`Canvas::fill`・`encode_png`・階層 JPEG 復号のフェーズ別時間と `GlobalAlloc` 確保量を製品 CLI から計測できない。
2. **Wasm / ブラウザ側の定量計測がない**: `wasm/book-pdf.ts` と `wasm/book-view.ts` に `shem_render`、RGBA 転送、WebGL2 コンテキスト生成・描画の段階計測フックがない。

上記を解消するため、先に組み込みプロファイラ（`--profile [text|json]` および Wasm 段階計測フック）の ADR（`ADR 0131`）を起案した。

## 参考文献

- [P1] `origin/impl/0124-0128`（`7135231`）に対する `xcrun xctrace` Time Profiler 計測（2026-12-18 実施、Apple M1 Max、macOS arm64、`kanikosen.pdf` 129 ページ、144 dpi / 300 dpi PNG、`--jobs 1`）。
- [P2] 調査対象コード: `src/png.rs`、`src/raster.rs`、`src/render.rs`（`7135231`）、`src/jpeg.rs`、`src/jpeg/hierarchy.rs`、`src/jpeg/arith.rs`、`src/jpeg/lossless.rs`（`713da2a`）、`src/wasm.rs`、`wasm/book-pdf.ts`、`wasm/proof.ts`（`2a6b921`）。
- [P3] 関連 ADR: [ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)、[ADR 0121](../adr/0121-reduce-check-pages-allocations.md)、[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md)。
