# ADR 0116: プルリクエスト CI の直列段とジョブ数を削減する

Status: accepted-pending

## 文脈

[CI 予算超過の調査](../research/2026-12-17-ci-budget-resolution.md) によると、2026-12-15 時点のプルリクエスト CI の第 95 百分位は 1,976 秒であり、[ADR 0056](0056-budget-ci-latency.md) の 300 秒予算を大幅に超過している。
また、[ADR 0108](0108-trial-split-macos-ci.md) の実験 6 回を集計した結果、[ADR 0113](0113-share-macos-runner-for-required-ci.md) の macOS ランナー共用案だけでは 6 回中 4 回で基準より所要時間が長くなり、300 秒予算を解消できないことが分かった。
超過の支配的な要因は GitHub Actions のランナー割り当て待ちが複数段で積み上がる構造であるため、既存の検査項目と必須チェック名を保ったままワークフローの直列段とジョブ数を削減する。

## 調査した事項

現行の [CI ワークフロー](../../.github/workflows/ci.yml) と [文書 CI ワークフロー](../../.github/workflows/ci-documents.yml) では、以下の直列依存とジョブ分割が待ち時間を増やしている。

1. 文書のみの変更では、`classify`、`docs`（`ci-documents.yml`）、`adr` の 3 つの Ubuntu ジョブが順に起動する。
   [実行 49450852190](https://github.com/tett23/shem/actions/runs/49450852190) ではこの 3 段の開始待ちが積み上がり、文書変更だけで 368 秒を要した。
2. コード変更では、`classify` 後に最大 8 ジョブが同時投入され、さらに `native-release` 完了後に `wasm` と `png` が起動する 2 段待ちがある。
   [実行 49516170370](https://github.com/tett23/shem/actions/runs/49516170370) では `native-release` 後の `wasm` 開始待ちだけで 581 秒が発生し、全体が 1,976 秒になった。
3. `adr` と `translations (ubuntu-24.04)` はどちらも `ubuntu-24.04` 上で 10 秒前後の軽量スクリプトを実行するだけの別ジョブに分かれている。

## 実装すること

既存の必須チェック名（`adr`、`rust (ubuntu-24.04)`、`rust (ubuntu-24.04-arm)`、`rust (macos-15)`、`translations (ubuntu-24.04)`、`translations (macos-15)`、`wasm`、`png`）と検査内容を維持しつつ、以下の 3 点で直列段と同時ランナー要求数を削減する。

1. **文書経路の `docs` ジョブを `adr` ジョブへ統合する**:
   `classify` 後に `ci-documents.yml` の呼び出しジョブを挟まず、`adr` ジョブ内で文書変更時の `adr-guard`、`check-translations.sh`、`validate-ci-budget.sh` を直接実行する。
   これにより文書のみ変更時の直列段を 3 段から 2 段（`classify` → `adr`）へ減らす。
2. **`png` 検査を `native-release` ジョブへ統合する**:
   `native-release` でリリースバイナリをビルドした直後に `pngcheck` と `ImageMagick` による `scripts/ci/check-png.sh` を実行し、`native-release` のジョブ名または報告用の軽量処理で `png` の結果を保証する。
   これにより `native-release` 完了後の追加ランナー待ちを `png` 分だけ削減する。
3. **コード変更時の Ubuntu 翻訳検査を `adr` と同一ランナーへ寄せるか維持の要否を判定する**:
   Ubuntu 側のチェックは `adr` と同一の `ubuntu-24.04` 上で `scripts/test-check-translations.sh` と範囲検査を実行し、既存の `translations (ubuntu-24.04)` チェック名を維持する運用（または並列ジョブ数削減の効果検証）を行う。

なお、これらの変更は文書のみ変更時の検査（`adr-guard`、翻訳、予算定義検査）を一切省略しない。

## 実装しないこと

- 検査対象（Rust の 3 環境テスト、JPEG 2000 適合テスト、Wasm 比較、PNG 検査、翻訳検査、ADR 検査）の削減。
- 300 秒予算の閾値変更やセルフホストランナーの導入（本 ADR の効果計測後に別途判断する）。
- `cargo test --locked` 自体のビルドとテスト時間の高速化（別 ADR で扱う）。

## 不変条件

- I1: 文書のみの変更では、コード用ジョブを起動せず、`classify` と `adr` の 2 段のみで `adr-guard`、翻訳検査、予算定義検査を完了する。
- I2: コードを含む変更では、既存のすべての必須チェック名と検査項目が同じ合否基準で実行される。
- I3: `native-release` のビルド成果物に対する `check-png.sh` の検査結果は、`native-release` の直列後続ジョブを新たに待たずに確定する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `docs/` のみを変えた PR | `classify` と `adr` の 2 ジョブだけが動き、文書検査が通る | I1 |
| `docs/budgets.md` を変えた PR | `adr` ジョブ内で `validate-ci-budget.sh` が実行される | I1 |
| `src/` を変えた PR | 全必須チェック名が報告され、`png` 検査は `native-release` と同じランナーで完了する | I2, I3 |

## 受けいれ条件

- A1: 文書のみ変更、予算変更、コード変更の 3 種類の PR またはテストワークフローで、直列段の削減と全必須チェック名の成功を確認できる。
- A2: 本番反映後に作成された初回 PR CI 20 件で、第 95 百分位とランナー待ち時間の変化を計測して記録する。

## テスト設計

- `adr0116_i1_docs_only_two_stages`: `scripts/ci/classify-changes.sh` の判定とワークフロー定義を検査し、文書のみ変更で `docs` の別ジョブを経由せず `adr` 内で検査が完結することを確かめる。
- `adr0116_i2_i3_required_checks_and_png`: ワークフロー定義上の必須チェック名と `check-png.sh` の実行位置を検査し、コード変更で全チェックが維持され `png` が別ランナー待ちを持たないことを確かめる。
- A2 は本番反映後 20 件が揃った時点で `scripts/ci/ci-latency.sh` を実行して記録する。

## トレードオフ

`native-release` ジョブ内で `png` 検査を行うため、`native-release` 自体の実行時間は `pngcheck` 等の導入分（約 30 秒）増える。
しかし、`wasm` と並列に新たな Ubuntu ランナーの割り当てを待つ時間（混雑時は数分〜10 分近く）を省けるため、全体の完了時刻とランナー消費を抑えられる。

## 参考文献

- [PR CI 300 秒予算超過の原因と解消策の調査](../research/2026-12-17-ci-budget-resolution.md)。
- [ADR 0056](0056-budget-ci-latency.md)、[ADR 0108](0108-trial-split-macos-ci.md)、[ADR 0113](0113-share-macos-runner-for-required-ci.md)。
