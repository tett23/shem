# ADR 0059: CI の 300 秒の予算を、実装の後の試行で測る

Status: accepted-pending

## 文脈

[ADR 0056](0056-budget-ci-latency.md) は、プルリクエストの CI の所要時間の第 95 百分位を 300 秒以下とする予算を決めた。
実装は、PR #65 で 2026-12-06 に main に入った。
[ADR 0056](0056-budget-ci-latency.md) は `accepted-pending` のままで、受けいれ条件 `A1`（第 95 百分位が 300 秒以下）が確かめられていない。

2026-12-08 に、main の 535914c を ADR 違反の観点で監査した（Claude Code の `auditor`、リポジトリ全体）。
記録のファイルは書かず、結果はチャットに返した。
監査は、予算について三つを指摘した。

- **予算違反：** 計測した第 95 百分位が 3,646 秒で、300 秒を超える。issue #68 が開いている。
- **計測のウィンドウ：** 20 件のウィンドウに、実装より前の試行が含まれている。
- **計測のコマンド：** 予算の一覧の計測のコマンドが、記録のファイルを渡さないと値を出さない。

## 調査した事項

### 監査の計測

監査が、写しのルートで動かしたコマンドと出力は次のとおりである。

- `sh scripts/ci/ci-latency.sh summary ci-records.json` → `Completed CI runs: 20. Missing timestamps or checks: 0.` と `P95: 3646 seconds.`
- 300 秒を超えた試行は、20 件中 9 件で、4,228、3,646、1,367、877、734、669、478、471 秒などだった。
- 最大の 3 件は、`rust (macos-15)` のジョブの開始までが 4,071、3,492、1,201 秒で、ジョブの実行は 154 秒から 166 秒だった。

### 実装の前後の試行

PR #65 のマージの時刻は、`gh pr view 65 --json mergedAt` で `2026-12-06T02:54:33Z` だった。
`gh api 'repos/tett23/shem/actions/workflows/ci.yml/runs?event=pull_request&created=>=2026-12-06T02:30:00Z'` で、その前後の試行を出した。

| run | 作成 | ブランチ | 作成から最後の必須チェックまで | 最後のジョブとその開始までの待ち |
| --- | --- | --- | --- | --- |
| 47599113199 | 02:36:41Z | `impl/0055-opentype`（PR #64） | 877 秒 | `translations (macos-15)`、14 分 26 秒 |
| 47599527114 | 02:41:37Z | `impl/0056-ci-budget` | 取り消し | |
| 47599542740 | 02:41:48Z | `test/0056-docs-ci` | 21 秒（失敗） | `adr` |
| 47599661888 | 02:43:18Z | `impl/0056-ci-budget`（PR #65） | 669 秒 | `rust (macos-15)`、8 分 3 秒 |
| 47599665034 | 02:43:21Z | `test/0056-docs-ci` | 38 秒 | `adr` |
| 47975354414 | 2026-12-08T03:00:32Z | `test/0056-code-path`（PR #67） | 168 秒 | `rust (macos-15)` |
| 47975878037 | 2026-12-08T03:04:23Z | `test/0056-code-path`（PR #67） | 159 秒 | `rust (ubuntu-24.04)` |

秒数は、`gh api repos/tett23/shem/actions/runs/<id>/attempts/1/jobs` のジョブの時刻から出した。

監査は 02:36Z 以降の試行を「実装の後」として数え、877、21、669、38 秒を挙げた。
ただし、この四件はどれもマージの時刻より前に作られている。
マージの時刻より後の PR の試行は、PR #67 の二件だけで、どちらも 300 秒以下だった。
300 秒を超えた試行は、どれも macOS のランナーの待ちが大きかった。

PR #67 は、[ADR 0056](0056-budget-ci-latency.md) の `A2` を確かめるために、ソースに注釈だけを足した試しのプルリクエストである。
一度目はキャッシュを戻し（五つのジョブで `Cache restored from key`）、二度目はキャッシュを消してから動かした（五つのジョブで `Cache not found for input keys`）。

### プルリクエストの試行が動かすもの

GitHub Actions の `pull_request` のイベントでは、`GITHUB_REF` は `refs/pull/<番号>/merge`、`GITHUB_SHA` はそのブランチの最後のマージのコミットである（参考文献の GitHub Docs）。
このマージのコミットは、プルリクエストのヘッドと、その時点のベースのブランチを合わせたものである。
そのため、PR #65 のマージより後に作られた試行は、実装の後の main を含むワークフローで動く。

