# PR CI の予算遵守監査

- 日付は2026-12-13（JST）。
- 対象は `60a3a806ab6263d15f0057819680d310c218f7f3` の CI 予算、選定・計測・報告。
- 監査モデルは `gpt-6-astra`、指示者による推論強度の指定なし、実際の推論強度は `medium`。
- 監査の前後で対象コミット、追跡済み差分、stash は同じ。作業ツリーに増えた未追跡2件はメインエージェントの調査・ADR 草案。監査エージェントによるファイル変更なし。

## 監査結果

対象: `60a3a806ab6263d15f0057819680d310c218f7f3`。モデル: `gpt-6-astra`、推論強度: `medium`。リポジトリ・GitHub の変更なし。

- **予算違反／高** — `docs/budgets.md:9`、`docs/adr/0056-budget-ci-latency.md:92`（A1）。最新20件の p95 は **4,734秒**、上限300秒を4,434秒超過。11件が300秒超過、欠測0件。
- 根拠コマンド: `sh /tmp/shem-budget-audit.ihX5uz/scripts/ci/ci-latency.sh collect tett23/shem` と `... percentile /tmp/shem-budget-audit.ihX5uz/official.json` → `4734`、終了0。`summary` → `Completed CI runs: 20. Missing timestamps or checks: 0.`
- 独立照合: `gh api 'repos/tett23/shem/actions/workflows/ci.yml/runs?event=pull_request&status=completed&created=>=2026-12-06T02:54:33Z&per_page=50'` と各 `/actions/runs/<id>/attempts/1/jobs?per_page=100` を Python の日時差分で集計。20件すべての elapsed・最終ジョブ・開始前時間・実行時間が公式集計と一致。
- 最大: run `49107327180` は **4,839秒**、最終 `translations (macos-15)` の開始前4,829秒／実行10秒。
- 第2位: run `49106854040` は **4,734秒**、最終 `translations (macos-15)` の開始前4,720秒／実行14秒。
- 第3位: run `49101094123` は **3,254秒**、最終 `rust (macos-15)` の開始前2,973秒／実行281秒。
- 寄与: 上位2件は `classify` 完了後も macOS 翻訳ジョブ開始まで **4,815秒／4,695秒**ある。`.github/workflows/ci.yml:195` の依存は `classify` のみ。開始前時間が支配的だが、その全量をランナー不足だけに帰属させることは未確認。
- 選定は適合: `docs/adr/0059-measure-the-ci-budget-after-its-implementation.md:83`–87 と `scripts/ci/ci-latency.sh:34`–49、`scripts/ci/ci-latency.jq:37`–47 が対応。最新30件から cancelled 10件を除いた20件は全件初回試行で、開始日の条件を満たす。
- 破棄・集計は適合: `scripts/ci/ci-latency.jq:19`–20 で必須8チェックの終了欠測を除外し件数化、同:47 は nearest-rank。失敗・省略されたジョブを一律除外しない。
- テストは適合: `sh /tmp/shem-budget-audit.ihX5uz/scripts/ci/test-ci-latency.sh` → `CI latency budget tests passed`、終了0。`scripts/ci/test-ci-latency.sh:82,92,108,131,158` が0056 I1/A1・0059 I1/I2/I3を検査。
- 記録経路は適合: `.github/workflows/ci-budget.yml:25,58,60,94` は取得・全件表示・計測・報告を分離。`gh issue view 68 --repo tett23/shem --json state,body,comments` → OPEN、最新記録7,638秒。現在値への減少でコメントが増えないことは、悪化時だけ追記する方針と整合。
- 文書は適合: `docs/specifications.md:1412`–1415 と `README.md:278` は計測窓・300秒・待ち時間込みの説明と整合。
- 未完了: `docs/adr/0056-budget-ci-latency.md:3` は `superseded-pending`。A1未達を、採択済み実装へのADR違反とは別に扱う。
- 未確認: 実ランナーの割当事情、branch protection の現行設定、0056の予算集計以外のビルド再利用・文書分類全体。証拠一式: `/tmp/shem-budget-audit.ihX5uz/`。
