# shem への貢献

[English](CONTRIBUTING.md)

この文書は [CONTRIBUTING.md](CONTRIBUTING.md)（英語）の機械翻訳である。
英語版を正とし、内容が食い違うときは英語版に従う。

## 開発環境

`rust-toolchain.toml` の版の Rust のツールチェーンを使う。リポジトリの中では rustup がその版を選び、`rustup toolchain install` でインストールできる。
[adr-guard](https://github.com/tett23/adr-guard) の v0.13.1 以降をインストールし、クローンしたら git の hook を有効にする。
この設定はリポジトリに保存されないため、クローンのたびに実行する。

```sh
cargo install --git https://github.com/tett23/adr-guard --tag v0.13.1
git config core.hooksPath .githooks
```

CI は、Linux（x86-64 と aarch64）と macOS（aarch64）で次の検査を実行する。

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

JPEG 2000 の適合のテストは、復号器を ISO/IEC 15444-4 の適合の試験の符号の流れと比べる（[ADR 0082](docs/adr/0082-download-jpeg-2000-conformance-codestreams.md)）。
そのファイルはリポジトリに置かない。取得した `COPYRIGHT` が述べるとおり、その条件は JPEG 2000 の規格のほかの用途に権利を与えないためである。
スクリプトがファイル（約 52 MB）を `tests/fixtures/jpx/conformance/` に取得して SHA-256 を確かめる。このテストは通常の `cargo test` では走らない。
CI は、Linux（x86-64）でこれを走らせる。

```sh
sh scripts/fetch-jpx-conformance.sh
cargo test --locked --test jpx_conformance -- --ignored
```

## 変更の流れ

1. ADR を書き、レビューを受ける。レビューの前に ADR をコミットしない。
2. ADR のテスト設計にあるテストを書き、失敗することを確かめる。
3. 変更を実装し、テストを通す。
4. 同じプルリクエストで docs/specifications.md と README を更新する。
5. ブランチを push し、プルリクエストを作る。
6. CI が通ったら、マージコミット（`--no-ff`）で `main` にマージする。

誤字の修正や、仕様を変えない文書の修正には ADR は要らない。

## 範囲

v0.1 は、今の Golem が書く PDF の部分集合だけを読む。
v1 では、汎用の PDF のラスタライザを目指す。
範囲を広げる変更は、Golem に追従するためのものでも、v1 に向かうためのものでも、ADR から始める。
各版の計画は [docs/roadmap.md](docs/roadmap.md) にある。

## ADR

- ADR は `docs/adr/` に置き、`0001-scope-and-determinism.md` のように、連番と、読んでわかる kebab-case の名前を付ける。
- ADR は、ステータスの行 `Status: <トークン>` をちょうど一つ持つ。トークンは `proposed`、`accepted`、`accepted-pending`、`superseded-pending`、`rejected`、`discarded`、`deprecated`、または変更の JSON 配列を伴う `superseded [<変更>]` である（[ADR 0032](docs/adr/0032-update-adr-guard-to-v0.13.1.md)）。
- 新しい ADR は `Status: proposed` でコミットし、後のコミットでステータスを `accepted` か `accepted-pending` に変えて採択する。adr-guard が pre-commit の hook と CI でステータスの遷移を検査する。
- コミットした ADR は、ステータスの行とリンクを除いて変えない。adr-guard が pre-commit の hook と CI でこれを強制する。決定を変えるときは、古い ADR を置き換える新しい ADR を書く。
- 新しい ADR が古い ADR の一部を置き換えるときは、古い ADR のステータスを `superseded [{"part":"<部分>","by":["docs/adr/<新しい ADR>.md"]}]` にする。ADR の全体を置き換えるときは、部分を `null` にする。`adr-guard trace` がこの変更をたどる。
- 二つの ADR が同じ番号を持つことはない。CI が adr-guard でこれを検査する（[ADR 0017](docs/adr/0017-update-adr-guard-to-v0.10.0.md)）。
- ADR を破棄するときは、ステータスを `discarded` にし、理由を docs/specifications.md に書く。
- ADR からソースコードを参照するときは、コミットのハッシュを含む GitHub の URL で書く。`main` は rebase しないので、その URL は変わらない。
- ADR は、決定に使った文献を末尾に挙げる。
- ADR や文書を書いたら、`adr-guard links --fix` で ADR の参照にリンクを付ける。

## 言語

- コミットメッセージ、リリースノート、CHANGELOG は英語で書く。
- ADR と docs/specifications.md は日本語で書く。
- README.md と CONTRIBUTING.md は英語で書き、英語版を正とする。README.ja.md と CONTRIBUTING.ja.md はその機械翻訳である。英語版を変えるコミットは、同じコミットで翻訳も更新する。
- commit-msg の hook と CI がこれを検査する（[ADR 0008](docs/adr/0008-english-canonical-readme-and-contributing.md)）。リンクの修正など、訳に影響しない変更では、コミットメッセージの最後の段落に `Translation-Unchanged: <理由>` のトレーラーを付ける。

## コード

- Rust では関数型のスタイルを優先する。
- ライセンスに問題がなく、ここで書けるものは、依存に加えない。ここで書き、本家と同じくらい厚いテストを付ける。
- どの機械でも同じ出力になるよう、描画には整数と固定小数点の演算だけを使う。入力から画素までの経路で浮動小数点数を使わない。
- flaky なテストを、通るまで再実行しない。原因を見つけて直す。

## fuzzing

fuzz のターゲットは `tests/fuzz/targets.rs` の関数で、`fuzz/` の crate がビルドする（[ADR 0081](docs/adr/0081-coverage-guided-fuzzing.md)）。
定期のワークフローが毎日走らせる。プルリクエストでは走らせない。
手元でターゲットを走らせるには、cargo-fuzz 0.13.2 を入れ、リポジトリのルートで `rust-toolchain.toml` のツールチェーンを使って走らせる。
ターゲットは `render`、`inflate`、`ccitt`、`jbig2`、`jpeg`、`jpx`、`content`、`image` である。

```sh
cargo install --locked cargo-fuzz@0.13.2
cargo fuzz build -O -a -s none
sh scripts/ci/fuzz-seeds.sh jpx /tmp/seeds/jpx
cargo fuzz run -O -a -s none jpx fuzz/corpus/jpx /tmp/seeds/jpx -- \
  -max_total_time=60 -timeout=10 -rss_limit_mb=2048 -max_len=2097152
```

ターゲットが入力を見つけると、libFuzzer はそれを `fuzz/artifacts/<ターゲット>/` に書く。定期のワークフローは、そのディレクトリを成果物として上げる。
見つけた入力を退行のテストに加えるには、次のようにする。

1. `cargo fuzz run -O -a -s none <ターゲット> <入力>` で再現する。
2. 入力を `tests/fixtures/fuzz/<ターゲット>/` に置き、`cargo test --test fuzz_regressions` が失敗することを確かめる。
3. 直す。パニックを、仕様がすでに定めるエラーに変えるだけの修正は [ADR 0081](docs/adr/0081-coverage-guided-fuzzing.md) の下で行う。新しい上限や振る舞いの変更は、新しい ADR から始める。
4. まだ直さないときは、代わりに入力を `tests/fixtures/fuzz-pending/<ターゲット>/` に置く。どのテストもそこを読まない。そのパスを書いた項目を docs/roadmap.md に足す。

## Git

- `main` を rebase しない。ブランチは、マージするまでは rebase してよい。
- `--no-ff` でマージする。
- `v` で始まるタグはリリースである。`v0.1.0-rc1` のようなタグはプレリリースである。
- リリースノートは GitHub の Releases に書き、Added、Changed、Removed、Fixed に分ける。各変更にはプルリクエストと ADR を添え、ADR には絶対リンクを使う。
