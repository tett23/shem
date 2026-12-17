# `[profile.test]` の `opt-level = 1` と `opt-level = 2` の比較計測（2026-12-17）

## 概要

[ADR 0118](../adr/0118-benchmark-test-profile-optimization.md) に基づき、`[profile.test]` の `opt-level = 1`（ベースライン）と `opt-level = 2`（比較対象）をローカル macOS 環境で交互に 3 回ずつ計測した。

温キャッシュ条件（`tests/golem_fixtures.rs` を `touch` した後の差分ビルドと `--lib`・`--test golem_fixtures` 実行の合計）の中央値は、`opt-level = 1` が **56.31 秒**、`opt-level = 2` が **101.91 秒** となり、`opt-level = 2` は **+45.60 秒（+81.0%）悪化** した。冷キャッシュ条件の中央値は `opt-level = 1` が 203.52 秒、`opt-level = 2` が 202.09 秒（-1.43 秒、-0.7%）でほぼ同等だった。

採否基準（温キャッシュ合計時間の中央値で基準を下回ること）を満たさなかったため、[Cargo.toml](../../Cargo.toml#L14-L15) は `opt-level = 1` を維持する。

## 測定経路

```mermaid
flowchart TD
  Src["同じソース (HEAD + adr0118 テスト)"] --> Opt1["opt-level = 1 (target: shem-bench-opt1)"]
  Src --> Opt2["opt-level = 2 (target: shem-bench-opt2)"]
  Opt1 --> Cold1["冷キャッシュ: target 削除 -> --no-run -> --lib -> --test golem_fixtures"]
  Opt2 --> Cold2["冷キャッシュ: target 削除 -> --no-run -> --lib -> --test golem_fixtures"]
  Cold1 --> Warm1["温キャッシュ: touch golem_fixtures.rs -> --no-run -> --lib -> --test golem_fixtures"]
  Cold2 --> Warm2["温キャッシュ: touch golem_fixtures.rs -> --no-run -> --lib -> --test golem_fixtures"]
  Warm1 --> Record["交互に 3 回計測し中央値を比較"]
  Warm2 --> Record
```

## 環境と方法

- **基準コミット**: `74affc7086c2ac8eea88353d95dc80a662e6148a`（作業ブランチ `impl/0118-test-profile-opt`、`src/lib.rs` に `adr0118_i1_debug_checks_enabled` を追加した状態）
- **OS**: macOS 27.0 (`BuildVersion: 26A428`)
- **CPU / メモリ**: Apple M1 Max / 64 GiB (`68719476736` bytes)
- **ツールチェイン**: `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1 (3acc79c0c 2026-11-05)`
- **共通ビルドオプション**: `CARGO_INCREMENTAL=0`、`CARGO_PROFILE_TEST_DEBUG=0`、`--locked --offline`
- **プロファイル切り替え**: `CARGO_PROFILE_TEST_OPT_LEVEL=1`（`CARGO_TARGET_DIR=/private/tmp/shem-bench-opt1`）と `CARGO_PROFILE_TEST_OPT_LEVEL=2`（`CARGO_TARGET_DIR=/private/tmp/shem-bench-opt2`）。`rustc` に `-C opt-level=2` が渡ることを事前に `--verbose` 出力で確認した。
- **反復と順序**: 各ラウンドで `opt-level = 1`（冷 → 温）に続けて `opt-level = 2`（冷 → 温）を実行し、3 ラウンド繰り返した。
- **キャッシュ条件**:
  - 冷キャッシュ: 対象の `CARGO_TARGET_DIR` を削除した状態で `--no-run --lib --test golem_fixtures`、`--lib`、`--test golem_fixtures` を順に実行。
  - 温キャッシュ: 冷キャッシュ計測直後の `CARGO_TARGET_DIR` を残したまま `tests/golem_fixtures.rs` のタイムスタンプのみを更新（`os.utime`）し、同じ 3 コマンドを実行。

## 結果

数値は各条件 3 ラウンドの中央値（秒）。差は `opt-level = 2` から `opt-level = 1` を引いた値（負値が短縮、正値が悪化）。

| ケース | 指標と単位 | 反復数 | `opt-level = 1` | `opt-level = 2` | 差 | 根拠 |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| 冷キャッシュ（ビルド） | `--no-run` 時間 (s) | 3 | 140.01 | 138.81 | -1.20 | `[P1]` |
| 冷キャッシュ（`--lib`） | テスト実行時間 (s) | 3 | 60.35 | 60.22 | -0.13 | `[P1]` |
| 冷キャッシュ（`--test golem_fixtures`） | テスト実行時間 (s) | 3 | 2.92 | 3.06 | +0.14 | `[P1]` |
| 冷キャッシュ（合計） | 合計時間 (s) | 3 | 203.52 | 202.09 | -1.43 | `[P1]` |
| 温キャッシュ（差分ビルド） | `--no-run` 時間 (s) | 3 | 2.90 | 3.86 | +0.96 | `[P1]` |
| 温キャッシュ（`--lib`） | テスト実行時間 (s) | 3 | 49.49 | 95.35 | +45.86 | `[P1]` |
| 温キャッシュ（`--test golem_fixtures`） | テスト実行時間 (s) | 3 | 2.47 | 2.70 | +0.23 | `[P1]` |
| 温キャッシュ（合計） | 合計時間 (s) | 3 | 56.31 | 101.91 | +45.60 | `[P1]` |

## 詳細と再現

### 全ラウンドの実測値

| 条件 | 設定 | ラウンド | ビルド (s) | `--lib` (s) | `golem_fixtures` (s) | 合計 (s) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 冷キャッシュ | `opt-level = 1` | 1 | 211.14 | 154.51 | 2.92 | 368.57 |
| 冷キャッシュ | `opt-level = 1` | 2 | 140.01 | 60.35 | 3.16 | 203.52 |
| 冷キャッシュ | `opt-level = 1` | 3 | 82.02 | 48.15 | 2.29 | 132.47 |
| 冷キャッシュ | `opt-level = 2` | 1 | 282.02 | 105.20 | 3.22 | 390.44 |
| 冷キャッシュ | `opt-level = 2` | 2 | 119.56 | 46.94 | 2.37 | 168.87 |
| 冷キャッシュ | `opt-level = 2` | 3 | 138.81 | 60.22 | 3.06 | 202.09 |
| 温キャッシュ | `opt-level = 1` | 1 | 3.76 | 48.66 | 3.89 | 56.31 |
| 温キャッシュ | `opt-level = 1` | 2 | 2.90 | 49.49 | 2.47 | 54.86 |
| 温キャッシュ | `opt-level = 1` | 3 | 1.71 | 71.03 | 2.38 | 75.13 |
| 温キャッシュ | `opt-level = 2` | 1 | 5.24 | 111.26 | 3.87 | 120.37 |
| 温キャッシュ | `opt-level = 2` | 2 | 2.55 | 46.53 | 1.92 | 51.00 |
| 温キャッシュ | `opt-level = 2` | 3 | 3.86 | 95.35 | 2.70 | 101.91 |

### 観察と採否判断

1. 温キャッシュの差分ビルド時間は `opt-level = 1`（中央値 2.90 秒）より `opt-level = 2`（中央値 3.86 秒）の方が +0.96 秒長い。
2. 温キャッシュの `--lib` 実行時間は、`opt-level = 2` のラウンド 2 のみ 46.53 秒と短かったものの、ラウンド 1（111.26 秒）およびラウンド 3（95.35 秒）では大幅に遅く、中央値で +45.86 秒悪化した。
3. 温キャッシュ合計時間の中央値は `opt-level = 1` が 56.31 秒、`opt-level = 2` が 101.91 秒であり、基準を上回る短縮を確認できなかった。そのため [Cargo.toml](../../Cargo.toml#L14-L15) は `opt-level = 1` を維持する。

### 再現コマンド

```sh
CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_OPT_LEVEL=1 \
  CARGO_TARGET_DIR=/private/tmp/shem-bench-opt1 \
  cargo test --locked --offline --no-run --lib --test golem_fixtures
CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_OPT_LEVEL=1 \
  CARGO_TARGET_DIR=/private/tmp/shem-bench-opt1 \
  cargo test --locked --offline --lib
CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_OPT_LEVEL=1 \
  CARGO_TARGET_DIR=/private/tmp/shem-bench-opt1 \
  cargo test --locked --offline --test golem_fixtures
```

## 限界

- 本計測はローカルの Apple M1 Max（macOS 27.0）で実施しており、CI ランナー（`ubuntu-24.04` および `macos-15`）上での実測値は含まない。
- 全 21 テストバイナリではなく、代表的な `--lib` と `--test golem_fixtures` を対象としている。
- ラウンド間で実行時間のばらつき（例: ラウンド 1 の冷キャッシュが両設定とも 360 秒超、温キャッシュの `--lib` が 46 秒〜111 秒）が見られ、ローカル環境の状態や OS スケジューリングの影響を受けた可能性がある。

## 参考文献

- `[P1]` 本セッションの交互 3 回計測スクリプト出力（2026-12-17 実施、Python `time.perf_counter()` による計測）。
- `[P2]` [ADR 0118: テストプロファイルの最適化レベルを計測して決定する](../adr/0118-benchmark-test-profile-optimization.md)。
- `[P3]` [Cargo.toml](../../Cargo.toml#L12-L15)。
- `[P4]` [macOS CI のジョブ分割とランナー共有の 3 組比較](../benchmarks/2026-12-15-macos-ci-split-trials.md)。
