# [ADR 0123](../adr/0123-reduce-deflate-max-chain.md) 反映後のさらなる高速化余地に関するプロファイル調査

## 概要

本調査では、`MAX_CHAIN` を `128` から `4` へ引き下げた `ADR 0123`（コミット `08060e6`、PR #174）反映後の実行バイナリに対し、`xctrace` Time Profiler で 144 dpi および 300 dpi のプロファイルを再計測し、次に狙うべき高速化余地を整理した。

計測の結果、144 dpi では `png::encode_png` が 51.9% から **46.9%**（内 `png::zlib` が 42.7% → **36.2%**）へ下がり、描画側の `render::interpret_ops`（**47.2%**）とほぼ並んだ。一方、300 dpi では依然として `png::encode_png` が **62.2%**（内 `png::zlib` **43.7%**、`choose_filter_into` **13.9%**）を占めており、`MAX_CHAIN = 4` によって `choose_filter_into` の相対比重が 11.3% から **13.9%** へ上昇した。

したがって、さらなる高速化の有力候補は、(1) **一致区間内のハッシュ更新省略など `png::zlib` の追加簡略化**（要新 ADR）、(2) **`choose_filter_into` からの `Paeth` 除外や候補限定**（要新 ADR）、(3) **`Canvas::fill` の密グリッド直合成および `i32` 狭幅化** である。各候補の試作ベンチマークと PNG サイズ増加幅の計測は本調査では未実施である。

## 範囲と方法

基準コミットは `ADR 0123` 実装コミット `08060e6`（`impl/0123-deflate-max-chain`、PR #174）である。実行環境は macOS arm64（Apple M1 Max、メモリ 64 GiB、`rustc 1.100.1 (20ddd0171 2026-11-25)`）である。

計測では `CARGO_PROFILE_RELEASE_DEBUG=1` 付きでビルドした release バイナリを用い、`tests/fixtures/golem/kanikosen.pdf`（129 ページ、`--format png --jobs 1`）を 144 dpi と 300 dpi の両条件で `xcrun xctrace record --template 'Time Profiler'` により記録し、`shem::main` を含むサンプル（144 dpi: 1,380 サンプル、300 dpi: 3,604 サンプル）を集計した。

## [ADR 0123](../adr/0123-reduce-deflate-max-chain.md) 前後のプロファイル比較

```mermaid
flowchart LR
  Main["shem::main (08060e6)"] --> Render["interpret_ops: 144dpi 47.2% / 300dpi 33.1%"]
  Main --> PNG["png::encode_png: 144dpi 46.9% / 300dpi 62.2%"]
  Main --> Check["check_pages: 144dpi 6.6% / 300dpi 2.9%"]
  PNG --> Zlib["png::zlib: 144dpi 36.2% / 300dpi 43.7%"]
  PNG --> Filter["choose_filter_into: 144dpi 7.3% / 300dpi 13.9%"]
  PNG --> Adler["flate::adler32: 144dpi 1.2% / 300dpi 2.2%"]
  Render --> DrawGlyph["draw_glyph_outline: 144dpi 36.9% / 300dpi 28.8%"]
  DrawGlyph --> Fill["Canvas::fill: 144dpi 25.1% / 300dpi 20.8%"]
  DrawGlyph --> Flatten["curve_to_flat_limited: 144dpi 7.1% / 300dpi 4.1%"]
```

| 関数・処理（デマングル後） | 144 dpi: 前 (`9cd6f7e`) | 144 dpi: 後 (`08060e6`) | 300 dpi: 前 (`9cd6f7e`) | 300 dpi: 後 (`08060e6`) |
| --- | ---: | ---: | ---: | ---: |
| `Session::render_pages` | 94.0% | 92.3% | 96.8% | 96.7% |
| `png::encode_png` | 51.9% | **46.9%** | 66.2% | **62.2%** |
| `png::zlib`（内 `match_length`） | 42.7% | **36.2%** (3.4%) | 49.9% | **43.7%** (3.3%) |
| `png::choose_filter_into` | 6.1% | **7.3%** | 11.3% | **13.9%** |
| `flate::adler32` | 1.2% | 1.2% | 1.8% | 2.2% |
| `png::chunk` | 1.2% | 1.5% | 1.5% | 1.6% |
| `render::interpret_ops` | 41.0% | **47.2%** | 30.9% | **33.1%** |
| `Renderer::draw_glyph_outline` | 33.3% | 36.9% | 25.8% | 28.8% |
| `Canvas::fill` | 21.4% | **25.1%** | 19.2% | **20.8%** |
| `raster::render_row_piece` | 9.7% | 11.4% | 7.6% | 8.7% |
| `Canvas::fill::{closure#0}` (`paint_run`) | 3.3% | 3.4% | 4.3% | 5.2% |
| `curve_to_flat_limited` / `split` | 6.5% | 7.1% | 3.4% | 4.1% |
| `Session::check_pages` | 5.0% | 6.6% | 2.7% | 2.9% |
| `cli::write_file` | 3.5% | 4.5% | 2.2% | 2.2% |

