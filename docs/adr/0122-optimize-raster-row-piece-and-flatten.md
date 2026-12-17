# ADR 0122: ラスタライズの微小線分処理と曲線平坦化を高速化する

Status: accepted-pending

## 文脈

[プロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md) の `xctrace` Time Profiler によると、`kanikosen.pdf` 129 ページを描画する際の CPU サンプルのうち、`render_to_workspace` が 43.5%（144 dpi）および 40.0%（300 dpi）を占めている。
その内部では `Canvas::fill` が 25.2%（144 dpi）と 22.0%（300 dpi）、さらにその中の `raster::render_row_piece` が 11.8% / 11.3%、`raster::try_flatten_curve_into` が 8.0% / 8.3% を占めており、描画本体における最大のホットスポットとなっている。
出力画素の決定性を 1 バイトも変えずに、これら 2 関数のホットパスを最適化する。

## 調査した事項

1. [render_row_piece](../../src/raster.rs#L805-L853) は、行内の線分 `a..=b` に対して `ax != bx` のとき常に `interpolations(ax, bx, ay, by, crossings(ax, bx))` イテレータを生成している。
   曲線平坦化で生成される微小線分の多くは単一のピクセル列（`ax >> 8 == bx >> 8`、または `div_euclid` で同一列）内に収まるため、`crossings` の境界計算とイテレータ走査を省いて `cell` 1 回だけを実行できる余地がある。
2. [try_flatten_curve_into](../../src/raster.rs#L413-L446) は再帰呼び出し `split` を使って 3 次ベジェ曲線を平坦化しているが、再帰呼び出しのオーバーヘッドと領域外判定 `frame.holds` の重複チェックを減らせる余地がある。

## 実装すること

決定性（固定小数点の丸め、分割条件、カバレッジ計算、領域クリップ）を一切変えずに、以下の 2 点を実装する。

1. **`render_row_piece` の単一列高速パス**:
   `xlo >= 0 && xhi < wu` の通常経路において、始点と終点が同じピクセル列内にある場合（`(ax >> 8) == (bx >> 8)` のように同一 `ONE64` 列に収まり境界を跨がない場合、`ax` と `bx` が非負であるため算術シフトが列番号に一致する）は、`crossings` と `interpolations` イテレータを生成せず直接 `cell(add, row, (ax, ay), (bx, by))` を 1 回だけ呼ぶ高速パスを追加する。
2. **`try_flatten_curve_into` の反復化と判定整理**:
   再帰関数 `split` を固定長の明示スタック（`MAX_DEPTH` に応じた配列）による反復ループへ置き換えるか、`#[inline]` と分岐整理により関数呼び出しと引数受け渡しコストを削減する。

## 実装しないこと

- 平坦化の許容誤差（`limit`）、分割数上限（`MAX_DEPTH`）、固定小数点の演算順序や丸め規則の変更。
- 既存の `raster::outside_tests` や `golden` テストの画素比較結果を変える最適化。

## 不変条件

- I1: 任意のパスと曲線（キャンバス内、境界上、キャンバス外、退化曲線を含む）について、変更後の `Canvas::fill` および `stroke` のカバレッジ出力は変更前と全画素で完全に一致する。
- I2: `kanikosen.pdf` 129 ページを含む全 Golem fixture の PPM / PNG 出力バイト列が変更前と 1 バイトも違わない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 単一列内の水平、垂直、斜め微小線分と境界を跨ぐ線分 | 変更前の `render_row_piece` と全セルの加算値が一致する | I1 |
| `raster::outside_tests` および `golden` 全テスト | 全件合格し出力バイト列が変わらない | I1, I2 |

## 受けいれ条件

- A1: `cargo test --locked --offline`（`raster::` および `fixtures` を含む）が全件合格する。
- A2: 144 dpi の `kanikosen.pdf`（`--format ppm --jobs 1` および `--jobs 4`）でリリースビルドの交互 3 回計測を行い、短縮結果を `docs/benchmarks/` に記録する。

## テスト設計

- `adr0122_i1_row_piece_and_curve_exact`: 単一列内線分、列境界上の線分、およびランダム曲線群に対して変更前後のラスタカバレッジが完全に一致することを確認する。
- A2 は PNG 書き出し I/O を除く純粋な描画時間を測るため `--format ppm` を含めて比較計測し、`docs/benchmarks/` に記録する。

## トレードオフ

単一列高速パスは数行の分岐を増やすが、平坦化で大量に発生する微小線分で `crossings` の乗除算や境界判定を回避できる。
万一ベンチマークで短縮が確認できない場合は、効果が実測された施策のみを残す。

## 参考文献

- [shem のさらなる高速化余地に関するプロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md)。
- [src/raster.rs](../../src/raster.rs#L413-L446)、[src/raster.rs](../../src/raster.rs#L805-L853)。
