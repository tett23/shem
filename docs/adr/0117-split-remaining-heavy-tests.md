# ADR 0117: 残る重量 Rust 単体テストを分割して並列化する

Status: accepted-pending

## 文脈

[ボトルネック調査](../research/2026-12-17-speedup-and-test-profiling.md) により、[ADR 0109](0109-parallelize-expensive-rust-tests.md) で分割した後の `lib` 単体テストでも、一部の重量テストがクリティカルパスを支配していることが分かった。
具体的には、`strokes_of_paths_off_the_canvas_equal_the_reference_40x30` が 165.50 秒、`broken_pdfs_fail_without_a_panic_kanikosen` が 88.90 秒、`strokes_of_paths_off_the_canvas_equal_the_reference_300x300` が 73.26 秒、`coverages_of_paths_off_the_canvas_equal_the_reference` が 35.33 秒、`zlib_streams_are_as_before` が 33.75 秒を要し、10 論理 CPU のローカル環境でも `lib` 全体が 101.98 秒かかっている。
これらのテストを [ADR 0109](0109-parallelize-expensive-rust-tests.md) と同じ決定論的な分割方針で細分化し、テストの網羅性と入力の同一性を保ったまま実行時間を短縮する。

## 調査した事項

対象の 4 群の構造をコードで確認した結果、いずれも既存の試験ケース列を維持したまま独立したテスト関数へ分割できる。

1. [ストローク参照試験](../../src/raster/outside_tests.rs#L279-L286) の `40x30`（60 ケース）と `300x300`（20 ケース）は、それぞれ 1 本のテスト内で `Rng` 状態を引き継いで直列ループを実行している。
2. [カバレッジ参照試験](../../src/raster/outside_tests.rs#L116-L136) は 5 種類のキャンバス寸法（計 180 ケース）を 1 本のテスト内で `Rng` 状態を引き継いで直列実行している。
3. [Wasm 破損 PDF 試験の kanikosen 群](../../src/wasm/tests.rs#L351-L353) は `BROKEN_PDF_GROUPS[4]`（1,000 ケース）を 1 本のテスト内で直列実行している。
4. [PNG zlib 試験](../../src/png/tests.rs#L355-L394) は固定入力 5 件と `tests/golden/*.png` の各ファイルを 1 本のループで直列比較している。各ファイルの検査は互いに独立であり、乱数状態の引き継ぎを持たない。

## 実装すること

テスト対象、ケース数、乱数列、および診断検査を一切変えずに、以下の 4 群を複数の独立したテスト関数へ分割する。

1. **ストローク参照試験の細分化**:
   `40x30`（60 ケース）を 20 ケースずつの 3 群、`300x300`（20 ケース）を 10 ケースずつの 2 群へ分割する。
   各部分群の開始 `Rng` 状態は元の直列ループから事前に計算した定数で与え、境界の `Rng` 状態とケース列が元のループと一致することを専用の照合テストで確認する。
2. **カバレッジ参照試験の分割**:
   5 つの寸法条件（`40x30`, `300x300`, `1x1`, `1x40`, `40x1`）を寸法別の 5 テストへ分割し、開始 `Rng` 状態の境界一致を照合テストで確認する。
3. **Wasm 破損 PDF `kanikosen` 群の細分化**:
   `kanikosen`（1,000 ケース）を 250 ケースずつの 4 群へ分割し、各群の開始 `Rng` 状態と全 1,000 ケースの入力バイト列が元のループと一致することを照合テストで確認する。
4. **PNG zlib 試験の分割**:
   固定入力 5 件と `tests/golden/*.png` のソート済み一覧をファイル名の順で複数群（たとえば 4 群）に割り当てて独立したテスト関数へ分割する。

## 実装しないこと

- テストケース数の削減、サンプリング、または境界条件の緩和。
- 製品コード（ラスタライザ、Wasm、PNG エンコーダ本体）のアルゴリズム変更。

## 不変条件

- I1: 分割後の全テストが生成する入力列（コマンド列、破損 PDF バイト列、PNG フィルタ済みデータ）の和集合は、分割前の単一ループと完全に一致する。
- I2: `Rng` 状態を引き継ぐ 3 群（ストローク、カバレッジ、Wasm `kanikosen`）は、各境界の `Rng` 状態が元の直列実行で到達する状態と一致する。
- I3: 分割前後でテストの合否結果および `tests/golden/*.png` の網羅件数が変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 分割された部分群の各境界 `Rng` 状態 | 元の直列ループから求めた境界値と一致する | I1, I2 |
| `tests/golden/*.png` の全ファイル | いずれか一つの分割テストで重複なく検査される | I1, I3 |
| 既存の全単体テスト | 合計合格件数と合否が維持される（分割による新規テスト増加分を除く） | I3 |

## 受けいれ条件

- A1: `cargo test --locked --offline --lib` が全件合格し、I1 から I3 の照合テストが通る。
- A2: 分割前後の同条件比較（`CARGO_PROFILE_TEST_DEBUG=0`、既定スレッド数）で `lib` 単体テストの実行時間が短縮されることを計測して記録する。

## テスト設計

- `adr0117_i1_i2_split_boundaries_match`: ストローク `40x30` と `300x300`、カバレッジ 5 群、Wasm `kanikosen` 4 群の開始 `Rng` 状態が、元の直列ループを軽量に回した境界状態と一致することを確認する。
- `adr0117_i1_i3_png_zlib_covers_all_goldens`: `tests/golden/*.png` の全ファイルが分割後の各群に漏れなく重複なく割り当てられることを確認する。
- A2 は実装後に `RUSTC_BOOTSTRAP=1` の JSON 計測または `/usr/bin/time -p` で分割前後を 3 回以上交互計測して記録する。

## トレードオフ

テスト関数が増えるため個々のテスト管理行数はわずかに増えるが、[ADR 0109](0109-parallelize-expensive-rust-tests.md) と同じく既存の並列テストランナー（`cargo test`）のワーカー数を有効活用でき、CI 専用のテスト分割基盤や外部ツールを導入せずにクリティカルパスを短縮できる。

## 参考文献

- [shem のビルド、テスト、実行速度のボトルネック調査と高速化方針](../research/2026-12-17-speedup-and-test-profiling.md)。
- [ADR 0109](0109-parallelize-expensive-rust-tests.md) と [ラスタ参照試験と Wasm 破損 PDF 試験の分割計測](../research/2026-12-13-parallel-rust-test-comparison.md)。
