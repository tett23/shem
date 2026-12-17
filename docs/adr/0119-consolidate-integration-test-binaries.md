# ADR 0119: 統合テストバイナリを主題別に統合してリンク時間を短縮する

Status: accepted-pending

## 文脈

[ボトルネック調査](../research/2026-12-17-speedup-and-test-profiling.md) によると、現在 `tests/` 直下に 19 本の統合テストファイルが存在し、`lib` と `bin` を合わせて 21 本のバイナリが個別にビルドおよびリンクされている。
ローカル環境（Apple M1 Max）の `cargo test --locked --offline --no-run` は 147.58 秒を要しており、21 回のリンクと各バイナリの起動オーバーヘッド（最小のテストでも 1 本あたり約 0.23 秒）が積み上がっている。
既存のテスト関数名と検査内容を維持したまま統合テストバイナリを主題別に束ね、リンク時間と起動オーバーヘッドを削減する。

## 調査した事項

1. `tests/` には現在 19 本の `.rs` ファイル（`allocations`, `cli`, `cover_preview`, `delivery_evidence`, `diff_cli`, `encryption`, `fuzz_regressions`, `golden`, `golem_fixtures`, `jpx_conformance`, `pdf_filter_chains`, `peak_bytes`, `rip_check`, `rip_cli`, `rip_input`, `rip_job`, `rip_tiff`, `system_fonts`, `type1_seac`）がある。
2. リポジトリ内のワークフローと ADR で `--test <名前>` によりバイナリ名を直接指定しているのは、[CI ワークフロー](../../.github/workflows/ci.yml#L158) と [ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md)、[ADR 0084](0084-drop-jpeg-2000-class-0-comparisons.md) が参照する `jpx_conformance` のみである。
3. 残り 18 本のうち `rip_check`, `rip_cli`, `rip_input`, `rip_job`, `rip_tiff`, `delivery_evidence`（RIP 関連 6 本）はそれぞれ 0.23〜1.89 秒、その他 12 本も `golem_fixtures` と `golden` 以外は 0.23〜9.30 秒であり、個別にバイナリを分ける必然性が薄い。

## 実装すること

`tests/jpx_conformance.rs` は `--test jpx_conformance -- --ignored` での単独実行を維持するため独立バイナリのまま残す。
残る 18 本の統合テストファイルを、以下のように主題別の少数バイナリ（4 本）へ統合する。

1. `tests/fixtures.rs`: `golem_fixtures`、`golden`、`system_fonts`、`type1_seac` をサブモジュールとしてまとめる。
2. `tests/rip.rs`: `rip_check`、`rip_cli`、`rip_input`、`rip_job`、`rip_tiff`、`delivery_evidence` をサブモジュールとしてまとめる。
3. `tests/cli_and_pdf.rs`: `cli`、`diff_cli`、`cover_preview`、`encryption`、`pdf_filter_chains`、`fuzz_regressions` をサブモジュールとしてまとめる。
4. `tests/limits.rs`: グローバルアロケータやピークメモリ計測のようにプロセス全体の設定に依存する `allocations` と `peak_bytes` を、状態干渉の有無を確認したうえで独立維持または専用バイナリとしてまとめる（グローバルアロケータを使う `allocations` が他テストの計測に影響する場合は `allocations` のみ独立を維持する）。

各元ファイルは `mod <元のファイル名>;` で呼び出すモジュールへ移し、テスト関数名（`adrNNNN_...` を含む）とアサーションは変更しない。

## 実装しないこと

- `tests/jpx_conformance.rs` の統合。
- 各テスト関数内の検査ロジックやテストケース数の削減。
- 製品コード（`src/`）の変更。

## 不変条件

- I1: `cargo test --locked --test jpx_conformance -- --ignored` は従来どおり単独で実行できる。
- I2: 統合前後の全テスト関数数（共通テストモジュール内の補助テストの重複実行を除く実試験関数）と全件の合否が一致する。
- I3: テストバイナリ本数が 21 本から 7 本以下（`lib`、`bin`、`jpx_conformance`、統合 3〜4 本）へ減少し、冷キャッシュおよび差分ビルド時の `--no-run` 所要時間が短縮される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `cargo test --locked --test jpx_conformance -- --ignored` | `jpx_conformance` のみが実行される | I1 |
| 統合後の `cargo test --locked --offline` | 全テストが合格し、`allocations` 等の計測値が他テストと干渉しない | I2 |
| `cargo test --locked --offline --no-run` | 生成されるテストバイナリ数が 7 本以下になる | I3 |

## 受けいれ条件

- A1: `cargo test --locked --offline` および `cargo test --locked --test jpx_conformance` が全件合格する。
- A2: 統合前後で `--no-run` 所要時間とバイナリ数を計測し、`docs/benchmarks/` に短縮結果を記録する。

## テスト設計

- `adr0119_i1_i3_binary_count_and_jpx`: `cargo test --locked --offline --no-run --message-format=json` の出力からテストバイナリ数と `jpx_conformance` の存在を確認する。
- A1 は統合後の全テスト実行および `allocations` / `peak_bytes` の干渉有無の検証で確認する。

## トレードオフ

特定の小規模テストだけを `--test rip_cli` のようにバイナリ名で絞る場合は、`--test rip rip_cli::` のようにモジュール名フィルタを使う形に変わる。
一方、リンク回数が 3 分の 1 以下に減ることで、ビルド時間の短縮と `target/` ディスク容量の削減が得られる。

## 参考文献

- [shem のビルド、テスト、実行速度のボトルネック調査と高速化方針](../research/2026-12-17-speedup-and-test-profiling.md)。
- [CI ワークフロー](../../.github/workflows/ci.yml) と [ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md)。