## 詳細: さらなる高速化の余地

| 優先候補 | 対象比率（144 / 300 dpi） | 具体的な最適化案 | 制約とトレードオフ |
| --- | --- | --- | --- |
| 1. `png::zlib` のハッシュ更新省略・探索簡略化 | 36.2% / 43.7% | [src/png.rs:576-620](../../src/png.rs#L576-L620) で一致区間 `i..i+best_len` 内の全 3 バイトウィンドウに対して行っている `hash3` と `head`/`prev` 更新を省略（先頭のみ登録または閾値以上でスキップ）する。あるいは `MAX_CHAIN = 1` 相当へ落とす | 圧縮後の PNG バイト列が変化するため新 ADR とサイズ増の許容が必要 |
| 2. `choose_filter_into` のフィルタ候補限定 | 7.3% / 13.9% | [src/png.rs:820-835](../../src/png.rs#L820-L835) の候補 `[1, 2, 3, 4]` から最重量の `paeth`（種別 4）を外す、または白紙行（cost=0）以外を `Up`（種別 2）あるいは `Sub`/`Up` 2 択に限定する | PNG ファイルサイズが増える可能性があるため新 ADR とサイズ計測が必要 |
| 3. `row == prev` 時の種別 2 即決の単独検証 | 7.3% / 13.9% | `choose_filter_into` 内で `prev == Some(row)` なら種別 1・3・4 を省いて種別 2 を即選択する | 出力バイト完全一致を維持。`exp/png-cpu` の複合版では他要素と混在したため単独での効果検証が必要 |
| 4. `Canvas::fill` 密グリッドの直合成と `i32` 狭幅化 | 25.1% / 20.8% | [src/raster.rs:1018-1078](../../src/raster.rs#L1018-L1078) の密グリッド経路で `alphas` 配列書き出しを省き、`Scratch::grid` を `(i32, i32)` へ狭幅化した上でスパン走査とピクセル合成を 1 パス化する | 出力バイト完全一致を維持。`i32` オーバーフロー防止の事前ガードが必須 |
| 5. `try_flatten_curve_into` と変換・解釈分散部 | 7.1% / 4.1%（他 10% 前後） | 曲線平坦化の誤差許容見直し（非バイト一致）、または `interpret_ops` 内のホットパス（`to_device_fitting` や `cff::gid` 等）の局所改善 | 比率が数%単位に分散しているため、1〜4 の後に検討するのが妥当 |

## 再現と残る問い

```sh
xcrun xctrace record --template 'Time Profiler' --output /tmp/trace.trace --launch -- \
  ./target/release/shem render --dpi 300 --format png --jobs 1 tests/fixtures/golem/kanikosen.pdf /tmp/out_300
```

- 候補 1（一致区間内のハッシュ更新省略）および候補 2（`Paeth` 除外や `Sub`/`Up` 限定）について、300 dpi を含む実測での速度向上幅と PNG サイズ増加率（許容閾値内か）。
- 候補 3（`row == prev` 種別 2 即決の単独適用）および候補 4（密グリッド直合成＋`i32` 狭幅化）の単独ベンチマーク結果。

## 参考文献

- [P1] shem コミット `08060e6`（`impl/0123-deflate-max-chain`）に対する `xcrun xctrace` Time Profiler 計測結果（2026-12-18 実施、Apple M1 Max、macOS arm64、`tests/fixtures/golem/kanikosen.pdf` 129 ページ、144 dpi / 300 dpi PNG、`--jobs 1`）。
- [P2] shem ソースコード: [src/png.rs:576-620](../../src/png.rs#L576-L620)、[src/png.rs:820-835](../../src/png.rs#L820-L835)、[src/raster.rs:1018-1078](../../src/raster.rs#L1018-L1078)。
- [P3] 関連調査: [グリフ共有、ラスタライズ、PNG エンコードの CPU 最適化調査](2026-12-17-glyph-raster-png-cpu-deep-dive.md)、[グリフキャッシュ、PNG エンコード、ラスタライズの試作検証と 300 dpi プロファイル調査](2026-12-17-glyph-raster-png-experiments.md)。
- [P4] 関連 ADR: [ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)、[ADR 0121](../adr/0121-reduce-check-pages-allocations.md)、[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md)。
