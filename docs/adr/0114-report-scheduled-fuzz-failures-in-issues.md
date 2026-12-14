# ADR 0114: 定期の fuzz の失敗を issue に記録し、CI で確かめる受けいれ条件を待たずに採択する

Status: accepted-pending

## 文脈

2026-12-14 に、指示者は、CI やベンチマークで確かめる受けいれ条件を待たずに ADR を採択し、条件を満たさなかったら issue を自動で立てると決めた。
リポジトリを横断する決まりは [dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md) が定める。
それによれば、各リポジトリは、数の条件を予算の一覧と `bin/budget-check` で、成否の条件を `ci-failure` の issue で追う。
成否の条件の issue は、定期のワークフローの完了ごとに動く報告のワークフローが、dotfiles の `bin/report-ci-failure --run` で立てる。
この ADR は、Shem にその報告のワークフローを足し、今の受けいれ条件をこの仕組みにつなぐ。

Shem の定期の fuzz は、[ADR 0081](0081-coverage-guided-fuzzing.md) により、見つけたものを issue に書かない。
書き込みの権限を CI に渡さないためである。
この ADR は、その決まりのうち issue に書かない部分を変える。
fuzz を動かすワークフローには、今のまま書き込みの権限を渡さない。

## 調査した事項

- `origin/main` (2026-12-14) で `schedule` を持つワークフローは、`fuzz.yml` (名前 `Fuzz`、cron `17 3 * * *`) だけである。
- `fuzz.yml` は、ジョブ `fuzz` の行列で 8 個の対象 (`render`、`inflate`、`ccitt`、`jbig2`、`jpeg`、`jpx`、`content`、`image`) を 600 秒ずつ動かす (22 行、50〜51 行)。権限は `contents: read` だけで、打ち切りは 45 分である (11〜12 行、18 行)。
- [ADR 0081](0081-coverage-guided-fuzzing.md) は、「issue やコメントは書かない」(138〜139 行) と決め、実装しないことに「見つけたものを issue に自動で書くこと。書き込みの権限を CI に渡さないためである。」(178〜179 行) を挙げる。
- [ADR 0056](0056-budget-ci-latency.md) は `superseded-pending` で、受けいれ条件は A1 (PR の CI の所要時間の p95 が 300 秒以下) と A2 (実際の PR で、文書だけの経路と、コードを変えた経路のキャッシュの無い場合と復元できる場合を確かめる) である (92〜93 行)。
- [ADR 0059](0059-measure-the-ci-budget-after-its-implementation.md) (`accepted`) は、[ADR 0056](0056-budget-ci-latency.md) の A1 の計測のウィンドウを補う。
- 予算の一覧 (`docs/budgets.md`) の 9 行は A1 そのものの行で、`ci-budget.yml` が `workflow_run` (CI の完了) で `bin/budget-check` を動かす。2026-12-13 の監査 (`docs/audits/2026-12-13-ci-budget-conformance-audit.md` の 12 行) は、p95 を 4,734 秒と記録した。
- A2 を示す記録は、`docs/audits/` と `docs/benchmarks/` に見つからなかった。

## 実装すること

### 報告のワークフロー

`.github/workflows/ci-failure.yml` を足す。
このワークフローは、`on.workflow_run` で `Fuzz` の `completed` を受ける。
ジョブ `report` は一つで、次の式が真のときだけ動く。

```yaml
if: >-
  ${{ (github.event.workflow_run.event == 'schedule' || github.event.workflow_run.event == 'workflow_dispatch')
      && github.event.workflow_run.head_branch == 'main'
      && github.event.workflow_run.conclusion != 'cancelled' }}
```

ジョブの権限は `actions: read`、`contents: read`、`issues: write` だけとし、`timeout-minutes` は 5 とする。
ジョブは、dotfiles を固定したコミットで `.ci-tools` にチェックアウトし (`persist-credentials: false`)、`GH_TOKEN` と `GH_REPO` を渡して `sh .ci-tools/bin/report-ci-failure --run <実行の番号> fuzz` を動かす。
Shem のリポジトリはチェックアウトせず、ビルド、テスト、`cargo` は動かさない。
固定する dotfiles のコミットは、[dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md) の `bin/report-ci-failure` を含む最初のコミット以降とする。

失敗した対象は、`定期の fuzz の失敗: fuzz (<対象>)` の `ci-failure` の issue になる。
見つけた入力は、今のまま `fuzz.yml` がアーティファクトに上げ、issue の本文の実行の URL からたどれる。

### [ADR 0081](0081-coverage-guided-fuzzing.md) の記録

[ADR 0081](0081-coverage-guided-fuzzing.md) のステータスの変更の配列に、`{"part":"報告 (issue やコメントは書かない)","by":["docs/adr/0114-report-scheduled-fuzz-failures-in-issues.md"],"kind":"replace"}` を足す。
`fuzz.yml` の冒頭のコメント (3〜5 行) も、「失敗は `ci-failure.yml` が issue にする」と書き換える。

### 受けいれ条件の扱い

[ADR 0056](0056-budget-ci-latency.md) は、この ADR の実装と同じ PR で、`superseded-pending [...]` から `superseded [...]` に変える (変更の配列は今と同じ)。
A1 は、予算の一覧の 9 行と `ci-budget.yml` に任せる。
`ci-budget.yml` は PR の CI の完了ごとに動くので、[dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md) の「繰り返し確かめる」を満たす。
今の値は条件を満たしていないが、`ci-budget.yml` の `bin/budget-check` が `budget-violation` の issue でこの違反を追う。
A2 は、Actions の実行の記録から、文書だけの PR、コードを変えた PR のキャッシュの無い実行と復元した実行を一つずつ探して確かめ、実行の番号を実装の PR に書く。
見つからない経路は、実装の PR の本文に「未確認」と書き、採択は待たせない。
A2 は Actions の実行の記録で決まる成否の条件であり、未確認の経路は、その経路の PR が来たときに CI が通るかで分かるためである。

