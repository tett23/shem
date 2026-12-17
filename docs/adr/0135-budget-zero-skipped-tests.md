# ADR 0135: テストのスキップを 0 件に保つ予算を設け、CI で継続的に検証する

Status: accepted-pending

## 文脈

[予算の一覧](../budgets.md) には現在、「プルリクエストの CI」の所要時間（第 95 百分位が 300 秒以下）の予算だけがあり、テストのスキップ件数を監視する予算が無い。
そのため、Rust の `#[ignore]` 属性や Deno の `ignore` 指定が追加されたり、CI ワークフローの条件分岐の誤りによって必須テストジョブが `skipped` になったりしても、予算違反として自動検出されない。

一方で、本リポジトリには意図的に `#[ignore]` を付けているテストが 1 件存在する。
[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) で導入した `tests/jpx_conformance.rs` の適合テストは、外部ファイル 52 MB の取得を要するため通常の `cargo test` では無視し、Linux x86-64 環境の CI だけで `-- --ignored` を付けて実行している。

また、`docs/budgets.md` の変更時や文書だけのプルリクエストでは、`adr` ジョブが `scripts/ci/validate-ci-budget.sh` を通じて予算の計測コマンドを実行する。
そのため、計測コマンドに `cargo test` や `deno test` を直接書くと、文書だけの変更でビルドとテストを省く方針に反し、時間超過も招く。

そこで、この ADR は、`ci-budget.yml` が完了済みのコード変更 PR CI 実行のログから未実行のテスト数を集計し、その上限を 0 件に保つ予算を設ける。

## 調査した事項

