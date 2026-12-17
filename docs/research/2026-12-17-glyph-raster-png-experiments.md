# グリフキャッシュ、PNG エンコード、ラスタライズの試作検証と 300 dpi プロファイル調査

## 概要

本調査では、[前回の深掘り調査](2026-12-17-glyph-raster-png-cpu-deep-dive.md) の「残る問い」として挙げた次の 3 点を検証し、出力バイト完全一致（[ADR 0001](../adr/0001-scope-golem-contract-and-determinism.md) および [ADR 0011](../adr/0011-speed-up-without-changing-bytes.md)）を保ったまま新 ADR を立てて採用すべき施策があるかを判定した。

1. **300 dpi における `9cd6f7e` 時点の `xctrace` ホットスポット比率**
2. **厳密サブピクセル位相でのグリフキャッシュ実効ヒット率**
3. **`png::encode_png` と `Canvas::fill` のバイト一致維持最適化の試作実測**

結論として、300 dpi では **`png::encode_png` が 66.2%（内 `png::zlib` が 49.9%）** まで拡大し、`flate::adler32` は [ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md) により 1.8% まで低下していた。一方、隔離 worktree 上で試作した 3 施策はいずれも明確な高速化を示せず、**3 施策とも棄却（新 ADR なし）**と判断した。

## 測定経路

```mermaid
flowchart LR
  Base["基準版 (9cd6f7e)"] --> Profile300["300 dpi xctrace 計測"]
  Base --> ExpGlyph["exp-glyph-cache: 位相別ヒット率計測"]
  Base --> ExpPng["exp-png-cpu: Deflate/Adler32/Filter 試作"]
  Base --> ExpRaster["exp-raster-cpu: 垂直線分・0/255ラン・乗算シフト試作"]
  ExpPng --> Compare["diff -rq バイト一致確認と交互実測"]
  ExpRaster --> Compare
```

## 環境と方法

基準コミットは `9cd6f7e`（[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)、[ADR 0121](../adr/0121-reduce-check-pages-allocations.md)、[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md) 反映後）である。実行環境は macOS arm64（Apple M1 Max、メモリ 64 GiB、`rustc 1.100.1 (20ddd0171 2026-11-25)`）である。

300 dpi プロファイルは `tests/fixtures/golem/kanikosen.pdf`（129 ページ、`--dpi 300 --format png --jobs 1`）を `xcrun xctrace record --template 'Time Profiler'` で計測した。試作検証は 3 つの隔離 worktree 上でそれぞれビルドし、`diff -rq` による全ページ出力バイト完全一致、ユニットテスト、統合テスト（`fixtures`）、および 3 ラウンド交互中央値（wall 時間および user CPU 時間）を比較した。

## 結果

### 1. 300 dpi 最新プロファイル（`9cd6f7e`、`main_samples = 3,427`）

| 関数・処理（デマングル後） | 144 dpi (`n=1,440`) | 300 dpi (`n=3,427`) | 変化の要因 |
| --- | ---: | ---: | --- |
| `Session::render_pages` | 94.0% (1,354) | 96.8% (3,316) | dpi^2 増による描画・圧縮比率上昇 |
| `png::encode_png` | 51.9% (748) | **66.2% (2,268)** | 画素数 4.34 倍増で PNG 圧縮が支配的 |
| `png::zlib`（内 `match_length` 含む） | 42.7% (615) | **49.9% (1,709)** | Deflate 探索が全体の約半分 |
| `png::choose_filter_into` | 6.1% (88) | 11.3% (386) | 行数・バイト数増（[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md) 前 14.3% から低下） |
| `flate::adler32` | 1.2% (17) | **1.8% (62)** | [ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md) 前の 8.4% から大幅低下 |
| `Renderer::draw_glyph_outline` | 33.3% (480) | 25.8% (883) | 相対比率が低下 |
| `Canvas::fill` | 21.4% (308) | 19.2% (659) | 内 `render_row_piece` 7.6%、`paint_run` 4.3% |
| `curve_to_flat_limited` / `split` | 6.5% (93) | 3.4% (115) | 曲線分割コストは相対低下 |
| `Session::check_pages` | 5.0% (72) | 2.7% (94) | [ADR 0121](../adr/0121-reduce-check-pages-allocations.md) により固定費を圧縮済み |

### 2. 厳密サブピクセル位相グリフキャッシュのヒット率（144 dpi、`render_mode == 0` 非空グリフ）

| 試料 | 総非空グリフ数 | 厳密キー `--jobs 1` ヒット率 | 厳密キー `--jobs 4` ワーカー合算ヒット率 | `q256` 丸め時 | `frac(e), frac(f)` 両方無視 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `kanikosen.pdf`（129p） | 64,410 | **12.54%**（ユニーク 56,335） | **4.41%**（ユニーク合算 61,570） | 14.18% | 97.17%（ユニーク 1,825） |
| `complex-vertical.pdf`（26p） | 5,099 | **3.51%**（ユニーク 4,920） | **1.24%**（ユニーク合算 5,036） | 3.55% | 84.80%（ユニーク 775） |

