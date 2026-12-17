# ADR 0118: テストプロファイルの最適化レベルを計測して決定する

Status: accepted-pending

## 文脈

[ボトルネック調査](../research/2026-12-17-speedup-and-test-profiling.md) によると、ローカル環境（Apple M1 Max）で `cargo test --locked --offline` のビルドに 147.58 秒、全 21 バイナリの実行に 223.2 秒を要した。
[Cargo.toml](../../Cargo.toml#L14-L15) は現在 `[profile.test]` に `opt-level = 1` を設定しているが、リリースビルド（`opt-level = 3`）の `kanikosen.pdf` 描画は `--jobs 1` で 3.62 秒なのに対し、`opt-level = 1` のテストバイナリでは同じ描画やピクセル比較が大幅に遅い。
一方、最適化レベルを上げるとコンパイル時間が増えるため、ビルド時間とテスト実行時間の合計が純減する最適化レベルを実測に基づいて決定する。

## 調査した事項

1. [Cargo.toml](../../Cargo.toml#L12-L15) のコメントには「without optimization, they take ten times as long. Overflow checks and debug assertions stay on.」と記されており、`opt-level = 1` のみが使われている。
2. [bottles の計測記録](../benchmarks/2026-12-15-macos-ci-split-trials.md) では、`macos-15`（`CARGO_PROFILE_TEST_DEBUG=0`、`opt-level = 1`）の冷キャッシュ時コンパイルが 101〜116 秒、テスト実行が 68〜83 秒、温キャッシュ時コンパイルが 12〜20 秒、テスト実行が 96〜105 秒だった。
3. 温キャッシュではコンパイルが 20 秒未満であるのに対しテスト実行が約 100 秒を占めるため、最適化レベルを上げることで合計時間を短縮できる余地がある。

## 実装すること

`[profile.test]` の `opt-level = 1`（基準）と `opt-level = 2`（候補）を、冷キャッシュ（ビルド + テスト）と温キャッシュ（テスト本体または差分ビルド + テスト）の両条件で `ubuntu-24.04` および `macos-15` で比較計測する。
`debug-assertions = true` と `overflow-checks = true` は引き続き維持する。
比較の結果、温キャッシュ時の合計時間（および冷キャッシュ時を含めた p95 への影響）で `opt-level = 2` が基準より短いことを確認した場合に、[Cargo.toml](../../Cargo.toml) の `[profile.test]` を `opt-level = 2` へ更新する。

## 実装しないこと

- `debug-assertions` や `overflow-checks` の無効化。
- `[profile.release]` や製品バイナリの最適化設定の変更。
- テストケース数の削減。

## 不変条件

- I1: `[profile.test]` では `debug-assertions = true` と `overflow-checks = true` が維持される。
- I2: 最適化レベルの変更によって既存テストの合格件数と合否結果が変わらない。
- I3: 採用するプロファイル設定は、比較対象の CI 条件（温キャッシュのビルドとテストの合計時間）において中央値で基準を下回る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `opt-level = 2` でコンパイルした全テスト | `debug_assertions` とオーバーフロー検査が有効で全件合格する | I1, I2 |
| 冷キャッシュと温キャッシュの各 3 回比較 | 合計時間の中央値を記録し、短縮を確認した設定のみを採用する | I3 |

## 受けいれ条件

- A1: 基準（`opt-level = 1`）と候補（`opt-level = 2`）の比較結果を `docs/benchmarks/` に記録できる。
- A2: 採用した設定で `cargo test --locked` が `ubuntu-24.04` と `macos-15` の両方で通る。

## テスト設計

- `adr0118_i1_debug_checks_enabled`: `#[cfg(test)]` 内で `cfg!(debug_assertions)` が真であること、および `u8::MAX.checked_add(1)` ではなくオーバーフロー検査の前提が有効であることを確認する。
- A1 は基準と候補を交互に 3 回以上実行し、`--no-run` 時間とテスト実行時間の合計を `docs/benchmarks/` に記録する。

## トレードオフ

`opt-level = 2` にすると初回（冷キャッシュ）のコンパイル時間はわずかに増える可能性があるが、CI の大部分を占める温キャッシュ実行ではテスト実行時間の短縮分が上回ることが期待できる。
もし冷キャッシュでの増加が許容範囲を超える場合は、クレートやテスト単位の分割だけで対応し `opt-level = 1` に戻せる。

## 参考文献

- [shem のビルド、テスト、実行速度のボトルネック調査と高速化方針](../research/2026-12-17-speedup-and-test-profiling.md)。
- [macOS CI のジョブ分割とランナー共有の 3 組比較](../benchmarks/2026-12-15-macos-ci-split-trials.md)。