- [予算の一覧](../budgets.md)（1〜9 行目）には、「プルリクエストの CI」（指標「所要時間の第 95 百分位（秒）」、上限 `<= 300`）の 1 行だけが存在する。
- コミット `0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444` 時点で、`#[ignore]` を持つ Rust テストは [tests/jpx_conformance.rs L314-L316](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/tests/jpx_conformance.rs#L314-L316) の `adr0082_i3_i4_i6_conformance` の 1 件だけである。Deno テスト（`wasm/test.ts`、`wasm/paper_test.ts`、`wasm/relief_test.ts`、`wasm/book_test.ts`）に `ignore` を指定した項目は無い。
- [ci.yml L89-L179](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/.github/workflows/ci.yml#L89-L179) は、`rust (ubuntu-24.04)`、`rust (ubuntu-24.04-arm)`、`rust (macos-15)` の 3 ジョブで同じ `&rust-steps` を使い、`cargo test --locked` を実行する（L120）。続く `cargo test --locked --test jpx_conformance -- --ignored` のステップ（L156-L158）には `if: env.RUNNER_LABEL == 'ubuntu-24.04'` が付いており、`rust (ubuntu-24.04)` だけで実行される。
- `main` の実行 `50085437046` のジョブログを `gh api` で確認すると、次の出力が記録されていた。
  - `rust (ubuntu-24.04)`（ジョブ `154417253217`）、`rust (ubuntu-24.04-arm)`（ジョブ `154417253919`）、`rust (macos-15)`（ジョブ `154417253515`）のすべてで、`cargo test --locked` の出力に `test adr0082_i3_i4_i6_conformance ... ignored, needs the files of sh scripts/fetch-jpx-conformance.sh` と `test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out` が出る。さらに、通常の通過テストの中に、テスト名自体に `ignored` を含む `test font::cff::tests::the_width_is_read_and_ignored ... ok` が存在する。
  - `rust (ubuntu-24.04)` だけは後続の `Run cargo test --locked --test jpx_conformance -- --ignored` ステップで `test adr0082_i3_i4_i6_conformance ... ok` と `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out` を出力する。
  - `wasm`（ジョブ `154420804443`）では `deno test --allow-read --allow-env wasm/test.ts` の出力に `ok | 17 passed | 0 failed (1s)` が出る。ローカルの `deno 2.9.9` での実測では、`Deno.test` に `ignore: true` を付けるとサマリ行に `| 1 ignored` が加わり、`t.step` に `ignore: true` を付けるとサマリ行に `| 0 ignored (1 step)` が加わる。
- 文書だけの変更時（たとえば PR 実行 `50125803845`、`docs_only == 'true'`）は、`classify` と `adr` 以外の全ジョブ（`rust-*`、`translations-*`、`png`、`wasm`）の結論が `skipped` になる。コード変更時でも、`cargo clippy` 等の前段ステップが失敗した場合（たとえば PR 実行 `50144210776` の `rust (ubuntu-24.04)`）は `Run cargo test --locked` 以降のステップが `skipped` になり、テスト結果が出ない。
- [ci.yml L43-L86](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/.github/workflows/ci.yml#L43-L86) の `adr` ジョブは `docs/budgets.md` の変更時に [validate-ci-budget.sh](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/scripts/ci/validate-ci-budget.sh) を実行する。このスクリプトは `SHEM_CI_LATENCY_RECORDS` に一時ファイルの境界値 `{count: 20, p95: 300}` を渡し、ネットワークもトークンも使わずに `budget-check --measure-to` が全行を `R` で返すことを確かめる。
- [ci-budget.yml](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/.github/workflows/ci-budget.yml) は `workflow_run` で `CI` の完了時に起動し、`collect`（権限 `actions: read`、`contents: read`）が API から集めた JSON をアーティファクトとして `measure`（権限 `contents: read`）へ渡し、`measure` が `budget-check --measure-to` を実行し、`report`（権限 `issues: write`）が `budget-check --report-from` でラベル `budget-violation` の issue を更新する。

## 実装すること

### 予算の一覧への追加

[予算の一覧](../budgets.md) の表に、次の行を追加する。

```markdown
| テストのスキップ | 未実行のテスト数（件） | <= | 0 | `sh scripts/ci/ci-test-skips.sh count "$SHEM_CI_TEST_SKIPS"` | [ADR 0135 A1](adr/0135-budget-zero-skipped-tests.md#受けいれ条件) |
```

合わせて、[予算の一覧](../budgets.md) の本文に、計測対象が直近の完了したコード変更 PR CI 実行の 4 つのテストジョブ（`rust (ubuntu-24.04)`、`rust (ubuntu-24.04-arm)`、`rust (macos-15)`、`wasm`）であること、および結果の JSON のパスを `SHEM_CI_TEST_SKIPS` に渡すことを追記する。

### 計測対象と未実行テスト数の算出規則

計測対象とする試行は、完了した `pull_request` イベントの `CI` ワークフロー実行のうち、全体が `cancelled` でなく、かつ `docs_only == 'false'` である直近の 1 件とする。
ここで `docs_only == 'true'` の試行とは、`classify` ジョブが `success` であり、かつ非文書ジョブ群（`rust (ubuntu-24.04)`、`rust (ubuntu-24.04-arm)`、`rust (macos-15)`、`png`、`wasm`、`translations (ubuntu-24.04)`、`translations (macos-15)`）のすべてが `skipped` である試行を指し、計測対象から除外する。
コード変更試行のうち、必須テストジョブ（`rust (ubuntu-24.04)`、`rust (ubuntu-24.04-arm)`、`rust (macos-15)`、`wasm`）のすべてが起動したが、前段の静的検査（`fmt` または `clippy`）やビルドで失敗してテストサマリに到達していないジョブを含む場合は、さらに 1 つ前のコード変更試行へさかのぼって探索する。
ただし、必須テストジョブのいずれかの結論が `skipped` であるコード変更試行は、テスト未到達の失敗とは区別し、そのまま計測対象として選ぶ。

未実行のテスト数 `skipped` は、対象試行における次の 4 項目の合計（単位：件）とする。

1. **必須テストジョブの `skipped` 件数**：対象 4 ジョブのうち結論が `skipped` であるジョブ 1 つにつき `1` 件を加える。
2. **テストサマリ欠落の件数**：結論が `success` であるにもかかわらず、該当するテストサマリ行（Rust ジョブは `test result:` 行、Wasm ジョブは Deno テストの `ok |` または `FAILED |` 行）が 1 行も存在しない必須テストジョブ 1 つにつき `1` 件を加える。
3. **Rust テストの未実行数**：3 つの Rust ジョブのログから ANSI エスケープシーケンス、先頭の ISO 8601 タイムスタンプ、および `\r` を除いて解析し、通常ステップ（`##[group]` の実行コマンドが `--ignored` も `--include-ignored` も含まない実行）の `Running <target>`（行内の括弧内にある実行ファイルパスから末尾のハッシュサフィックスを除いた識別子、例 `unittests src/lib.rs` や `tests/jpx_conformance.rs`）または `Doc-tests <crate>` ごとに、`^test (.+) \.\.\. ignored(, .*)?$` に一致した `(ターゲット, テスト名)` のユニーク集合 `I` を集める。同じ 3 ジョブ内の `--ignored` または `--include-ignored` ステップ（`rust (ubuntu-24.04)` の `cargo test --locked --test jpx_conformance -- --ignored` を含む）で `^test (.+) \.\.\. ok$` に一致した `(ターゲット, テスト名)` の集合を `R` とし、差集合 `I \ R` の要素数を数える。各ジョブの `test result:` サマリ行の `ignored` 合計が、そのジョブで個別に一致した `... ignored` 行の件数より大きい場合は、その超過分も加える。
4. **Deno テストの未実行数**：`wasm` ジョブのログから ANSI エスケープシーケンス、先頭の ISO 8601 タイムスタンプ、および `\r` を除き、`^(ok|FAILED) \| .*$` に一致するサマリ行から `([0-9]+) ignored`、`([0-9]+) ignored \(([0-9]+) steps?\)`（括弧内のステップ数も合算）、および `([0-9]+) skipped` の合計を数える。

この定義により、`adr0082_i3_i4_i6_conformance` が `rust (ubuntu-24.04)`、`rust (ubuntu-24.04-arm)`、`rust (macos-15)` のすべてで通常ステップにおいて `ignored` になっても、同一試行内の `rust (ubuntu-24.04)` の `jpx_conformance -- --ignored` ステップで通過していれば `I \ R` は空（0 件）になる（[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) との整合）。
一方で、どのステップでも再実行・通過しない `#[ignore]` テストの追加、`#[cfg_attr]` で一部環境だけ無視されたテスト、`jpx_conformance -- --ignored` ステップの欠落または失敗、および通常通過テスト以外の `ignored` の残存は、1 件以上として検出される。

### 計測スクリプトと単体テスト

POSIX `sh`（`set -eu`）で `scripts/ci/ci-test-skips.sh` を追加し、`collect`、`evaluate`、`count`、`summary` の 4 つのサブコマンドを実装する。
`collect` は GitHub Actions API（`curl` を使い、環境変数 `GH_TOKEN` が設定されているときだけ Bearer 認証ヘッダを付ける）から直近の完了したコード変更 PR CI 実行と対象 4 ジョブのログを取得し、上記の算出規則で集計した JSON を標準出力に出す。
`evaluate` はテスト用の入力 JSON を受け取り、API を呼ばずに同じ算出規則で集計 JSON を標準出力に出す。
`count` は JSON ファイルの `.skipped` を検証し、0 以上の整数であるときだけその数を標準出力の最後の行に出して終了コード `0` で終わる。
引数がない、空文字列が渡された、ファイルが存在しない、JSON が不正である、または `.skipped` が 0 以上の整数でない場合は、標準出力に何も出さず、標準エラーに理由を書いて終了コード `1` で終わる。
`summary` は `$GITHUB_STEP_SUMMARY` 向けに、対象試行の ID、各必須テストジョブの状態と内訳、および `skipped` の合計を Markdown で出力する。

合わせて `scripts/ci/test-ci-test-skips.sh` を追加し、偽の `curl` と固定データを使ってネットワークに出ずに「不変条件」と「境界入力表」のすべてを検証する。
`ci.yml` の `rust (ubuntu-24.04)` ジョブ（`if: env.RUNNER_LABEL == 'ubuntu-24.04'`）に `sh scripts/ci/test-ci-test-skips.sh` を追加する。

### `validate-ci-budget.sh` と `ci-budget.yml` の更新

`scripts/ci/validate-ci-budget.sh` は、既存の一時ディレクトリに `jq -n '{skipped: 0}' > "$tmp/skips.json"` を作成し、`SHEM_CI_TEST_SKIPS="$tmp/skips.json"` を追加して `sh "$budget_check" --measure-to "$tmp/result" docs/budgets.md` を実行するように更新する。
また、出力ファイル `$tmp/result` においてエラー行（`E`）が 0 件で、かつ `R` 行が `docs/budgets.md` の全予算（2 件）分そろっていることを検証する。

`.github/workflows/ci-budget.yml` は次のように更新する。

- `collect` ジョブ：既存の `ci-latency.sh collect` に加えて `sh scripts/ci/ci-test-skips.sh collect "$GITHUB_REPOSITORY" > "$RUNNER_TEMP/ci-test-skips.json"` を実行し、`$RUNNER_TEMP/ci-test-skips.json` を `measure` ジョブへアーティファクト（`ci-test-skips`）として渡す。ジョブの権限（`actions: read`、`contents: read`）および `persist-credentials: false` は維持する。
- `measure` ジョブ：`ci-test-skips` アーティファクトをダウンロードし、`SHEM_CI_TEST_SKIPS: ${{ runner.temp }}/ci-test-skips.json` を環境変数に設定したうえで、`sh scripts/ci/ci-test-skips.sh summary "$SHEM_CI_TEST_SKIPS" >> "$GITHUB_STEP_SUMMARY"` を出力し、既存の実行条件（`jq -e '.count == 20'`）の下で `sh .budget-tools/bin/budget-check --measure-to "$RUNNER_TEMP/ci-latency-budget"` を実行する。これにより、`budget-check` が「プルリクエストの CI」と「テストのスキップ」の両予算を同じ結果ファイルへ計測する。
- `report` ジョブ：変更なしで結果ファイルから `budget-check --report-from` を実行し、テストのスキップが 1 件以上になった場合はラベル `budget-violation`、題 `予算違反: テストのスキップ (docs/budgets.md)` の issue を立てる。

### 仕様書の更新

[仕様書](../specifications.md) の「CI の実行と時間予算」の節に、テストのスキップを 0 件に保つ予算の仕様（対象、算出規則、`ci-budget.yml` による計測、`budget-violation` issue での追跡）を追記し、この ADR へのリンクを付ける。

## 実装しないこと

- `tests/jpx_conformance.rs` の `#[ignore]` を外すこと、および `rust (ubuntu-24.04-arm)` や `rust (macos-15)` で JPEG 2000 適合試験の 52 MB の外部ファイルを取得・実行すること（[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) の設計を保つ）。
- `ci-budget.yml` や `validate-ci-budget.sh` の中で `cargo test` や `deno test` を再実行すること（文書だけの変更の高速経路と、計測ジョブで PR のコードを実行しない隔離境界を保つため）。
- `docs/budgets.md` の計測コマンドからトークン付きで API を呼ぶこと、または `budget-violation` issue を自動で閉じること。
- `ci-budget.yml` をマージの必須チェックに加えること。

## 型とデータ構造

`collect` と `evaluate` が出力し、`count` と `summary` が読む集計 JSON（`$RUNNER_TEMP/ci-test-skips.json`）の構造は次のとおりとする。

```json
{
  "skipped": 0,
  "run_id": 50085437046,
  "created_at": "2026-12-17T15:13:21Z",
  "rust_ignored": 1,
  "rust_reexecuted": 1,
  "rust_unexecuted": 0,
  "deno_ignored": 0,
  "skipped_jobs": [],
  "missing_summary_jobs": [],
  "jobs": [
    {
      "name": "rust (ubuntu-24.04)",
      "conclusion": "success",
      "ignored": 1,
      "reexecuted": 1,
      "deno_ignored": 0,
      "summary_lines": 9
    }
  ]
}
```

`count` が必須とする最小の構造は `{"skipped": <0 以上の整数>}` であり、`validate-ci-budget.sh` が渡す最小の境界値 `{"skipped": 0}` も同じ型として扱う。

- `skipped`: `number`（0 以上の整数。未実行テスト数と必須テストジョブのスキップ・サマリ欠落数の合計）。
- `run_id`: `number`（集計対象にした `CI` ワークフロー実行の ID）。
- `created_at`: `string`（対象実行の作成時刻、ISO 8601 UTC）。
- `rust_ignored`: `number`（通常ステップのユニークな `(ターゲット, テスト名)` の件数およびサマリ超過分の合計）。
- `rust_reexecuted`: `number`（`--ignored` または `--include-ignored` ステップで通過し、`I` に含まれた件数）。
- `rust_unexecuted`: `number`（`I \ R` の件数およびサマリ超過分の合計）。
- `deno_ignored`: `number`（`wasm` ジョブの Deno テストおよびステップの `ignored` / `skipped` 合計）。
- `skipped_jobs`: `string[]`（`docs_only == 'false'` なのに結論が `skipped` だった必須テストジョブ名の一覧）。
- `missing_summary_jobs`: `string[]`（結論が `success` なのにテストサマリ行が 0 行だった必須テストジョブ名の一覧）。

## CLI の呼び出しとヘルプ

`scripts/ci/ci-test-skips.sh` の呼び出し構文は次のとおりとする。

```sh
sh scripts/ci/ci-test-skips.sh collect <owner/repo>
sh scripts/ci/ci-test-skips.sh evaluate <input.json>
sh scripts/ci/ci-test-skips.sh count <skips.json>
sh scripts/ci/ci-test-skips.sh summary <skips.json>
sh scripts/ci/ci-test-skips.sh --help
```

実行例は次のとおりとする。

```sh
$ SHEM_CI_TEST_SKIPS="$RUNNER_TEMP/ci-test-skips.json"
$ sh scripts/ci/ci-test-skips.sh collect tett23/shem > "$SHEM_CI_TEST_SKIPS"
$ sh scripts/ci/ci-test-skips.sh count "$SHEM_CI_TEST_SKIPS"
0
```

`--help`（または `-h`）を渡したとき、あるいは不正なサブコマンド・引数不足のときは、次の文面を出力する（`--help` と `-h` は標準出力に終了コード `0`、不正な呼び出しは標準エラーに終了コード `2`）。

```text
Usage: scripts/ci/ci-test-skips.sh {collect OWNER/REPOSITORY|evaluate FILE|count FILE|summary FILE}
```

## 不変条件

- `I1`: `collect` と `evaluate` は、対象 4 ジョブのすべてが実行され、通常 `cargo test` で `ignored` になったテストがすべて同一試行内の `--ignored` または `--include-ignored` ステップで通過し、かつ Deno テストの `ignored` および `skipped` が 0 件のときに、`skipped` を `0` として出力する。
- `I2`: `collect` と `evaluate` は、どの `--ignored` または `--include-ignored` ステップでも通過しない Rust の `ignored` テスト、Deno の `ignored` または `skipped`（サブステップを含む）、およびコード変更試行における必須テストジョブの `skipped` または `success` 時のテストサマリ欠落をそれぞれ 1 件以上として加算し、テスト名自体に `ignored` を含む通過テストを加算しない。
- `I3`: `count` は、渡された JSON ファイルの `.skipped` が 0 以上の整数であるときだけその数を標準出力の最後の行に出して終了コード `0` で終わり、引数の欠如、空文字列、ファイル不在、不正な JSON、または `.skipped` が 0 以上の整数でないときは標準出力に何も出さず非 `0` で終わる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 4 ジョブがすべて実行・成功し、Rust の `ignored` が 0 件かつ Deno の `ignored` が 0 件で、通過テスト名に `the_width_is_read_and_ignored` を含む | `skipped` が `0` で、`count` が `0` を出力して終了コード `0` | `I1, I2, I3` |
| 3 つの Rust ジョブすべてで `tests/jpx_conformance.rs` の `adr0082_i3_i4_i6_conformance` が `ignored` になり、`rust (ubuntu-24.04)` の `-- --ignored` ステップで `ok` になる | `skipped` が `0`（`rust_reexecuted` が `1`） | `I1, I2` |
| 任意の Rust ジョブで新しい `#[ignore]` テストが `ignored` になり、どのジョブの `--ignored` ステップでも通過しない | `skipped` が `1` | `I2` |
| `wasm` ジョブの Deno テストサマリが `1 ignored`、またはステップサマリが `0 ignored (1 step)` になる | `skipped` が `1` | `I2` |
| 直近の `docs_only == 'true'` 実行を除外して選んだ `docs_only == 'false'` 試行で、必須テストジョブの一つ（例：`wasm`）の結論が `skipped` になる | `skipped` が `1` 以上 | `I2` |
| `validate-ci-budget.sh` の最小境界値 `{"skipped": 0}` を `count` に渡す | `0` を出力して終了コード `0` | `I3` |
| 存在しないファイル、空文字列、不正な JSON、`{}`、`{"skipped": -1}`、`{"skipped": 1.5}`、`{"skipped": "0"}` を `count` に渡す | 標準出力が空で、終了コード `1` | `I3` |

## 受けいれ条件

- `A1`: [予算の一覧](../budgets.md) に記載した計測コマンド `sh scripts/ci/ci-test-skips.sh count "$SHEM_CI_TEST_SKIPS"` が `0` 以下（`0`）を返し、`ci-budget.yml` の `bin/budget-check --measure-to` と `--report-from` の連携によって、違反発生時にラベル `budget-violation` の issue が作成および更新される（自動で確かめる条件であり、[dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md) に従って実装のマージを待たずに採択し、違反時は issue で追う）。
- `A2`: `sh scripts/ci/validate-ci-budget.sh`（`budget-check --measure-to` 経由）と `sh scripts/ci/test-ci-test-skips.sh` のすべてのテストが失敗なく合格する。

## テスト設計

- `I1`、`I2`、`I3`、`A2`：`scripts/ci/test-ci-test-skips.sh` に次のシェルの関数としてテストを実装し、偽の `curl` で GitHub Actions API 応答とジョブログを返してネットワークなしで確かめる。
  - `adr0135_i1_zero_skips_and_jpx_conformance_reexecuted`：境界入力表の 1 行目（skip 0 件、名前に `ignored` を含む通過テスト）と 2 行目（3 環境での `jpx_conformance` の `ignored` と `rust (ubuntu-24.04)` での `-- --ignored` 通過）を渡し、`skipped == 0` となることを確かめる。
  - `adr0135_i2_detects_unexecuted_rust_deno_and_skipped_jobs`：未再実行の Rust `#[ignore]` 1 件、`jpx_conformance -- --ignored` の未実行と失敗、Deno の `1 ignored` と `0 ignored (1 step)`、直近の `docs_only == 'true'` 実行を飛ばしたうえで `docs_only == 'false'` 試行における必須テストジョブの `skipped`、および `success` ジョブのテストサマリ欠落が、すべて 1 件以上として計上されることを確かめる。
  - `adr0135_i3_count_validates_json_and_errors_on_invalid_input`：境界値 `{"skipped": 0}` と `collect` 出力で `0` を返し、欠損ファイル、空文字列、不正 JSON、`{}`、負数、小数、文字列で標準出力が空かつ終了コード `1` となることを確かめる。
  - `adr0135_a2_validate_budget_offline`：`scripts/ci/validate-ci-budget.sh` を呼ぶテスト（および `ci.yml` の `adr` ジョブ）で、ネットワークとトークンなしに [予算の一覧](../budgets.md) の両予算（CI 時間とテストのスキップ）が `R` 行として計測されることを確かめる。
- `A1`：実装プルリクエストにおいて、`sh .budget-tools/bin/budget-check --measure-to` の出力と `sh .budget-tools/bin/budget-check --report-from ... --dry-run` の出力（通常 0 件、および疑似的に `skipped: 1` を与えたときに `予算違反: テストのスキップ (docs/budgets.md)` の issue 作成コマンドが出ること）を手元で確かめて PR に記録し、マージ後は `ci-budget.yml` の継続実行に委ねる。

## トレードオフ

- 完了済み CI のログを集計する方式は、計測ジョブで `cargo test` や `deno test` を再実行せずに済み、`docs-ci` の決まりと PR コードを実行しない隔離境界を保てる。そのかわり、違反が検出されて issue が立つのは PR の CI 完了後の非同期タイミングになる。
- Rust の `#[ignore]` テストを 3 環境の同一試行内で合算して `--ignored` 実行分を差し引くため、[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) の Linux x86-64 限定の適合試験を違反にせず運用できる。そのかわり、将来ある環境固有のテストだけを特定ジョブで再実行し別ジョブでは無視する構成を増やす場合は、ターゲットとテスト名が環境間で衝突しないよう命名するか、全対象環境で `--ignored` を実行する変更が要る。
- 解析処理が `cargo test` と `deno test` のテキスト出力形式に依存するため、ツールチェーン更新でサマリ書式が変わった場合は、サマリ欠落検出によって異常を検知したうえで `ci-test-skips.sh` のパーサを更新する必要がある。

## 参考文献

- [予算の一覧](../budgets.md)
- [仕様書](../specifications.md)
- [ADR 0056](0056-budget-ci-latency.md)
- [ADR 0059](0059-measure-the-ci-budget-after-its-implementation.md)
- [ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md)
- [ADR 0114](0114-report-scheduled-fuzz-failures-in-issues.md)
- [dotfiles ADR 0128](https://github.com/tett23/dotfiles/blob/master/docs/adr/0128-budget-check-in-ci.md)
- [dotfiles ADR 0132](https://github.com/tett23/dotfiles/blob/master/docs/adr/0132-budget-check-separate-measure-and-report.md)
- [dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md)
- GitHub Docs, REST API endpoints for workflow jobs (Download job logs) https://docs.github.com/en/rest/actions/workflow-jobs#download-job-logs-for-a-workflow-run
