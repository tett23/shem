# ラスタライズ単一列高速パスの性能比較（2026-12-17）

## 概要

[ADR 0122](../adr/0122-optimize-raster-row-piece-and-flatten.md) に基づき、`render_row_piece` の単一列高速パス（`(ax >> 8) == (bx >> 8)` のときに `crossings` と `interpolations` イテレータを省略して `col = ax >> 8` を直接計算する）を実装したリリースビルドと、変更前ベースラインのリリースビルドを比較した。
`tests/fixtures/golem/kanikosen.pdf`（129 ページ、144 dpi）を交互に 3 回計測した結果、中央値で `--format ppm --jobs 1` が -5.48%（0.7422s → 0.7016s）、`--format ppm --jobs 4` が -10.65%（0.2949s → 0.2635s）、`--format png --jobs 4` が -7.98%（0.6009s → 0.5530s）短縮し、`diff -rq` で PPM・PNG とも出力バイト列が完全に一致した。
一方、`try_flatten_curve_into` の固定長スタック配列による反復化は、予備計測で `--jobs 4` の短縮が確認できなかった（`ppm`: +0.73%、`png`: +0.18%）ため不採用とし、効果が実測された `render_row_piece` の単一列高速パスのみを残した。

## 測定経路

```mermaid
flowchart TD
  PDF["kanikosen.pdf (129 ページ, 144 dpi)"] --> Base["ベースライン (523be3b)"]
  PDF --> Trial["比較対象 (render_row_piece 単一列高速パス)"]
  Base --> Diff["diff -rq でバイト一致確認"]
  Trial --> Diff
  Base --> Record["3 回交互計測の中央値を記録"]
  Trial --> Record
```

## 環境と方法

- ベースライン: コミット `523be3b53759dd8b79ca0b471ef7b62d42844c74` の `target/release/shem`
- 比較対象: 同コミットに [src/raster.rs](../../src/raster.rs#L821-L832) の単一列高速パスを加えた `.worktrees/impl-0122/target/release/shem`
- OS / CPU / メモリ: macOS 27.0 (Build 26A428)、Apple M1 Max（10 コア）、64 GiB（68719476736 バイト）
- ツールチェイン / ビルド: `rustc 1.100.1 (20ddd0171 2026-11-25)`、`CARGO_INCREMENTAL=0 cargo build --release --locked --offline`
- 入力と条件: `tests/fixtures/golem/kanikosen.pdf`（129 ページ）、`--dpi 144`
- 計測方法: 本計測前に `--dpi 144 --jobs 4` で PPM・PNG 各 1 回ウォームアップ兼 `diff -rq` による全バイト一致確認を実施したうえで、各ケースでベースラインと比較対象を交互に 3 回実行し、Python `time.perf_counter()` でプロセス全体の経過時間を計測した。各ケース終了後に出力ディレクトリを削除し、0.5 秒待機してから次のケースへ進んだ。

## 結果

| ケース | 指標と単位 | 反復数 | ベースライン | 比較対象 | 差 | 生ログ |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| `--format ppm --jobs 1` | 中央値 (s) | 3 | 0.7422 | 0.7016 | -0.0406 (-5.48%) | [詳細](#各回の計測値) |
| `--format ppm --jobs 4` | 中央値 (s) | 3 | 0.2949 | 0.2635 | -0.0314 (-10.65%) | [詳細](#各回の計測値) |
| `--format png --jobs 4` | 中央値 (s) | 3 | 0.6009 | 0.5530 | -0.0480 (-7.98%) | [詳細](#各回の計測値) |

## 詳細と再現

### 各回の計測値

- `--format ppm --jobs 1`:
  - ベースライン: 0.9699s、0.7422s、0.7184s（中央値 0.7422s）
  - 比較対象: 0.7016s、0.6709s、0.7336s（中央値 0.7016s）
- `--format ppm --jobs 4`:
  - ベースライン: 0.2949s、0.2949s、0.2435s（中央値 0.2949s）
  - 比較対象: 0.2635s、0.2458s、0.2809s（中央値 0.2635s）
- `--format png --jobs 4`:
  - ベースライン: 0.7402s、0.6009s、0.5588s（中央値 0.6009s）
  - 比較対象: 0.5065s、0.5850s、0.5530s（中央値 0.5530s）

### 再現コマンド

```sh
shem render --dpi 144 --format ppm --jobs 1 tests/fixtures/golem/kanikosen.pdf <out_dir>
shem render --dpi 144 --format ppm --jobs 4 tests/fixtures/golem/kanikosen.pdf <out_dir>
shem render --dpi 144 --format png --jobs 4 tests/fixtures/golem/kanikosen.pdf <out_dir>
diff -rq <base_out_dir> <trial_out_dir>
```

## 限界

- 計測時間はファイル書き出し（PPM / PNG）および PDF パースを含むプロセス全体の壁時計時間であり、ラスタライズ関数単体の CPU 時間ではない。
- 300 dpi や他の PDF ファイルでの計測は本記録には含めていない。

## 参考文献

- [P1] [ADR 0122: ラスタライズの微小線分処理と曲線平坦化を高速化する](../adr/0122-optimize-raster-row-piece-and-flatten.md)。
- [P2] [src/raster.rs](../../src/raster.rs#L805-L858)（`render_row_piece` の実装）。
- [P3] [プロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md)。
