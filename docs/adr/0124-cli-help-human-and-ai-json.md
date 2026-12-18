# ADR 0124: `shem help` コマンドによる人間向けと AI 向けの構造化 JSON ヘルプ出力および引数なし起動時の案内

Status: accepted-pending

## 文脈

現状の `shem` CLI（[src/cli.rs](../../src/cli.rs)）は、`--help` と `-h` による人間向けテキストのみを提供しており、独立した `help` サブコマンドを持たない。
そのため、AI エージェントや自動化スクリプトが各サブコマンドの階層、位置引数、オプション、および使用例を機械可読な形式で取得できない。

さらに、引数なしで `shem` を起動すると `shem: no command` として終了コード `64` で失敗する。
そこで本 ADR では、`shem help [<SUBCOMMAND>...] [--human | --ai]` を追加し、あわせて引数なし起動時に人間向けヘルプと末尾の `AI Help:` 案内を終了コード `0` で出力する仕様を定める。

## 調査した事項

`.worktrees/proposal-adrs` のコードベースを調査し、以下の事実を確認した。

- [Cargo.toml](../../Cargo.toml#L10) の `[dependencies]` は空であり、`shem` は外部クレートに依存しない構成を採っている。
- [src/cli.rs](../../src/cli.rs#L17-L22) および [src/cli.rs](../../src/cli.rs#L543-L593) の `run` 関数は、`render`、`diff`、`text`、`cover-preview`、`rip`、`rip-check` の 6 つのサブコマンドを分岐している。`Some("--help" | "-h") if args.len() == 1`（L553-L556）では `HELP` を標準出力へ出して終了コード `0` を返すが、`help` サブコマンドは存在しないため `Some(other)`（L590）に入り `unknown command help` で終了コード `64` になる。
- [src/cli.rs](../../src/cli.rs#L591) では、引数なし（`None`）のときに `usage(err, "no command")` を呼び、標準エラー出力へ usage を出して終了コード `64` で終了する。
- [src/cli/cover_preview.rs](../../src/cli/cover_preview.rs#L92)、[src/cli/rip.rs](../../src/cli/rip.rs#L62)、[src/text/cli.rs](../../src/text/cli.rs#L75)、[src/rip_input/check/cli.rs](../../src/rip_input/check/cli.rs#L84) では各サブコマンド個別の `--help` と `-h` を処理しているが、`render` と `diff` の個別 `--help` 処理は `src/cli.rs` に独立分岐としては存在しない。
- [src/json.rs](../../src/json.rs#L6-L297) には外部依存なしの `Value` 型、`Object`（`BTreeMap<String, Value>`）、および JSON 直列化関数 `json::write` が既に実装されている。
- [tests/cli_and_pdf/cli.rs](../../tests/cli_and_pdf/cli.rs#L255-L278) の `usage_errors` テストは、L271 に `vec![]`（引数なし）を含めて終了コード `64` と標準エラー出力の `"usage"` を期待している。また、[tests/cli_and_pdf/cli.rs](../../tests/cli_and_pdf/cli.rs#L967-L988) の `version_and_help` は `shem --help` と `shem -h` の一致および終了コード `0` を検証している。

## 実装すること

### 1. 独立した `help` サブコマンドの追加

[src/cli.rs](../../src/cli.rs) の `run` 関数に `Some("help")` 分岐を追加し、`shem help [<SUBCOMMAND>...] [--human | --ai]` を解釈する。
`--human` と `--ai` は任意の位置で受け付けるが同時指定は排他エラーとし、どちらも指定しない場合は `--human` として扱う。

既存の `shem --help` と `shem -h`、および各サブコマンドの `--help` と `-h` は後方互換のため維持する。

### 2. 引数なし起動時の人間向けヘルプと `AI Help:` 案内

引数なし（`args.is_empty()`）で起動した場合、従来の `usage(err, "no command")`（終了コード `64`）を廃止し、ルート人間向けヘルプを標準出力へ出して終了コード `0` で終了する。
ルート `help`（引数なし、`shem help`、`shem help --human`）の人間向けヘルプには、サブコマンド一覧として各サブコマンド名と概要（既存の 6 コマンドと `help` 自身を含む全 7 コマンド）を含める。
なお、`shem` にはネストしたサブコマンド階層が存在しないため、サブコマンド一覧を持つ親コマンドはルート `shem` のみである。

ルートの人間向けヘルプ（`HELP` 定数）の末尾には `AI Help:` 節を設け、`shem help [<SUBCOMMAND>...] --ai` の利用方法を案内する。
これにより、引数なし起動時、`shem --help`、`shem -h`、`shem help`、`shem help --human` のすべてで統一された案内が出力される。

### 3. サブコマンド解決と `--ai` 構造化 JSON 出力

`shem` の既存 6 サブコマンド（`render`、`diff`、`text`、`cover-preview`、`rip`、`rip-check`）および `help` 自身を含む全 7 サブコマンドについて、人間向けヘルプ文面と `HelpAiDocument` 相当の構造化メタデータを定義する。
`shem help <SUBCOMMAND> [--human | --ai]` は 1 階層のサブコマンドを解決し、存在しないサブコマンド名や 2 段目以降の余分な引数が指定された場合は標準出力を空のまま標準エラー出力へエラーを出力して終了コード `64` で終了する。

`--ai` 指定時は、外部依存を追加せず既存の [src/json.rs](../../src/json.rs)（`Value`、`Object`、`json::write`）を用いて、`schema_version`（`"1"`）、`command`、`path`、`about`、`usage`、`args`、`options`、`subcommands`、`examples` を含む単一 JSON オブジェクトを標準出力へ出力し、終了コード `0` で終了する。
ルート `shem help --ai` の `subcommands` 配列には、`help` 自身を含む全 7 サブコマンドの `name` と `about` を含める。

### 4. 既存テストの更新

引数なしエラーを前提としている [tests/cli_and_pdf/cli.rs](../../tests/cli_and_pdf/cli.rs#L271) の `usage_errors` から `vec![]` を取り除き、引数なし起動が終了コード `0` で人間向けヘルプと `AI Help:` 案内を返すことを検証するテストへ置き換える。

## 実装しないこと

- `help` 以外の通常サブコマンドへの `--ai` フラグ追加（`text --format json` 等の既存仕様は変更しない）。
- `serde` や `serde_json` などの外部クレート追加。
- 外部配布用の独立した JSON Schema ファイルの生成。

## 型とデータ構造

[src/cli.rs](../../src/cli.rs)（または新設する `src/cli/help.rs`）に追加するヘルプ仕様メタデータ型を以下に示す。
JSON 出力時はこれらの型から [src/json.rs](../../src/json.rs) の `Value::Object` を組み立てて直列化する。

```rust
enum HelpFormat {
    Human,
    Ai,
}

struct HelpAiArg {
    name: &'static str,
    value_name: Option<&'static str>,
    required: bool,
    multiple: bool,
    help: Option<&'static str>,
    possible_values: &'static [&'static str],
}

struct HelpAiOption {
    long: Option<&'static str>,
    short: Option<&'static str>,
    value_name: Option<&'static str>,
    required: bool,
    takes_value: bool,
    help: Option<&'static str>,
    possible_values: &'static [&'static str],
    env: Option<&'static str>,
}

struct HelpAiSubcommand {
    name: &'static str,
    about: Option<&'static str>,
}

struct HelpAiDocument {
    schema_version: &'static str,
    command: &'static str,
    path: Vec<&'static str>,
    about: Option<&'static str>,
    usage: &'static str,
    args: Vec<HelpAiArg>,
    options: Vec<HelpAiOption>,
    subcommands: Vec<HelpAiSubcommand>,
    examples: Vec<&'static str>,
}
```

## CLI の呼び出しとヘルプ

呼び出し構文は `shem help [<SUBCOMMAND>...] [--human | --ai]` とする。
主な実行例は以下のとおりである。

- `shem`（引数なし: ルートの人間向けヘルプと `AI Help:` 案内）
- `shem help` / `shem help --human`（ルートの人間向けヘルプ）
- `shem help --ai`（ルートの構造化 JSON ヘルプ）
- `shem help render --ai`（`render` サブコマンドの構造化 JSON ヘルプ）
- `shem help cover-preview --ai`（`cover-preview` サブコマンドの構造化 JSON ヘルプ）

引数なし起動時、`shem help`、および `shem help --human` で出力するサブコマンド一覧と `AI Help:` 節を含む人間向けルートヘルプの出力イメージ（抜粋）を以下に示す。

```text
shem: renders the pages of a PDF to PNG or PPM images, with the same bytes on every machine.

commands:
  render         Render each page of a PDF to PNG or PPM images
  diff           Compare images written by shem and write a diff image
  text           Extract text from a PDF
  cover-preview  Render a cover finishing preview image
  rip            Prepare plates and job output for RIP
  rip-check      Verify RIP plan against plates and job
  help           Show human-readable or AI-structured help

usage:
  shem render [--dpi <N>] [--format png|ppm] ...
  ...

Exit status of diff:
  0   no difference
  1   differences
  2   an image cannot be read or the output failed
  64  the command line is wrong

AI Help:
  shem help [<SUBCOMMAND>...] --ai    Output structured JSON help for AI agents
```

`shem help render --ai` の標準出力 JSON イメージを以下に示す。

```json
{
  "schema_version": "1",
  "command": "render",
  "path": ["shem", "render"],
  "about": "Render each page of a PDF to PNG or PPM images",
  "usage": "shem render [OPTIONS] <input.pdf> <output directory>",
  "args": [
    {
      "name": "input.pdf",
      "value_name": "INPUT.pdf",
      "required": true,
      "multiple": false,
      "help": "Input PDF file",
      "possible_values": []
    }
  ],
  "options": [
    {
      "long": "dpi",
      "short": null,
      "value_name": "N",
      "required": false,
      "takes_value": true,
      "help": "Resolution from 1 to 1200 (default 150)",
      "possible_values": [],
      "env": null
    }
  ],
  "subcommands": [],
  "examples": [
    "shem render --dpi 150 input.pdf out/"
  ]
}
```

## 不変条件

- `I1`: `shem help` は `--human` と `--ai` の同時指定を排他エラー（標準出力は空、標準エラー出力へエラー、終了コード `64`）として拒否し、どちらも指定しない場合は `--human` 指定時と同一の人間向けヘルプを標準出力へ出力して終了コード `0` で終了する。
- `I2`: `shem help [<SUBCOMMAND>...] --ai` は、ルートまたは存在するサブコマンドに対して `schema_version`、`command`、`path`、`about`、`usage`、`args`、`options`、`subcommands`、`examples` を含む単一の有効な JSON オブジェクトのみを標準出力へ出力して終了コード `0` で終了する。
  ルートまたはサブコマンドを持つ親コマンドにおいて、`subcommands` 配列には `help` 自身を含む配下の全サブコマンド（各サブコマンドの `name` と `about`）を含める。
- `I3`: `shem help <SUBCOMMAND>...` に存在しないサブコマンド名または余分な位置引数が含まれる場合、`--human` と `--ai` のいずれを指定しても標準出力を空とし、標準エラー出力へエラーを出して終了コード `64` で終了する。
- `I4`: ルート `help`（引数なしの `shem`、`shem help`、`shem help --human`）およびサブコマンドを持つ親コマンドの人間向けヘルプ出力は、各サブコマンド名と概要からなるサブコマンド一覧（`help` 自身を含む）と末尾の `AI Help:` 案内を標準出力へ出力し、終了コード `0` で終了する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `shem`（引数なし） | サブコマンド一覧と末尾の `AI Help:` 節を含むルートの人間向けヘルプを標準出力へ出し、終了コード `0` | `I4` |
| `shem help`（フラグなし） | `shem help --human` と同一の人間向けヘルプを標準出力へ出し、終了コード `0` | `I1` |
| `shem help --human --ai` | 排他エラーとなり、標準出力は空、標準エラー出力へエラー、終了コード `64` | `I1` |
| `shem help --ai` | `path: ["shem"]` かつ `subcommands` に `help` 自身を含む全 7 コマンドを含む有効な JSON を出力し、終了コード `0` | `I2` |
| `shem help render --ai` | `path: ["shem", "render"]` かつ `args`、`options`、`examples` を含む有効な JSON を出力し、終了コード `0` | `I2` |
| `shem help unknown --ai` | 標準出力は空、標準エラー出力へエラーを出力し、終了コード `64` | `I3` |
| `shem help render extra --ai` | 2 段目が存在しないため標準出力は空、標準エラー出力へエラーを出力し、終了コード `64` | `I3` |

## 受けいれ条件

- `A1`: `cargo test --test cli_and_pdf` で、`shem` 引数なし起動の `AI Help:` 案内、`shem help` の `--human` 既定動作、`--human --ai` 排他、`--ai` 構造化 JSON 出力、全 6 サブコマンド解決、不明サブコマンド時の終了コード `64` を検証する結合テストがすべてパスする。
- `A2`: `tests/cli_and_pdf/cli.rs` の `usage_errors` から `vec![]` を更新した上で、`version_and_help` を含む既存の CLI テストがすべてパスする。

## テスト設計

- `adr0124_i1_help_defaults_to_human_and_rejects_conflicting_flags`: `shem help` と `shem help --human` の出力一致、および `shem help --human --ai` が標準出力空、標準エラー出力非空、終了コード `64` になることを検証する。
- `adr0124_i2_help_ai_outputs_valid_json_for_root_and_subcommands`: `shem help --ai` および `help` を含む全 7 サブコマンドの `shem help <cmd> --ai` の出力を `shem::json::parse`（またはテスト内の JSON 検証）で検査し、`schema_version == "1"`、`command`、`path`、`about`、`usage`、`args`、`options`、`subcommands`、`examples` が含まれることを検証する。
- `adr0124_i3_help_unknown_or_extra_subcommand_fails_with_nonzero_exit`: `shem help unknown --ai` と `shem help render extra --ai` が標準出力空、標準エラー出力非空、終了コード `64` になることを検証する。
- `adr0124_i4_no_args_prints_human_help_with_ai_guidance`: 引数なしの `shem` 起動が終了コード `0` で人間向けヘルプを返し、サブコマンド一覧（`help` を含む全 7 コマンド）、`AI Help:` 節、および `shem help [<SUBCOMMAND>...] --ai` の案内を含むことを検証する。

## トレードオフ

ゼロ依存の方針を保ったまま `HelpAiDocument` を出力するため、既存の [src/json.rs](../../src/json.rs) を利用して JSON オブジェクトを構築する。
`serde_json` を使う場合と比べて手書きのフィールド変換コードが数十行増えるが、`Cargo.toml` のゼロ外部依存とビルド速度を維持できる。

また、各サブコマンドのオプション定義を構造化メタデータとして持つため、既存の `HELP` 文字列を変更した際の追従が必要になるが、ユニットテストで各サブコマンドの主要オプションが `HELP` と JSON メタデータの両方に含まれることを検証できる。

## 参考文献

- [voxid ADR 0055](https://github.com/tett23/voxid/blob/main/docs/adr/0055-cli-help-human-and-ai-json.md): `voxid help` コマンドによる人間向けと AI 向けの構造化 JSON ヘルプ出力