縦組み本文（13Q = 3.25 mm）の 144 dpi での文字送り量は `18.4252 px`（例: `118.2614 -> 136.6866 -> 155.1118`）であり、1 文字ごとに Y 位相 `frac(f)` が `+0.4252 px` ずつ `[0, 1)` 上を周回する。さらに、行送り幅（例: `437.9528 -> 406.7718`、差 `31.1810 px`）も非整数であるため列ごとに X 位相 `frac(e)` がずれ、`Point` 実精度の `1/256 px`（`q256`）に丸めても 14.18% / 3.55% に留まる。87%〜99% がミスとなる状態ではハッシュ探索とカバレッジ確保が逆効果になるため、厳密位相キャッシュは棄却とした。

### 3. PNG CPU 最適化とラスタライズ最適化の試作結果

| 試作ブランチ（すべて `diff -rq` バイト一致・テスト全通過） | 主な試作内容 | 実測結果（ベースライン比） | 判定 |
| --- | --- | --- | --- |
| `exp/png-cpu` | `row == prev` 時の種別 2 即決、世代タグ付き `head`/`prev` 再利用＋2 バイト先行比較、`Adler32` 行ストリーミング＋`zlib` ゼロコピー化 | 144 dpi `--jobs 4`: user +0.3%〜+4.5%<br>300 dpi `--jobs 4`: user +1.0%〜+8.0%<br>（高負荷環境下、wall 時間は -7.0%〜+18.3%） | **棄却** |
| `exp/raster-cpu` | `render_line` の垂直線分専用化＋`row` 引継ぎ、`paint_run` の 0/255 ラン処理＋`/ 255` 厳密乗算シフト化（`((n + 128) + ((n + 128) >> 8)) >> 8`） | `kanikosen` 144 dpi PPM `--jobs 1`: user -5.10%（-33 ms）、wall +11.04%<br>同 `--jobs 4`: user -0.30%（-2 ms）、wall +20.33% | **棄却** |

## 詳細と再現

`exp/png-cpu` は出力バイト完全一致およびテスト（`png::` 34 件、`flate::` 18 件、`fixtures` 34 件）をすべて通過したが、`DeflateWorkspace` の `base` オフセット加減算、スレッドローカル参照、`scan_end` と重複する `u16` 比較、および行単位 `Adler32` による `% 65521` 回数増加が相殺し、`--jobs 4` の user CPU 時間が悪化した。

`exp/raster-cpu` も `diff -rq`（129 ページ PPM 完全一致）およびテスト（`raster::` 91 件、`fixtures` 34 件）をすべて通過したが、`Canvas::fill` 以外の描画・構文処理や APFS ファイル作成・リネームのジッタに対して user CPU 短縮幅（-2〜-33 ms）が小さすぎ、実 CLI 時間の改善につながらなかった。したがって、出力バイト完全一致の制約下で残る大口ターゲットは、新 ADR によって圧縮率とのトレードオフを許容する `MAX_CHAIN` 短縮等の Deflate 探索長削減（[ADR 0016](../adr/0016-options-past-byte-identical-speed.md) 参照）に絞られる。

## 限界

- `exp/png-cpu` のベンチマーク時は他ワークツリーの並列ビルド（load avg 90〜162）が重なっており、wall 時間に大きな環境ノイズが乗ったため、`user` CPU 時間を主指標として判定した。また、`exp/png-cpu` の各要素（例: `row == prev` 即決のみ）を個別に切り分けた単独測定は行っていない。
- 実験用 worktree（`.worktrees/exp-glyph-cache`、`.worktrees/exp-png-cpu`、`.worktrees/exp-raster-cpu`）と実験用ブランチは検証完了後にすべて削除済みである。

## 参考文献

- [P1] shem コミット `9cd6f7e` に対する `xcrun xctrace` Time Profiler 300 dpi 計測結果（2026-12-17 実施、Apple M1 Max、macOS arm64、`tests/fixtures/golem/kanikosen.pdf` 129 ページ、`--dpi 300 --format png --jobs 1`、`main_samples = 3,427`）。
- [P2] 前回調査: [グリフ共有、ラスタライズ、PNG エンコードの CPU 最適化調査](2026-12-17-glyph-raster-png-cpu-deep-dive.md)。
- [P3] 関連 ADR: [ADR 0001](../adr/0001-scope-golem-contract-and-determinism.md)、[ADR 0011](../adr/0011-speed-up-without-changing-bytes.md)、[ADR 0016](../adr/0016-options-past-byte-identical-speed.md)、[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md)、[ADR 0121](../adr/0121-reduce-check-pages-allocations.md)、[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md)。
