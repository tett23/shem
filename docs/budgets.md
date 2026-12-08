# shem の予算

CI の時間は、プルリクエストのワークフロー作成から最後の必須チェックが終わるまでを測る。
ランナー待ちを含め、作成時刻が 2026-12-06T02:54:33Z（実装を main に入れたマージの時刻）以降で、取り消されていない初回試行を作成時刻が新しい順に 20 件取り、第 95 百分位を使う。
計測ワークフローが GitHub Actions から取得した時刻を集計し、結果の JSON のパスを `SHEM_CI_LATENCY_RECORDS` に渡す。

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| プルリクエストの CI | 所要時間の第 95 百分位（秒） | `<=` | 300 | `sh scripts/ci/ci-latency.sh percentile "$SHEM_CI_LATENCY_RECORDS"` | [ADR 0056 A1](adr/0056-budget-ci-latency.md#受けいれ条件) |
