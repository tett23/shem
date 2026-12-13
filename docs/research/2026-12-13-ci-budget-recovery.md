# PR CI の300秒予算の再計測

## 概要

本番の予算計測ラン [49118834418](https://github.com/tett23/shem/actions/runs/49118834418) が採った直近20件では、第95百分位が4,734秒だった。
300秒を超えた11件は、すべて最後の必須ジョブが始まる前に300秒を超えていた。
最後の必須ジョブは7件が macOS Rust、4件が macOS 翻訳だった。

## 計測方法

基準は shem の main `60a3a806ab6263d15f0057819680d310c218f7f3` とする。
[ADR 0056](../adr/0056-budget-ci-latency.md) と [ADR 0059](../adr/0059-measure-the-ci-budget-after-its-implementation.md) に従い、初回の取り消されていない PR CI の最新20件について作成から最後の必須チェック終了までを測った。
同じ CI の artifact を既存集計に入力した結果と、Actions API の初回ジョブの時刻を照合した。
以下の開始待ちは `classify` の完了から、ランナー名を持つ各 macOS ジョブの開始までの差とする。
実行には、セットアップとキャッシュの保存などの終了処理も含む。

```mermaid
flowchart LR
  A["本番 CI の計測 artifact"] --> B["20件の p95 と最終必須チェック"]
  C["初回ジョブの Actions API"] --> D["classify からの待ちと実行を分解"]
  B --> E["対策の範囲"]
  D --> E
```

## 結果

| PR CI 試行 | 全体（秒） | 最後の必須チェック | classify 完了から開始（秒） | 実行（秒） | macOS Rust 終了まで（開始はワークフロー作成、秒） |
| --- | ---: | --- | ---: | ---: | ---: |
| [49107327180](https://github.com/tett23/shem/actions/runs/49107327180) | 4,839 | macOS 翻訳 | 4,815 | 10 | 1,201 |
| [49106854040](https://github.com/tett23/shem/actions/runs/49106854040) | 4,734 | macOS 翻訳 | 4,695 | 14 | 2,907 |
| [49101094123](https://github.com/tett23/shem/actions/runs/49101094123) | 3,254 | macOS Rust | 2,939 | 281 | 3,254 |
| [49106509695](https://github.com/tett23/shem/actions/runs/49106509695) | 3,223 | macOS 翻訳 | 3,167 | 17 | 587 |
| [49117685239](https://github.com/tett23/shem/actions/runs/49117685239) | 682 | macOS Rust | 303 | 367 | 682 |

2本目の macOS ランナーの要求を外せば、翻訳ジョブだけで生じる待ちを避けられる。
ただし、上の2件目と3件目は macOS Rust の完了にも2,907秒と3,254秒かかっている。
翻訳をまとめるだけで300秒以内に戻るとは判定できない。

## 採択済み対策の状況

[ADR 0100](../adr/0100-reduce-macos-ci-test-build-time.md) の [試行49092401610](https://github.com/tett23/shem/actions/runs/49092401610) では、冷キャッシュでの Cargo ビルドの中央値が173秒から115秒に短縮した。
復元ありを予定していた6ジョブも成功したが、ログではすべて cache miss だった。
復元ありの短縮は未確認である。

[ADR 0108](../adr/0108-trial-split-macos-ci.md) の [冷キャッシュ試行49106855904](https://github.com/tett23/shem/actions/runs/49106855904) では、基準 Rust と Rust・翻訳の同居案で、21対象のテスト名ハッシュと1,203件合格、0件失敗、1件無視が一致した。
macOS 翻訳の同居ステップは5秒だった。
冷試行の開始から最後の基準ジョブまでは71分56秒、同居ジョブまでは94分58秒だった。
別々のランナーの待ちと Rust ステップの差を含む一組の観測であり、同居案の短縮率は未確認である。
分割先のジョブがスキップされ、全構成の比較は成立しなかった。
[温キャッシュ試行49106962838](https://github.com/tett23/shem/actions/runs/49106962838) では、基準と分割ビルドが共通キャッシュを復元できなかった。

本番の候補は、macOS Rust と BSD 翻訳検査のランナーを共用し、必須チェックの結果を個別に返す構成とする。
同居案の対照を有効な試行で再計測し、共有によって減るランナー要求、開始待ち、報告ジョブまで含めた終了時刻を確かめる。
実験は1組の成立を確認してから追加し、本番 PR の列に多数の実験ジョブを同時に追加することを避ける。
予算に収まったかどうかは、本番の同じ最新20件の集計で判断する。

## 2026-12-14 の再試行と本番反映

[PR #157](https://github.com/tett23/shem/pull/157) で実験ワークフローのスキップ連鎖と共通キャッシュの受け渡しを修正した。
同じ `8b770793a64a051bd756bdc721d1f33c4182c3c7` の冷・温各1組で全構成の比較が通過した。
両組とも基準・同居・分割の22対象、1,229合格、0失敗、1無視が一致した。
同居案は冷条件では独立翻訳の開始待ちを省いた。
温条件では基準と独立翻訳が同時に開始し、同居案の終了のほうが遅かった。

| 実験 | 基準の終了（秒） | 同居案の終了（秒） | ビルド後分割の終了（秒） |
| --- | ---: | ---: | ---: |
| [冷 49123977336](https://github.com/tett23/shem/actions/runs/49123977336) | 581 | 320 | 760 |
| [温 49125391713](https://github.com/tett23/shem/actions/runs/49125391713) | 472 | 549 | 712 |

終了時刻は実験ワークフローの作成から各構成の最後のジョブまでを測った。
温条件には3構成が共有する seed 準備が269秒含まれる。
実験の釣り合いを比較する指標であり、本番 PR の所要時間と分母が異なる。
[ADR 0108](../adr/0108-trial-split-macos-ci.md) の冷・温各3組は未達である。

[PR #128](https://github.com/tett23/shem/pull/128) は、冷条件でのテストビルドの短縮を確認して本番に反映した。
[マージ後の main の CI](https://github.com/tett23/shem/actions/runs/49125927811) は成功した。
macOS Rust のジョブ実行は358秒で、Cargo テストステップは253秒、キャッシュの保存処理は48秒だった。
この試行は main への push であり、必須 PR CI の p95 には数えない。

[ADR 0100 の温再試行](https://github.com/tett23/shem/actions/runs/49124155164) は debug=0 の復元とテストに成功した。
debug=2 は保存記録があった同じキーの復元で停止した。
同条件の比較を取るため、両プロファイルとも同一実行内の成果物を復元する [試行49126199230](https://github.com/tett23/shem/actions/runs/49126199230) を開始した。
この方式で使う成果物の転送は本番の Actions cache とは別に測る。

本番変更前に完了した [予算計測49125173549](https://github.com/tett23/shem/actions/runs/49125173549) でも p95 は4,734秒、超過は20件中12件だった。
本番変更後の初回試行が20件そろってから、同じ集計方法で予算への効果を評価する。

## 再現

```sh
gh run download 49118834418 --name ci-latency-records --dir "$work"
sh scripts/ci/ci-latency.sh summary "$work/ci-latency.json"
sh scripts/ci/ci-latency.sh percentile "$work/ci-latency.json"
gh api 'repos/tett23/shem/actions/runs/49106854040/attempts/1/jobs?per_page=100'
```

## 参考文献

- [予算違反 issue #68](https://github.com/tett23/shem/issues/68) と [現行の予算](../budgets.md)。
- [macOS CI と Rust の前回計測](2026-12-13-macos-ci-job-split-and-rust-profile.md)。
