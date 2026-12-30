# ADR 0148: リリースに、組み込んだフォントとライブラリのライセンス文書を入れる

Status: accepted-pending

## 文脈

shem の実行ファイルと `shem.wasm` には、代替用のフォントが組み込まれている（[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)、[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md)）。
フォントのライセンスは SIL Open Font License 1.1（OFL）で、複製のそれぞれに著作権表示とライセンスを含めるよう求めている。
文書はリポジトリにあるが、リリースには入っていない。

Aleph は、リリースのアーカイブから実行ファイルとライセンス文書を取り出して同梱する。
アーカイブに文書が無ければ、Aleph の利用者にも届かない。

## 調査した事項

main のコミット [a59c2b1](https://github.com/tett23/shem/tree/a59c2b1) と、公開済みの v0.1.0-rc13 で確かめた（2026-12-30）。

[リリースのワークフロー](https://github.com/tett23/shem/blob/a59c2b1/.github/workflows/release.yml#L89-L105)がアーカイブに入れるのは、`shem`、`LICENSE`、`LICENSE-Adobe-CMaps.md`、`LICENSE-Adobe-AGL.md`、`README.md` の五つである。
`shem.wasm` には、Adobe の二つの文書が別のファイルで添えてある。

足りないものは次のとおりである。

| 組み込んだもの | ライセンス | 組み込まれる先 | リポジトリの文書 |
| --- | --- | --- | --- |
| Liberation 2.1.5 | OFL 1.1 | すべて | `fonts/liberation/LICENSE` |
| Noto Sans CJK、Noto Serif CJK | OFL 1.1 | すべて | `fonts/noto-cjk/LICENSE` |
| Noto のデーヴァナーガリー、ベンガル、アラビア | OFL 1.1 | すべて | `fonts/noto/LICENSE` |
| JPEG の復号に使った libjpeg の式の謝辞 | IJG の求める文 | すべて | `NOTICE` |
| Rust の標準ライブラリ | MIT、Apache-2.0 など | すべて | 無い |
| musl 1.2.5 | MIT など | Linux の二つ | 無い |

- 標準ライブラリの文書は、ツールチェーンの `share/doc/rust/COPYRIGHT-library.html` にある。Rust 1.99.1 の文書は 1.5 MB で、最小のプロファイルにも入る。
- この文書には、Linux 版に静的にリンクする musl の `libc.a` の表示が無い。musl に触れているのは、`compiler_builtins` が写した数学関数についての一か所だけである。
- shem は crates.io のクレートに依存しない（`Cargo.lock` にあるのは shem だけである）。

## 実装すること

### 1. リリースに入れる文書

三つのアーカイブに、`NOTICE` と `THIRD_PARTY_LICENSES/` を加える。
`THIRD_PARTY_LICENSES/` の中身は、どのアーカイブでも同じとする。

```
THIRD_PARTY_LICENSES/
  fonts/liberation/LICENSE
  fonts/noto/LICENSE
  fonts/noto-cjk/LICENSE
  musl/COPYRIGHT
  rust/COPYRIGHT-library.html
```

`fonts/` の下は、リポジトリと同じパスにする。
`NOTICE` がこのパスで文書を指しているためである。
`NOTICE` には、リリースでは `THIRD_PARTY_LICENSES/` の下にあることと、musl と Rust の標準ライブラリの行を足す。

`shem.wasm` は一つのファイルなので、文書を中に持てない。
同じリリースに `shem-licenses.tar.gz` を置く。
中身は `LICENSE`、Adobe の二つの文書、`NOTICE`、`THIRD_PARTY_LICENSES/` である。
名前は `shem.wasm` と同じく版で変わらず、`SHA256SUMS` と attestation の対象にする。
今ある単独の Adobe の二つの文書は、そのまま残す。

### 2. 集めるスクリプト

`scripts/release-licenses.sh <出力先>` を足す。
スクリプトは上の文書を出力先に写す。
次のどれかに当たれば、名前を出して終了コード 1 で止まる。

- `fonts/` の下のフォントのあるディレクトリに、`LICENSE` が無い。
- `Cargo.lock` に、shem のほかのパッケージがある。クレートを足すときは、その文書の集めかたもここに足す。
- `licenses/musl/COPYRIGHT` か、ツールチェーンの文書が無い。
- `licenses/musl/VERSION` が、ツールチェーンの `x86_64-unknown-linux-musl` の `libc.a` にある版と違う。
- 出力先がすでにある。

musl の `COPYRIGHT` は、版を書いた `VERSION` と、取得元を書いた `SOURCE` と一緒に `licenses/musl/` に置く。
`libc.a` の版を見る検査は、そのターゲットを入れた環境でだけ行う。

### 3. CI とリリース

リリースのワークフローは、`verify` ジョブで一度だけスクリプトを動かし、結果を `build` と `wasm` のジョブに渡す。
`release` ジョブは、公開の前に、三つのアーカイブと `shem-licenses.tar.gz` の `THIRD_PARTY_LICENSES/` が同じであることを確かめる。

通常の CI でもスクリプトを動かす。
文書の無いフォントや、新しい依存を足した変更は、プルリクエストで失敗する。

仕様書の「配布」の節を、同じ変更で直す。

## 実装しないこと

- 公開済みのリリースに文書を足すこと。immutable releases のため、資産は変えられない。
- `shem` に、ライセンスを表示するコマンドを足すこと。
- LLVM の libunwind の文書を入れること。Linux 版にリンクされるが、ライセンスの例外（LLVM Exceptions）が、コンパイルの結果に埋め込まれた部分について、文書を添える条件を外している。
- フォントを実行ファイルから外すこと。

## 不変条件

- I1: 組み込むフォントのあるディレクトリのそれぞれについて、その `LICENSE` が `THIRD_PARTY_LICENSES/` の同じパスにある。
- I2: 集める文書のどれかが無ければ、スクリプトは名前を出して終了コード 1 で止まり、公開に進まない。
- I3: 三つのアーカイブと `shem-licenses.tar.gz` は、同じ `THIRD_PARTY_LICENSES/` を含む。
- I4: `NOTICE` に書いたパスは、リポジトリにも `THIRD_PARTY_LICENSES/` の下にもある。Adobe の二つの文書は、アーカイブの一番上にある。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 今のリポジトリ | 五つの文書 | I1 |
| `LICENSE` の無い `fonts/new/` | 終了コード 1、`fonts/new` を出す | I1、I2 |
| 空の `LICENSE` | 終了コード 1 | I2 |
| 依存のある `Cargo.lock` | 終了コード 1、パッケージの名前を出す | I2 |
| musl の版が違う | 終了コード 1、二つの版を出す | I2 |
| 出力先がすでにある | 終了コード 1、中身を変えない | I2 |
| `THIRD_PARTY_LICENSES/` の無いアーカイブが一つある | 公開の前に失敗 | I3 |

## 受けいれ条件

- A1: 通常の CI がスクリプトを動かし、成功する。
- A2: 次のリリースの三つのアーカイブと `shem-licenses.tar.gz` に、文書がすべてある。
- A3: Aleph の同梱スクリプトが、`NOTICE` と `THIRD_PARTY_LICENSES/` を shem のライセンスのフォルダーに写す。今のスクリプトは、この二つの名前をすでに対象にしている。

## テスト設計

I1、I2、I4 は、`scripts/ci/test-release-licenses.sh` で、小さな偽のリポジトリとツールチェーンに対して表の行ごとに確かめる。
I3 は、`release` ジョブの検査の部分を取り出し、同じ中身、欠けたもの、違うもののアーカイブに当てて確かめる。
A2 は、`release` ジョブの検査が確かめる。
A3 は、Aleph で shem の版を上げるときに確かめる。

## トレードオフ

- macOS のアーカイブにも musl の文書が入る。余分な文書は害が無いので、中身を一つにそろえる。
- 標準ライブラリの文書は、展開すると 1.5 MB ある。圧縮すると約 44 KB で、80 MB 前後のアーカイブに対して小さい。
- Rust の版を上げて musl の版が変わると、文書を更新するまで CI が失敗する。更新を忘れたまま配るより良い。

## 参考文献

- [ADR 0024](0024-provenance-and-pinning-for-ci-and-releases.md)
- [ADR 0046](0046-load-predefined-cjk-cmaps.md)
- [ADR 0047](0047-render-embedded-simple-truetype-fonts.md)
- [SIL Open Font License 1.1](https://openfontlicense.org/)
- [tett23/ktav ADR 0092: 配布アーカイブに、組み込んだ第三者のライセンス文書を入れる](https://github.com/tett23/ktav/blob/main/docs/adr/0092-ship-third-party-licenses-with-the-cli.md)