### この ADR で扱わない ADR

[ADR 0100](0100-reduce-macos-ci-test-build-time.md) の A2 (キャッシュを復元した 3 組の比較) と [ADR 0108](0108-trial-split-macos-ci.md) の A1 は、CI の構成を何組か並べて比べる条件である。
比べる構成を動かす `experiment-macos-ci-split.yml` は、実験のブランチへの `push` でだけ動き、比べた値を一つの判定にするスクリプトが無い。
そのため、これらは [dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md) の比較の条件にまだつなげられず、この ADR では `accepted-pending` のまま残す。
つなぐ仕組みは、続く ADR で決める。

### 仕様書

仕様書の「fuzzing」の節に、失敗の報告を足し、「CI の実行と時間予算」の節に、`ci-failure` の issue と受けいれ条件の扱いを足す。
どちらにも、この ADR と [dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md) へのリンクを付ける。

## 実装しないこと

- `fuzz.yml` に書き込みの権限や報告の段を足すこと。
- 通常 CI (`ci.yml`) の失敗を issue にすること。PR で見えるためである。
- issue を自動で閉じること。
- 予算の一覧と `ci-budget.yml` を変えること。

## 不変条件

- I1: `ci-failure.yml` の `on.workflow_run.workflows` の集合は、`.github/workflows/` の中で `on.schedule` を持つワークフローの `name` の集合に等しい。
- I2: `ci-failure.yml` の唯一のジョブの `permissions` は `{actions: read, contents: read, issues: write}` に等しく、`if` は「報告のワークフロー」の式に等しい。
- I3: `ci-failure.yml` のチェックアウトは `tett23/dotfiles` を 40 桁のコミットで固定した一つだけで、`persist-credentials` は `false` であり、`run` に `cargo` が無い。
- I4: `fuzz.yml` のどのジョブも、`issues: write` を持たない。
- I5: `ci-failure.yml` の `run` は `report-ci-failure --run` に、`github.event.workflow_run.id` と種類 `fuzz` を渡す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 今の `.github/workflows/` | 見張る集合が `{Fuzz}` | I1 |
| `schedule` を持つワークフローを一つ足し、`ci-failure.yml` を変えない | テストが落ちる | I1 |
| `ci-failure.yml` のジョブの権限に `contents: write` を足す | テストが落ちる | I2 |
| `if` から `head_branch` の条件を消す | テストが落ちる | I2 |
| dotfiles の `ref` を `master` にする | テストが落ちる | I3 |
| `fuzz.yml` に `issues: write` を足す | テストが落ちる | I4 |
| 種類を `scheduled` にする | テストが落ちる | I5 |

## 受けいれ条件

- A1: I1〜I5 のテストが、通常 CI で通る。
- A2: 実装をマージした後に、`fuzz.yml` を `workflow_dispatch` で一度動かし、`ci-failure.yml` の実行が終了コード 0 で終わる。

A2 は、この ADR が決める扱いにより、採択を待たせない。

## テスト設計

- I1〜I5: `scripts/ci/test-ci-failure-workflow.sh` で、`yq` (mikefarah 版) で `.github/workflows/*.yml` を読み、上の性質を確かめる。境界の表の「テストが落ちる」の行は、一時ディレクトリに写したワークフローを書き換えて確かめる。テストの名前は `ADR 0114 I1: ...` の形にする。GitHub の Ubuntu ランナーに `yq` があるかは確かめていないので、無ければ実装で入れる段を足す。
- `fuzz.yml` の冒頭のコメントの書き換えは、実装の PR のレビューで目で確かめる。題 `定期の fuzz の失敗: fuzz (<対象>)` の形は、dotfiles の `bin/report-ci-failure` のテストが確かめる。
- A1: 上のテストを、通常 CI の `rust-linux` のジョブの `scripts/ci/test-*.sh` の段 (132〜135 行) に並べて動かす。
- A2: エージェントが `gh workflow run fuzz.yml` と `gh run list --workflow ci-failure.yml --limit 1` で確かめ、実行の番号を実装の PR に書く。

## トレードオフ

- [ADR 0081](0081-coverage-guided-fuzzing.md) が避けた書き込みの権限を、報告のワークフローには渡す。報告のワークフローは、Shem のコードもその依存も動かさず、決めたコミットの dotfiles のスクリプトだけを動かすので、侵された依存がトークンを使う経路は無い。
- `workflow_run` は、既定のブランチにあるワークフローの定義で動く。そのため、`ci-failure.yml` を変える PR は、マージするまで報告のワークフローを試せない。
- CI の構成の比較の条件は、この ADR では採択を待たせたまま残る。

## 参考文献

- [dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md)
- [tett23/ktav ADR 0068](https://github.com/tett23/ktav/blob/b7291c462fc0ff33f37f1adf91bf8407c784d40a/docs/adr/0068-accept-ci-checked-conditions-and-report-failures-in-issues.md)
- [GitHub Docs: Events that trigger workflows (workflow_run)](https://docs.github.com/en/actions/writing-workflows/choosing-when-your-workflow-runs/events-that-trigger-workflows#workflow_run)
