# 統合テストバイナリの主題別統合によるビルド・リンク時間短縮

## 概要

[ADR 0119](../adr/0119-consolidate-integration-test-binaries.md) の実装前後で、`CARGO_INCREMENTAL=0` かつ冷キャッシュ状態の `cargo test --locked --offline --no-run` 所要時間とテストバイナリ本数を計測した。
テストバイナリ本数は 21 本（`lib` 1、`bin` 1、統合テスト 19）から 7 本（`lib` 1、`bin` 1、`jpx_conformance` 1、主題別統合 4）へ減少し、冷キャッシュ時の `--no-run` 所要時間は 294.98 秒から 209.93 秒（85.05 秒、28.8% 短縮）に短縮した。
統合後の `cargo test --locked --offline` は 1,259 件合格、0 件失敗、1 件無視（`jpx_conformance` の外部データ依存テスト）となり、`limits` 内の `allocations` と `peak_bytes` を含む全テストが干渉なく合格した。

## 環境と方法

- 作業ブランチ: `impl/0119-consolidate-tests`（[ADR 0119](../adr/0119-consolidate-integration-test-binaries.md)）
- ツールチェイン: `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1 (3acc79c0c 2026-11-05)`
- OS: macOS (Apple Silicon)
- 計測コマンド:
  - `/usr/bin/time -p env CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=<一時ディレクトリ> cargo test --locked --offline --no-run --message-format=json`
  - 統合前・統合後ともに空の `CARGO_TARGET_DIR` を用いた冷キャッシュ状態で 1 回ずつ計測し、JSON 出力の `reason == "compiler-artifact"` かつ `profile.test == true` かつ `executable != null` の件数をテストバイナリ本数として集計した。
- 全テスト実行: `CARGO_INCREMENTAL=0 cargo test --locked --offline`

## 統合後のテストバイナリ構成

| バイナリ名 | 種別 | 含まれるモジュール / 用途 |
| --- | --- | --- |
| `shem` | `lib` | ライブラリ単体テスト（1,077 件） |
| `shem` | `bin` | バイナリ単体テスト（0 件） |
| `jpx_conformance` | `test` | ISO/IEC 15444-4 適合性テスト（単独実行維持、3 件合格・1 件無視） |
| `fixtures` | `test` | `golem_fixtures`, `golden`, `system_fonts`, `type1_seac`（34 件） |
| `rip` | `test` | `rip_check`, `rip_cli`, `rip_input`, `rip_job`, `rip_tiff`, `delivery_evidence`（22 件） |
| `cli_and_pdf` | `test` | `cli`, `diff_cli`, `cover_preview`, `encryption`, `pdf_filter_chains`, `fuzz_regressions`, `adr0119_i1_i3_binary_count_and_jpx`（103 件） |
| `limits` | `test` | `allocations`, `peak_bytes`（共通 `TrackingAllocator` と直列化ロック、20 件） |

## 結果

| 状態 | テストバイナリ本数 | `real` (秒) | `user` (秒) | `sys` (秒) | Cargo 表示 |
| --- | ---: | ---: | ---: | ---: | --- |
| 統合前（ベースライン） | 21 | 294.98 | 360.80 | 17.13 | `4m 54s` |
| 統合後 | 7 | 209.93 | 338.62 | 12.25 | `3m 29s` |
| 差分 | -14 | -85.05 (-28.8%) | -22.18 | -4.88 | -1m 25s |

- `cargo test --locked --offline --test jpx_conformance`: 3 passed, 0 failed, 1 ignored（0.00s）。
- `cargo test --locked --offline`: 1,259 passed, 0 failed, 1 ignored。
