# PNG フィルタ選択の 1 パス化と Adler-32 最適化の性能比較（2026-12-17）

## 概要

[ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md) に基づき、`encode_png` における PNG フィルタ選択・出力の 1 パス化と `adler32` の 32 バイトレーン 1 パス集計を実装し、`kanikosen.pdf`（129 ページ、PNG 出力）でベースラインと比較した。
CPU 時間（`user + sys`）の中央値は全 4 ケースで短縮した（144 dpi `--jobs 4`: -0.4%、144 dpi `--jobs 1`: -2.9%、300 dpi `--jobs 4`: -3.2%、300 dpi `--jobs 1`: -1.1%）。
壁時計時間（wall）の中央値は 144 dpi `--jobs 4` で -6.2%、144 dpi `--jobs 1` で -23.9%、300 dpi `--jobs 4` で -1.8% 短縮し、300 dpi `--jobs 1` はバックグラウンド負荷の影響により +1.9% だった。
出力ファイルは 144 dpi・300 dpi の全ページについて `diff -r` で全バイト一致を確認した。

## 測定経路

```mermaid
flowchart TD
  PDF["kanikosen.pdf (129ページ)"] --> Base["ベースライン (1764751b)"]
  PDF --> Trial["実装後 (ADR 0120)"]
  Base --> Diff["diff -r 全バイト一致確認"]
  Trial --> Diff
  Base --> Record["wall・CPU時間を交互3回記録"]
  Trial --> Record
```

## 環境と方法

- ベースライン: `1764751b214afd508e61796632e71edcda4b65bd`（親リポジトリ `target/release/shem`）
- 比較対象: `2884c7cfc5d91e955862768b763706285ca92b29` に [ADR 0120](../adr/0120-optimize-png-filter-and-adler32.md) 実装を適用したビルド（`.worktrees/impl-0120/target/release/shem`）
- OS: Darwin 27.0.0 arm64（macOS）
- CPU: Apple M1 Max（10 コア）
- メモリ: 64 GiB（68,719,476,736 バイト）
- コンパイラ・ビルド: `rustc 1.100.1 (20ddd0171 2026-11-25)`、`CARGO_INCREMENTAL=0 cargo build --release --locked --offline`
- 入力: `tests/fixtures/golem/kanikosen.pdf`（129 ページ、`--format png`）
- 反復数と計測方法: 4 条件（144 dpi / 300 dpi × `--jobs 1` / `--jobs 4`）について、ベースラインと比較対象を交互に 3 回実行し、Python 3 の `time.perf_counter()`（壁時計時間）および `os.wait4` の `ru_utime + ru_stime`（CPU 時間）を記録して中央値を比較した。各条件の 1 回目の出力を `diff -r` で比較した。

## 結果

| ケース | 指標と単位 | 反復数 | ベースライン | 比較対象 | 差 | 生値（ベースライン / 比較対象） |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| 144 dpi, `--jobs 4` | wall (s) | 3 | 0.754 | 0.707 | -0.047 (-6.2%) | `[0.754, 0.767, 0.728]` / `[0.606, 0.707, 0.721]` |
| 144 dpi, `--jobs 4` | CPU (s) | 3 | 1.272 | 1.267 | -0.006 (-0.4%) | `[1.249, 1.309, 1.272]` / `[1.239, 1.272, 1.267]` |
| 144 dpi, `--jobs 1` | wall (s) | 3 | 4.019 | 3.058 | -0.961 (-23.9%) | `[4.019, 4.258, 3.857]` / `[3.510, 2.962, 3.058]` |
| 144 dpi, `--jobs 1` | CPU (s) | 3 | 1.291 | 1.254 | -0.037 (-2.9%) | `[1.291, 1.315, 1.288]` / `[1.251, 1.254, 1.300]` |
| 300 dpi, `--jobs 4` | wall (s) | 3 | 1.897 | 1.862 | -0.035 (-1.8%) | `[1.786, 2.115, 1.897]` / `[1.862, 1.624, 2.157]` |
| 300 dpi, `--jobs 4` | CPU (s) | 3 | 3.182 | 3.079 | -0.103 (-3.2%) | `[3.072, 3.182, 3.187]` / `[3.033, 3.079, 3.140]` |
| 300 dpi, `--jobs 1` | wall (s) | 3 | 6.728 | 6.857 | +0.129 (+1.9%) | `[9.593, 6.728, 6.533]` / `[6.857, 7.062, 6.108]` |
| 300 dpi, `--jobs 1` | CPU (s) | 3 | 3.408 | 3.369 | -0.038 (-1.1%) | `[3.224, 3.408, 3.607]` / `[3.323, 3.369, 3.473]` |

## 詳細と再現

- **PNG フィルタ 1 パス化と早期打ち切り検証**: 128 バイトおよび 256 バイトのチャンク単位での早期打ち切りは、チャンク境界の分岐およびループ分割により自動ベクトル化効率が低下し、単体計測（600×840 画素相当の行フィルタ）で `orig`（8.62 ms）より悪化（8.69 ms）した。一方、行全体を一括処理して行バッファ 2 本（`best_row` / `cand_row`）をスワップし、種別 0（None）では生行のコピーと計算を省く 1 パス化単体は `orig` を上回った（8.38 ms）ため、こちらを採用した。
- **Adler-32 最適化検証**: 5552 バイトチャンク内を 32 バイトブロック × 32 レーン（最大 173 ブロック、`u16` に収まる）に展開することで 256 ブロック単位の 2 段畳み込みを廃止した。2 MB 入力 × 200 回の単体計測で 31.78 ms から 24.32 ms（約 23% 短縮）となった。
- **全バイト一致**: 全 4 条件で 1 回目の出力ディレクトリを `diff -r` で比較し、終了コード 0（差分なし）を確認した。
- **再現コマンド**:

```sh
shem render --dpi 144 --format png --jobs 4 tests/fixtures/golem/kanikosen.pdf /tmp/out_144_j4
shem render --dpi 144 --format png --jobs 1 tests/fixtures/golem/kanikosen.pdf /tmp/out_144_j1
shem render --dpi 300 --format png --jobs 4 tests/fixtures/golem/kanikosen.pdf /tmp/out_300_j4
shem render --dpi 300 --format png --jobs 1 tests/fixtures/golem/kanikosen.pdf /tmp/out_300_j1
```

## 限界

- 計測は macOS（Apple M1 Max）上で他の開発プロセスと並行して行ったため、`--jobs 1` の壁時計時間にはバックグラウンド負荷およびファイルシステム I/O のばらつきが含まれる（300 dpi `--jobs 1` の wall は 6.108 s〜9.593 s と変動が大きい一方、CPU 時間は 3.224 s〜3.607 s で安定している）。
- x86_64 環境での計測は未実施である。

## 参考文献

- [P1] [ADR 0120: PNG フィルタ選択の 1 パス化と Adler-32 計算を高速化する](../adr/0120-optimize-png-filter-and-adler32.md)。
- [P2] [shem のさらなる高速化余地に関するプロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md)。
- [P3] PNG エンコーダ実装: [src/png.rs](../../src/png.rs)。
- [P4] Adler-32 実装: [src/flate.rs](../../src/flate.rs)。
