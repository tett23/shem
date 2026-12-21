# 組み込みプロファイラ（[ADR 0131](../adr/0131-builtin-phase-and-alloc-profiler.md)）による実測ボトルネック調査

## 概要

本調査では、`ADR 0131`（コミット `f7e4107`、PR #181）で実装した組み込みプロファイラ（`--profile json`）を用い、`kanikosen.pdf`、`complex-vertical.pdf`、および `figures.pdf` のフェーズ別時間、ワーカー負荷分散、`GlobalAlloc` 確保量を実測した。

計測の結果、PNG 出力（`kanikosen.pdf` 129 ページ、`--jobs 4`）では、PPM 出力（125.8 MiB）に比べて PNG エンコード処理だけで **144 dpi で +500.3 MiB（計 626.1 MiB）、300 dpi で +1.85 GiB（計 1,973.5 MiB）** の一時ヒープ確保が発生していることが分かった。一方で、`--jobs 4` 時のワーカー稼働時間は 4.40 秒から 4.59 秒（差約 4%）に均一化されており、動的ワークスティーリングによる負荷分散は十分に機能している。また、図版・画像が多い `figures.pdf`（9 ページ）では `renderToWorkspaceUs` が全体の **90.9%** を占め、`canvasFillUs`（1.2%）や `encodePngUs`（7.7%）ではなく画像復号と色変換が支配的であることが判明した。

## 範囲と方法

基準バイナリは `impl/0131-builtin-profiler`（`f7e4107`）のリリースビルドである。実行環境は macOS arm64（Apple M1 Max、メモリ 64 GiB）である。各試料に対し `shem render --profile json` を実行し、標準エラーへ出力された JSON レポートを集計した。なお、`--profile` 有効時は `GlobalAlloc` の原子加算および `canvasFillUs` 等の高頻度タイマー計測を伴うため、絶対壁時計時間は通常実行より大きくなる。そのため、絶対経過時間の比較には `--profile` 無効時のベンチマークを用い、本調査ではフェーズ比率、ワーカー間の均等性、およびアロケーション回数と確保バイト数の定量比較を主眼とした。

## 結果

### 1. 試料・解像度別のフェーズ時間とアロケーション比較

| 試料・条件 | `totalUs` | `checkPagesUs` | `renderToWorkspaceUs` (`canvasFillUs`) | `encodePngUs` | `writeFileUs` | `allocCount` (`reallocCount`) | `allocBytes` (`peakBytes`) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `kanikosen` 144 dpi PNG `--jobs 1` | 16.82 s | 0.81 s | 6.80 s (3.73 s) | 8.83 s | 0.34 s | 79,521 (5,022) | 619.1 MB (74.4 MB) |
| `kanikosen` 144 dpi PNG `--jobs 4` | 4.62 s | 0.34 s | 8.01 s (4.28 s) | 9.26 s | 0.35 s | 79,590 (5,088) | 626.1 MB (88.8 MB) |
| `kanikosen` 300 dpi PNG `--jobs 4` | 11.16 s | 0.50 s | 9.21 s (6.05 s) | 33.99 s | 0.30 s | 79,590 (5,089) | **1,973.5 MB** (152.7 MB) |
| `kanikosen` 144 dpi PPM `--jobs 4` | 1.24 s | 0.35 s | 3.33 s (1.94 s) | 0.00 s | 0.47 s | 78,429 (4,186) | 125.8 MB (78.5 MB) |
| `complex-vertical` 144 dpi PNG `--jobs 1` | 1.64 s | 0.03 s | 0.67 s (0.42 s) | 0.88 s | 0.06 s | 57,610 (1,694) | 133.2 MB (29.5 MB) |
| `figures` 144 dpi PNG `--jobs 1` | 1.99 s | 0.01 s | **1.81 s** (0.02 s) | 0.15 s | 0.02 s | 26,469 (925) | 74.1 MB (26.3 MB) |

注記: `--jobs 4` のフェーズ時間は 4 ワーカーの累積合計であり、`totalUs` は壁時計時間である。

### 2. `--jobs 4` 時のワーカー別稼働内訳（`kanikosen` 144 dpi PNG）

```mermaid
flowchart LR
  Total["totalUs: 4.62s (129p)"] --> W0["Worker 0: 30p / 4.59s (render 1.84s, png 2.59s)"]
  Total --> W1["Worker 1: 33p / 4.45s (render 2.01s, png 2.23s)"]
  Total --> W2["Worker 2: 40p / 4.40s (render 2.10s, png 2.14s)"]
  Total --> W3["Worker 3: 26p / 4.54s (render 2.06s, png 2.30s)"]
```

ページ数が 26 ページから 40 ページまで偏っても、全ワーカーの `elapsedUs` は 4.40 秒から 4.59 秒の範囲に収まっており、スレッド間の待ち偏りはほとんど発生していない。

## 詳細と考察

1. **PNG エンコードの巨大アロケーションと `realloc`**:
   144 dpi の `kanikosen.pdf` では PPM 出力時の確保量が 125.8 MB であるのに対し、PNG 出力時は 626.1 MB（+500.3 MB）、300 dpi では 1,973.5 MB（+1,847.7 MB）へ膨らむ。`allocCount` の増加は 1,161 回（129 ページあたり約 9 回）と少ないが、`raw`・`best_row`・`cand_row`・`head`・`prev`・`deflate` 出力の巨大バッファを毎ページ確保と破棄しているため、総確保バイト数と `reallocCount`（+902 回）を押し上げている。とくに musl 環境や並列度が高い環境ではアロケータ負荷となり得る。
2. **画像・図版主体 PDF（`figures.pdf`）の律速箇所**:
   `figures.pdf` では `renderToWorkspaceUs` が 1.81 秒（全体の 90.9%）を占める一方、`canvasFillUs` は 0.02 秒（1.2%）に過ぎない。これは文字主体 PDF と異なり、画像デコード（JPEG や Flate）および色空間変換が支配的であることを示している。
3. **プロファイラ自体の計測オーバーヘッドに関する知見**:
   `kanikosen` 144 dpi PNG（`--jobs 4`）において、`--profile` 有効時は `totalUs = 4.62 s`（無効時は約 1〜2 秒）となった。`GlobalAlloc` の原子加算（約 8 万回）に加え、描画ループ内の全グリフ（約 6.5 万回）で呼び出される `canvasFillUs` の時刻計測が積み重なっている。今後はプロファイル精度を保ちつつタイマー呼び出し頻度をページ単位や粗粒度へ調整する余地がある。

## 再現手順

```sh
./target/release/shem render --profile json --dpi 144 --format png --jobs 4 \
  tests/fixtures/golem/kanikosen.pdf /tmp/out_kanikosen
```

## 参考文献

- [P1] `impl/0131-builtin-profiler`（`f7e4107`）に対する `shem render --profile json` 計測結果（2026-12-18 実施、Apple M1 Max、macOS arm64）。
- [P2] 関連調査: [最近実装した機能（ADR 0124〜0130）のボトルネック調査](2026-12-18-recent-features-bottlenecks.md)。