### 計測のスクリプト

- 記録を集める `collect` は、`gh api` で GitHub Actions の API を呼ぶ（[scripts/ci/ci-latency.sh:10-50](https://github.com/tett23/shem/blob/535914cb1ef7af11bc3d3279df70fafc2b5575a3/scripts/ci/ci-latency.sh#L10-L50)）。
- `collect` は、25 件のページを全部処理してから件数を見て、20 件たまるか、25 件未満のページに来るまでさかのぼる。試行ごとに、ジョブの一覧の API を呼ぶ。
- `percentile` は、記録のファイルを `$2` で受け取り、`jq -er 'select(.count >= 20) | .p95'` で値を出す（[scripts/ci/ci-latency.sh:53](https://github.com/tett23/shem/blob/535914cb1ef7af11bc3d3279df70fafc2b5575a3/scripts/ci/ci-latency.sh#L53)）。環境変数は読まない。
- 今の `percentile` の振る舞いは、精読で動かして確かめた。

  | 呼び方 | 結果 |
  | --- | --- |
  | `percentile ""`（[docs/budgets.md](../budgets.md) の呼び方で、変数が無いとき） | `jq: error: Could not open file`、終了コード 2 |
  | `percentile`（引数なし） | `$2` が未割り当てのエラー、終了コード 1 |
  | `count` が 19 の記録 | 出力なし、終了コード 4 |
  | `count` が 20 の記録 | 値を出し、終了コード 0 |

- 既存のテスト（`scripts/ci/test-ci-latency.sh`）は、試行の作成の時刻を `1700000000 + id`（2023 年）にしている。
- 計測のワークフローは、記録を集めるジョブと、`budget-check --measure-to` で計測するジョブを分け、記録のファイルのパスを `SHEM_CI_LATENCY_RECORDS` で渡す（[.github/workflows/ci-budget.yml](https://github.com/tett23/shem/blob/535914cb1ef7af11bc3d3279df70fafc2b5575a3/.github/workflows/ci-budget.yml)）。
- リポジトリは公開されている（`gh api repos/tett23/shem --jq .visibility` → `public`）。
- 試行の一覧の API は、`created=>=<時刻>` で作成の時刻の下限を受け付ける（上の表を出したコマンドで確かめた）。

## 実装すること

### 計測のウィンドウ

- 第 95 百分位に使う試行は、作成の時刻が 2026-12-06T02:54:33Z（PR #65 のマージの時刻）以降の試行に限る。
- 時刻は `scripts/ci/ci-latency.sh` に定数で置き、[ADR 0056](0056-budget-ci-latency.md) と、この ADR を注釈に書く。
- `collect` は、試行の一覧の API に `created=>=2026-12-06T02:54:33Z` を渡し、下限より前の試行のジョブの一覧を取らない。
- ウィンドウの数え方（新しい順に 20 件、初回の試行だけ、取り消しを除く）は、[ADR 0056](0056-budget-ci-latency.md) のとおりとする。
- ウィンドウが 20 件に満たない間は、[ADR 0056](0056-budget-ci-latency.md) のとおり、比較と違反の報告を保留する。

### 計測のコマンドを単独で動くようにする

- `percentile` は、`$2` が無いときと空のとき、公開の GitHub Actions の API から、トークンを使わずに記録を集めてから、第 95 百分位を出す。
- 記録を集めるのには `curl` を使い、`gh` を使わない（トークンの無い環境で動かすため）。
- 対象のリポジトリは、`GITHUB_REPOSITORY` があればそれとし、無ければ `tett23/shem` とする。
- ウィンドウが 20 件に満たなければ、値を出さずに、件数を標準エラーに書き、終了コード 1 で終わる（今の終了コード 4 を変える）。
- 計測のワークフローは、今のとおり、別のジョブで集めた記録のファイルを渡す。
- 予算の一覧の計測のコマンドの文は変えない。

### 文書と [ADR 0056](0056-budget-ci-latency.md) の記録

- 仕様の CI の予算の節（[docs/specifications.md](../specifications.md) の 524 行目と 525 行目のあたり）と、[docs/budgets.md](../budgets.md) の説明（4 行目）に、ウィンドウの下限の時刻を書く。
- ロードマップの「CI の 300 秒予算（未実装）」は、実装が入って受けいれの確かめを待っていることを書く文に直す。
- [ADR 0056](0056-budget-ci-latency.md) のステータスを、`accepted-pending` から `superseded-pending [{"part":"受けいれ条件 A1 の計測のウィンドウ","by":["docs/adr/0059-measure-the-ci-budget-after-its-implementation.md"],"kind":"supplement"}]` にする。
  [ADR 0056](0056-budget-ci-latency.md) の実装の確かめ（`A1`）が終わったら、変更の配列を同じにしたまま `superseded [...]` にする。

### issue #68

- issue #68 は、ウィンドウの直しを入れた後の計測で予算を満たせば、`budget-check` の決まりのとおり、満たしたことの知らせを一度だけ書かせる。
  issue は閉じない。

## 実装しないこと

- 予算の値（300 秒）と、ランナーの待ちを含めること（[ADR 0056](0056-budget-ci-latency.md) `A1`）を変えること。
  macOS のランナーの待ちが第 95 百分位を 300 秒より上に押し上げるかは、実装の後の試行が 20 件たまってから判断する。
  押し上げるなら、そのときに別の ADR で、ランナーの選び方か予算の決め方を変える。
- 監査の記録のファイルを作ること。

## 不変条件

- `I1`: 第 95 百分位に使う試行は、どれも作成の時刻が 2026-12-06T02:54:33Z 以降である。
- `I2`: ウィンドウの試行が 20 件以上なら、`percentile` は第 95 百分位の値を一つの数として標準出力の最後の行に出し、終了コード 0 で終わる。20 件未満なら、値を出さず、終了コード 1 で終わる。
- `I3`: 同じ API の応答から集めた記録について、`percentile` に記録のファイルを渡したときの値と、`$2` を空にして API から集めたときの値は同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 2026-12-06T02:54:32Z に作られた試行 | ウィンドウに入らない | `I1` |
| 2026-12-06T02:54:33Z に作られた試行 | ウィンドウに入る | `I1` |
| ウィンドウの試行が 19 件 | 値を出さず、終了コード 1 | `I2` |
| ウィンドウの試行が 20 件 | 値を出し、終了コード 0 | `I2` |
| 記録のファイルを渡す | そのファイルから求める | `I3` |
| `$2` が空 | API から集めて求め、上と同じ値 | `I3` |
| 引数なし | API から集めて求め、上と同じ値 | `I3` |

## 受けいれ条件

- `A1`: 引数なしで、リポジトリのルートで `sh scripts/ci/ci-latency.sh percentile` を動かすと、ウィンドウが 20 件以上なら値を一つ出し、20 件未満なら件数を出して終了コード 1 で終わる（手で確かめる。手順はテスト設計の `A1`）。

## テスト設計

- `I1`、`I2`、`I3`: 時刻を固定した API の応答で、境界の表のとおりになることを、`scripts/ci/test-ci-latency.sh` に足すテストで確かめる。
  - テストの名前は、シェルの関数の名前として `adr0059_i1_…` の形とする。
  - API を呼ぶ部分は、応答のファイルを返す差し替えで動かし、ネットワークに出ない。
  - 既存のテスト（`adr0056_…`）の作成の時刻は、ウィンドウの下限より後ろに移す。
- `A1`: 実装の後に、手元のリポジトリのルートで、引数なしで `sh scripts/ci/ci-latency.sh percentile` を動かし、出力と終了コードをプルリクエストに書く。

## トレードオフ

- ウィンドウを実装の後に限るので、20 件がたまるまで、予算と比べられない期間が延びる。
  そのかわり、実装の前の試行が予算の判断を左右しない。
- トークンを使わない API の呼び出しは、一時間に 60 回の制限を受ける（参考文献の GitHub Docs）。
  一回の計測で、試行の一覧の呼び出しと、ウィンドウの試行ごとのジョブの一覧の呼び出しを合わせて、おおよそウィンドウの試行の数に一を足した回数を呼ぶ。
  手元で続けて何度も動かすと、制限にかかることがある。

## 参考文献

- [ADR 0056](0056-budget-ci-latency.md)
- [docs/budgets.md](../budgets.md)
- GitHub Docs, Events that trigger workflows（`pull_request` の `GITHUB_SHA` と `GITHUB_REF`） https://docs.github.com/en/actions/writing-workflows/choosing-when-your-workflow-runs/events-that-trigger-workflows#pull_request
- GitHub Docs, REST API endpoints for workflow runs https://docs.github.com/en/rest/actions/workflow-runs
- GitHub Docs, Rate limits for the REST API https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api
