# PR CI 300 秒予算超過の原因と解消策の調査

## 概要

[Issue #68](https://github.com/tett23/shem/issues/68) で報告されているプルリクエスト CI の 300 秒予算超過について、最新の本番予算計測（2026-12-15）と [ADR 0108](../adr/0108-trial-split-macos-ci.md) の実験結果を分析した。
最新の初回 PR CI 20 件の第 95 百分位は 1,976 秒であり、300 秒予算を 1,676 秒超過している。
超過の主因は 2 層に分かれ、支配的なのは GitHub Actions のランナー割り当て待ち（14〜62 分）とジョブ間の直列待ちであり、副次的なのは待ち時間ゼロ時でも `rust (macos-15)` 単体が約 260 秒かかる点である。
解消には、まず [ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) の本番反映と必須チェックの並列数および直列段の削減を行い、並行して `cargo test --locked`（169〜174 秒）とキャッシュ保存および復元（計約 50 秒）の短縮、ならびにキュー待ちを含む現行予算定義の妥当性判断を進める必要がある。

## 範囲と方法

対象は `shem` の `main` ブランチ（`048405a895cbab2e1b7891421085d68ae182d497`）における `.github/workflows/ci.yml` と、最新の `CI budget` 実行結果（[49522138048](https://github.com/tett23/shem/actions/runs/49522138048)）および [ADR 0108](../adr/0108-trial-split-macos-ci.md) の実験ワークフロー `experiment-macos-ci-split.yml` の全 6 回の成功実行である。
`scripts/ci/ci-latency.sh` による 20 件の集計値と、Actions API から取得した各ジョブの `created_at`、`started_at`、`completed_at` およびステップ別の所要時間を照合し、待ち時間と実実行時間を分解した。

## 詳細

### 現状のボトルネック分解

最新の予算計測（[49522138048](https://github.com/tett23/shem/actions/runs/49522138048)）では、完了した PR CI 20 件のうち 11 件が 300 秒を超過した。
超過 11 件の最終チェックの内訳は、`rust (macos-15)` が 8 件、`translations (macos-15)` が 1 件、`wasm` が 1 件、`adr` が 1 件である。

| 実行 ID | 全体 (秒) | 最終チェック | 開始前待ち (秒) | 実行 (秒) | 主な遅延要因 |
| --- | ---: | --- | ---: | ---: | --- |
| [49516170370](https://github.com/tett23/shem/actions/runs/49516170370) | 1,976 | `wasm` | 1,918 | 58 | `classify` 待ち 286 秒、並列ジョブ待ち 830〜983 秒、`native-release` 後の `wasm` 待ち 581 秒 |
| [49243814330](https://github.com/tett23/shem/actions/runs/49243814330) | 3,778 | `translations (macos-15)` | 3,762 | 16 | macOS ランナーの割り当て待ち約 62 分 |
| [49450852190](https://github.com/tett23/shem/actions/runs/49450852190) | 368 | `adr` | 361 | 7 | 文書のみ変更で `classify` → `docs` → `adr` の 3 段直列待ち |
| [49303062692](https://github.com/tett23/shem/actions/runs/49303062692) | 454 | `rust (macos-15)` | 206 | 248 | `rust (macos-15)` 開始まで 192 秒待ち |
| [49129098763](https://github.com/tett23/shem/actions/runs/49129098763) | 292 | `rust (macos-15)` | 32 | 260 | 待ち最小時の実力値（`cargo test` 174 秒、キャッシュ計 52 秒） |

実測から、GitHub ホステッドランナーの割り当て待ちがゼロに近い理想状態（[49129098763](https://github.com/tett23/shem/actions/runs/49129098763)）でも、`rust (macos-15)` の実行だけで 260 秒、`rust (ubuntu-24.04)` で 248 秒を要する。
そのため、ランナー待ちが合計 40 秒を超えた時点で 300 秒予算を超過する構造になっている。
さらに、コード変更時の PR CI は `classify` 後に最大 8 ジョブ（macOS 2 件、Ubuntu 5 件、Ubuntu ARM 1 件）を同時投入し、`native-release` 完了後に `wasm` と `png` を投入するため、ランナー混雑時に待ち時間が累積する。

### macOS ランナー共用実験の有効性と限界

[ADR 0108](../adr/0108-trial-split-macos-ci.md) の実験は 2026-12-13 と 2026-12-15 で計 6 回（`seed=false` の冷条件 3 回、`seed=true` の温条件 3 回）成功している。
`plan` 終了から各構成の完了までの経過時間を比較した実測値は次のとおりである。

| 実験実行 ID | `seed` | 基準 max (秒) | 基準 Rust / 翻訳 (秒) | 同居案 (秒) | 差 (秒) |
| --- | --- | ---: | --- | ---: | ---: |
| [49123977336](https://github.com/tett23/shem/actions/runs/49123977336) | `false` | 569 | 306 / 569 | 308 | -261 |
| [49431559742](https://github.com/tett23/shem/actions/runs/49431559742) | `false` | 215 | 215 / 18 | 294 | +79 |
| [49435661733](https://github.com/tett23/shem/actions/runs/49435661733) | `false` | 248 | 248 / 18 | 374 | +126 |
| [49125391713](https://github.com/tett23/shem/actions/runs/49125391713) | `true` | 463 | 463 / 276 | 540 | +77 |
| [49433012835](https://github.com/tett23/shem/actions/runs/49433012835) | `true` | 684 | 684 / 453 | 670 | -14 |
| [49437143482](https://github.com/tett23/shem/actions/runs/49437143482) | `true` | 447 | 447 / 283 | 521 | +74 |

`translations (macos-15)` を `rust (macos-15)` に同居させると macOS ランナー要求を 2 本から 1 本に減らせるため、`49243814330`（3,778 秒）や `49123977336`（翻訳 569 秒）のように翻訳ジョブ単独の割り当て待ちで遅延する事象は防げる。
しかし、全 6 回の実験のうち同居案が基準より短かったのは 2 回にとどまり、残る 4 回では +74〜+126 秒長くなった。
したがって、[ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) の受けいれ条件 A1（同居候補の時間が基準より短いこと）は現時点では成立しておらず、ランナー共用だけでは 300 秒予算を解消できない。

### 解消策の優先順位と構成案

予算超過を解消するには、待ち時間の削減（ジョブ数と直列段数の削減）と実行時間の短縮（テストとキャッシュの最適化）を組み合わせる必要がある。

| 対策案 | 対象ボトルネック | 期待効果（根拠と見積もり） | 必要な手続き |
| --- | --- | --- | --- |
| 1. [ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) の本番反映 | macOS ランナー 2 本待ち | macOS 翻訳ジョブ単体の待ちをゼロ化 | 実験 6 回の結果記録と `.github/workflows/ci.yml` 更新 |
| 2. 文書のみ経路の直列段削減 | `classify` → `docs` → `adr` の 3 段待ち（`49450852190` で 368 秒） | 文書のみ PR のキュー待ち回数を 3 回から 1〜2 回へ削減 | 新規 ADR または CI 設定見直し |
| 3. `native-release` → `wasm`/`png` 直列解消 | `native-release` 後の 2 段待ち（`49516170370` で +581 秒） | `wasm`/`png` を `rust (ubuntu-24.04)` と統合または並列化し、直列待ちを解消 | 新規 ADR |
| 4. `cargo test --locked` とキャッシュ最適化 | `rust (macos-15)` 260 秒（うちテスト 174 秒、キャッシュ 52 秒） | テスト実行またはリンク時間の短縮、PR でのキャッシュ保存省略により 260 秒から 150 秒未満を狙う | ベンチマーク計測と新規 ADR |
| 5. ランナーまたは予算定義の見直し | GitHub ホステッドの外部キュー待ち（14〜62 分） | セルフホストランナー導入で外部待ちを解消、または [ADR 0056](../adr/0056-budget-ci-latency.md) の予算指標を「実行時間」と「キュー待ち」に分離 | メンテナー判断と新規 ADR |

なお、GitHub ホステッドランナーの割り当て待ち（14〜62 分）はリポジトリ側のワークフロー変更だけでは完全に制御できないため、対策 1〜4 でジョブ数と実行時間を最小化したうえで、なお外部キュー待ちが p95 を押し上げる場合は対策 5 の判断が必要になる。

## 再現と残る問い

最新の予算計測データとジョブ時刻は、以下のコマンドで取得および再現できる。

```sh
gh run download 49522138048 --name ci-latency-records --dir /tmp/ci-budget
sh scripts/ci/ci-latency.sh summary /tmp/ci-budget/ci-latency.json
gh api 'repos/tett23/shem/actions/runs/49516170370/attempts/1/jobs?per_page=100'
```

残る問いは以下の 2 点である。
1. `cargo test --locked` の 174 秒のうち、コンパイルとリンクの時間とテスト実行時間の内訳（どのテストバイナリや統合テストが支配的か）の計測。
2. [ADR 0108](../adr/0108-trial-split-macos-ci.md) の 2026-12-15 実験 4 件の数値集計と、[ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) の本番反映の可否。

## 参考文献

- [P1] [CI budget 実行 49522138048](https://github.com/tett23/shem/actions/runs/49522138048)（`ci-latency-records` artifact）、2026-12-15 取得。
- [P2] [PR CI 実行 49516170370](https://github.com/tett23/shem/actions/runs/49516170370)、[49450852190](https://github.com/tett23/shem/actions/runs/49450852190)、[49303062692](https://github.com/tett23/shem/actions/runs/49303062692)、[49129098763](https://github.com/tett23/shem/actions/runs/49129098763) の Actions API ジョブとステップの時刻、2026-12-17 取得。
- [P3] [Issue #68: 予算違反: プルリクエストの CI](https://github.com/tett23/shem/issues/68)、2026-12-17 参照。
- [P4] [PR CI の300秒予算の再計測](2026-12-13-ci-budget-recovery.md)、`docs/research/2026-12-13-ci-budget-recovery.md`。
