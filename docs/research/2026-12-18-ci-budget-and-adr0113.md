# CI 300 秒予算の最新分解と [ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) 実装後の残課題

## 概要

最新の `CI budget` 実行（[50085417135](https://github.com/tett23/shem/actions/runs/50085417135)）では、完了した初回 PR CI 20 件の第 95 百分位（P95）は 1,976 秒であり、300 秒予算（[ADR 0056](../adr/0056-budget-ci-latency.md)）を超過した実行は 12 件だった。
[ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) の本番反映により `translations (macos-15)` 専用の macOS ランナー割り当て待ち（`49243814330` で 3,762 秒）は解消できるが、`rust (macos-15)` 単体の実実行時間が 262〜301 秒あるため、ランナー待ちを合算する現行定義では 300 秒予算の達成には至らない。
300 秒未満を安定して満たすには、PR 時のキャッシュ保存省略やテスト分割による `rust (macos-15)` の短縮、`wasm` の `native-release` 待ち解消、`docs-only` の 1 段化、および外部キュー待ちの扱いの見直しが必要である。

## 範囲と方法

対象は `shem` の `main` ブランチ（`e0be4bf9066ddeac2287a153ba7a6859cd16d3ee`）時点の `CI budget` 実行（[50085417135](https://github.com/tett23/shem/actions/runs/50085417135)）の `ci-latency-records`、および直近の代表実行 4 件（[50083190636](https://github.com/tett23/shem/actions/runs/50083190636)、[50055532319](https://github.com/tett23/shem/actions/runs/50055532319)、[50038851567](https://github.com/tett23/shem/actions/runs/50038851567)、[50066868825](https://github.com/tett23/shem/actions/runs/50066868825)）のジョブ・ステップ時刻である。
`scripts/ci/ci-latency.sh summary` の出力と Actions API の `created_at`、`started_at`、`completed_at` を照合し、外部キュー待ち時間と実実行時間を分解した。

## 詳細

### 予算 50085417135 の集計と超過内訳

[50085417135](https://github.com/tett23/shem/actions/runs/50085417135) の集計 20 件では、300 秒を超過した 12 件の最終チェックは `rust (macos-15)` が 5 件、`rust (ubuntu-24.04)` が 2 件、`wasm` が 2 件、`adr` が 2 件、`translations (macos-15)` が 1 件だった。
[前回の調査](2026-12-17-ci-budget-resolution.md)（[49522138048](https://github.com/tett23/shem/actions/runs/49522138048)）と比べ、P95 は 1,976 秒で変わらず、超過件数は 11 件から 12 件へ増えた。

```mermaid
flowchart LR
  C["classify<br/>(観測: 7-12s)"] --> A["adr<br/>(観測: 8-10s)"]
  C -->|docs_only=false| RM["rust (macos-15)<br/>+ 翻訳検査<br/>(観測: 262-301s)"]
  RM -->|ADR 0113 後| TM["translations (macos-15)<br/>Ubuntu 報告<br/>(見積: 5-10s)"]
  C -->|docs_only=false| RL["rust (ubuntu-24.04)<br/>(観測: 252-288s)"]
  C -->|docs_only=false| NR["png / native-release<br/>(観測: 77-99s)"]
  NR --> W["wasm<br/>(観測: 52-67s)"]
```

### ステップ別の所要時間分解

代表実行 4 件のジョブ待ち時間と主要ステップの所要時間は次のとおりである。

| 実行 ID | 全体 (秒) | 対象ジョブ | 待ち (秒) | 実行 (秒) | 主要ステップ内訳（実測） |
| --- | ---: | --- | ---: | ---: | --- |
| [50083190636](https://github.com/tett23/shem/actions/runs/50083190636) | 612 | `rust (macos-15)` | 242 | 301 | `cargo test` 197s、cache 復元 31s・保存 26s、`clippy` 15s、`checkout` 13s、`rustup` 9s |
| [50083190636](https://github.com/tett23/shem/actions/runs/50083190636) | 612 | `rust (ubuntu-24.04)` | 153 | 257 | `cargo test` 153s、cache 復元 46s・保存 18s、`rustup` 9s、`clippy` 10s |
| [50083190636](https://github.com/tett23/shem/actions/runs/50083190636) | 612 | `png` / `wasm` | 211 / 4 | 99 / 60 | `png` は build 34s + apt 21s、`wasm` は `build-wasm.sh` 28s + `rustup` 13s |
| [50038851567](https://github.com/tett23/shem/actions/runs/50038851567) | 278 | `rust (macos-15)` | 2 | 262 | `cargo test` 172s、cache 復元 25s・保存 25s、`clippy` 15s、`rustup` 9s |
| [50055532319](https://github.com/tett23/shem/actions/runs/50055532319) | 555 | `rust (ubuntu-24.04)` | 84 | 288 | `cargo test` 201s、cache 復元 25s・保存 21s、`clippy` 11s |
| [50066868825](https://github.com/tett23/shem/actions/runs/50066868825) | 411 | `classify` / `adr` | 119 / 274 | 7 / 10 | 文書のみ変更（[ADR 0116](../adr/0116-reduce-ci-wait-stages.md) 後の 2 段構成） |

`50038851567` のように待ち時間が 2 秒と極小でも、`rust (macos-15)` 単体が 262 秒を要しており、そのうち `cargo test --locked`（172〜197 秒）と `actions/cache` の復元・保存（計 50〜57 秒）が 85% 以上を占める。
また `50066868825` は [ADR 0116](../adr/0116-reduce-ci-wait-stages.md) により 2 段直列へ短縮された文書のみの変更だが、実行計 17 秒に対して外部キュー待ちが計 393 秒発生し、411 秒となった。

### [ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) 実装後の見積もりと残課題

[ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) の実装により、コード変更時の macOS ランナー要求は 2 本から 1 本に減り、`translations (macos-15)` は `rust (macos-15)` の出力を受ける Ubuntu ジョブへ置き換わる。
[ADR 0108](../adr/0108-trial-split-macos-ci.md) での同居側 BSD 翻訳検査は約 5 秒（`50083190636` の単体実行でも `Tests of the check` 2 秒 + `check-translations`）であり、`rust (macos-15)` への加算は数秒から十数秒にとどまる見込みである。
一方で、`rust (macos-15)` の `fetch-depth: 0` 化によるチェックアウト増分（数秒）と Ubuntu 報告ジョブの起動待ち（10〜60 秒程度）が末尾に加わるため、P95 の改善幅は `49243814330`（3,778 秒）型の翻訳単体遅延の排除が中心となり、300 秒予算を継続的に満たすには次の残課題が残る。

| 優先度 | 残課題 | 対象と根拠 | 次手の候補 |
| --- | --- | --- | --- |
| 1 | `rust (macos-15)` の短縮 | 実実行 262〜301 秒（テスト 172〜197s、キャッシュ計 50〜57s） | PR 時のキャッシュ保存省略（`actions/cache/restore` 化）とコンパイル/テスト時間分解 |
| 2 | `wasm`/`png` 直列解消 | `native-release` 後に `wasm` が起動（`50083190636` で計 163s、`49516170370` で待ち 581s） | `wasm` の `native-release` 待ちを外し、`rust (ubuntu-24.04)` 等と並列化または統合 |
| 3 | `docs-only` の 1 段化 | 2 段構成でもキュー待ちで 411 秒（`50066868825` で待ち 393s） | 変更分類を単一ジョブ内に統合し `classify -> adr` の 2 段待ちを 1 段へ削減 |
| 4 | 外部キュー待ちの扱い | GitHub ホステッドの混雑で 1 ジョブ待ちが 274〜1,918 秒発生 | 上記 1〜3 実施後の 20 件（[ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) A3）を見て、実行時間分離または専用ランナーを判断 |

## 再現と残る問い

```sh
gh run download 50085417135 --repo tett23/shem --name ci-latency-records --dir /tmp/ci-budget
sh scripts/ci/ci-latency.sh summary /tmp/ci-budget/ci-latency.json
gh api 'repos/tett23/shem/actions/runs/50083190636/attempts/1/jobs?per_page=100'
```

残る問いは、[ADR 0113](../adr/0113-share-macos-runner-for-required-ci.md) の本番反映後に新規作成される初回 PR CI 20 件の P95（A3）の実測値と、`cargo test --locked`（172〜197 秒）におけるコンパイル・リンク時間とテスト実行時間の内訳である。

## 参考文献

- [P1] [CI budget 実行 50085417135](https://github.com/tett23/shem/actions/runs/50085417135)（`ci-latency-records` artifact）、2026-12-17 取得。
- [P2] [PR CI 実行 50083190636](https://github.com/tett23/shem/actions/runs/50083190636)、[50038851567](https://github.com/tett23/shem/actions/runs/50038851567)、[50055532319](https://github.com/tett23/shem/actions/runs/50055532319)、[50066868825](https://github.com/tett23/shem/actions/runs/50066868825) の Actions API ジョブ・ステップ時刻、2026-12-17 取得。
- [P3] [PR CI 300 秒予算超過の原因と解消策の調査](2026-12-17-ci-budget-resolution.md)、`docs/research/2026-12-17-ci-budget-resolution.md`。
