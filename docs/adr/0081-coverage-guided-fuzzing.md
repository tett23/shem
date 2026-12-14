# ADR 0081: カバレッジを手がかりにする fuzzing を定期に走らせる

Status: superseded [{"part":"ã¿ã¼ã²ããã®è¡¨ã® jbig2 ã®è¡","by":["docs/adr/0083-bound-jbig2-decoding-work.md"],"kind":"replace"},{"part":"å ±å (issue ãã³ã¡ã³ãã¯æ¸ããªã)","by":["docs/adr/0114-report-scheduled-fuzz-failures-in-issues.md"],"kind":"replace"}]

## 文脈

shem は任意の PDF を受ける。
仕様は、範囲の外の入力と壊れた入力をエラーにすると定めている（[仕様書](../specifications.md)）。
wasm では、パニックはトラップになり、エラーとして返せない（[ADR 0018](0018-wasm-module-for-the-browser.md)）。
また、小さな入力が時間かメモリを使い尽くす所見は、これまで監査が三度見つけ、そのたびに上限を置いた（[ADR 0021](0021-limits-on-hostile-input.md)、[ADR 0030](0030-limits-on-forms-clips-and-jpeg-scans.md)、[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)）。

しかし、今ある壊れた入力のテストは、カバレッジを見ない変異である。
[ADR 0018](0018-wasm-module-for-the-browser.md) のテストは、五つの PDF を固定の種で切り詰め、1 ビットを反転し、数バイトを置き換えた 5,000 個を描き、パニックしないことを確かめる（[src/wasm/tests.rs L245-L300](https://github.com/tett23/shem/blob/b8cb15a336a4d693698c2bdf9b35a1f271ab5603/src/wasm/tests.rs#L245-L300)）。
この変異は、元の PDF が通る経路の近くしか試さない。
そのため、五つの PDF に無い画像の形式やフォントの形式の奥の分岐には届きにくい。

そこで、この ADR は、カバレッジを手がかりにする fuzzing を入れる。
fuzzer は、新しい分岐を通った入力を残し、それをさらに変異させる。
fuzzer から入力を渡され、shem の関数を呼ぶ関数を、この ADR では**ターゲット**（fuzz target）と呼ぶ。
見つけたパニック、遅い入力、大きなメモリを使う入力を定期の CI で知らせ、直した入力を退行のテストに加える。

## 調査した事項

確かめた環境は、Apple M1 Max の macOS 27 である。
shem は、main の e07327b を `git archive` で写したものである。
e07327b と b8cb15a の `src` の違いは `src/font/system.rs` だけである（`git diff --stat e07327b b8cb15a -- src`）。

### cargo-fuzz と libFuzzer

- `cargo-fuzz` 0.13.2 の `cargo fuzz init -t render` は、`fuzz/` に別の crate を作った。
  名前は `shem-fuzz` で、`publish = false` である。
  依存は `libfuzzer-sys = "0.4"` と `shem = { path = ".." }` である。
  shem の `Cargo.toml` と `Cargo.lock` は変わらなかった。
- `fuzz/Cargo.lock` に入る crate は、`arbitrary` 1.5.0、`cc` 1.13.0、`cfg-if` 1.0.5、`find-msvc-tools` 0.1.17、`getrandom` 0.4.4、`jobserver` 0.1.35、`libc` 0.2.191、`libfuzzer-sys` 0.4.13、`r-efi` 7.2.0、`shlex` 2.0.1 の 10 個だった。
- `libfuzzer-sys` 0.4.13 の `license` は `(MIT OR Apache-2.0) AND NCSA` である（crate の `Cargo.toml`）。
  この crate は libFuzzer の C++ のソースを中に持ち、`cc` でビルドする。
- 既定の `cargo +nightly fuzz build -O render` は、`-Zsanitizer=address` を付けるので、nightly が要る。
  ビルドは 1 分 24 秒だった。
- `cargo +1.99.1 fuzz build -O -a -s none jpx` は、リポジトリの固定の版（`rust-toolchain.toml` の 1.99.1）で、54.84 秒でビルドできた。
  `-s none` は AddressSanitizer を付けない。
  `-a` はデバッグの表明を付け、整数のあふれの検査も有効にする。
- shem の `src` で `unsafe` を含むファイルは `src/wasm.rs` だけで、12 箇所である（`git grep -c unsafe -- src`）。
  どれも wasm のエクスポートである。

### 試しに走らせた結果

ターゲットは六つ作った。
`render` は、`Document::parse` で開き、`pages` を取り、最初の 3 ページを 18 DPI で `render_page_with` する。
残りの五つは、`flate::inflate_zlib(data, 1 << 26)`、`jpeg::decode`、`jpx::decode`、`jbig2::decode(data, &[], 1 << 26)`、`content::parse` を一度呼ぶ。
`render` の種は、`tests/` の PDF 12 個のうち 11 個（2.6 MB）だった。
二つの `truetype.pdf` が同じ名前で、一つに上書きされたためである。
ほかの種は、`tests/fixtures/flate`、`jpeg`、`jpx` のファイルを拡張子で分けずに入れた。
どの実行も `-max_len=1048576` を付けた。

| ターゲット | ビルド | 時間 | 実行の回数 | cov | 結果 |
|---|---|---|---|---|---|
| render | nightly、ASan | 300 秒 | 53,066 | 8,452 から 10,486 | 見つからない |
| render | nightly、ASan、`-a` | 180 秒 | 34,594 | 終わりで 13,023 | 見つからない |
| inflate | nightly、ASan、`-a` | 180 秒 | 528,739 | 終わりで 334 | 見つからない |
| jpeg | nightly、ASan、`-a` | 180 秒 | 411,148 | 終わりで 1,757 | 見つからない |
| content | nightly、ASan、`-a` | 180 秒 | 2,886,498 | 終わりで 1,667 | 見つからない |
| jpx | nightly、ASan、`-a` | 180 秒以内に停止 | 記録なし | 記録なし | パニック |
| jbig2 | nightly、ASan、`-a` | 180 秒以内に停止 | 記録なし | 記録なし | 10 秒の時間切れ |

`render` は二度走らせた。
`-a` を付けた六つの実行は、同時に走らせた。

- jpx のパニックは、108 バイトの入力で、`src/jpx/codestream.rs:246:15` の `attempt to add with overflow` だった。
  該当の行は `let xcb = r.u8()? + 2;` で、b8cb15a でも同じである（[src/jpx/codestream.rs L243-L250](https://github.com/tett23/shem/blob/b8cb15a336a4d693698c2bdf9b35a1f271ab5603/src/jpx/codestream.rs#L243-L250)）。
  `u8` の 254 と 255 に 2 を足すとあふれる。
  次の行の `ycb` も同じ形である。
- 1.99.1 の `-s none -a` のビルドでも、同じ入力が同じパニックになった。
- jbig2 の時間切れの入力は 30 バイトだった。
  `-timeout=900` で一度走らせると、81,276 ミリ秒かかり、最大の常駐のメモリは 125,583,360 バイトだった（ASan と `-a` の付いた最適化のビルド）。
- `render` のコーパスは、300 秒で 1,215 個、221 MB になった。
  別の 180 秒の実行の後の 1,896 個、322 MB を `cargo fuzz cmin` で縮めると、10.62 秒で 999 個、125 MB になった。
- `render` の種のうち `tests/fixtures/golem/kanikosen.pdf` は 1,244,995 バイトで、上の実行の `-max_len` より大きい。

[ADR 0018](0018-wasm-module-for-the-browser.md) の 5,000 個のテストは、どれも通っている。
それでも、上の二つは、3 分の fuzzing で見つかった。

## 実装すること

### fuzz の crate

- `fuzz/` に、`cargo fuzz init` と同じ形の crate `shem-fuzz`（`publish = false`）を置く。
  `fuzz/Cargo.toml` は自分の `[workspace]` を持ち、shem の `Cargo.toml` と `Cargo.lock` は変えない。
- `fuzz/Cargo.lock` をコミットし、ビルドは `--locked` で行う。
  依存は `libfuzzer-sys` と、それが引く crate だけとする。
- ツールチェーンは、リポジトリの固定の版（`rust-toolchain.toml`）を使い、nightly は使わない。
- ビルドは `cargo fuzz build -O -a -s none` とする。

### ターゲットの関数

- ターゲットの本体は、一つのファイル `tests/fuzz/targets.rs` に、`fn(&[u8]) -> shem::error::Result<()>` の形の関数として書く。
  fuzz の crate の包み（`fuzz/fuzz_targets/<ターゲット>.rs`）は、それを `#[path]` で取り込み、結果を捨てる。
  退行のテストも同じファイルを取り込み、結果を確かめる。
  同じ入力を、fuzzer とテストで同じ関数に通すためである。
- 頭の長さに足りない入力では、足りない分を 0 として読む。
- `ccitt::Params` のフィールドが変わったときは、`ccitt` のターゲットの作り方も同じ変更で直す。

ターゲットは次の八つとする。

| ターゲット | 中身 |
|---|---|
| `render` | `Document::parse` で開き、`pages` を取る。`FontCache` を二つ作り、それぞれで最初の 3 ページを順に 18 DPI で `render_page_with` する。ページごとに二つの結果を比べ、ともにエラーで文が等しいか、ともに画像で大きさと画素のバイト列が等しいことを表明する。返すのは一つ目の結果の最初のエラーか、成功である |
| `inflate` | `flate::inflate_zlib(data, 1 << 26)` |
| `ccitt` | 先頭の 4 バイトから `ccitt::Params` を作り、残りを `ccitt::decode(rest, &params, None, 1 << 26)` に渡す。0 と 1 バイト目はビッグエンディアンの `columns − 1`（`columns` は 1 から 65536）とする。2 バイト目は `k` を符号付きの 8 ビットとして読む。3 バイト目のビット 0 から 3 を `end_of_line`、`encoded_byte_align`、`end_of_block`、`black_is_1` とし、ビット 4 から 7 を `damaged_rows_before_error` とする。`rows` は 0 とする |
| `jbig2` | 先頭の 2 バイトをビッグエンディアンの長さ `n` とし、続く `n` バイト（足りなければある分）を globals、残りをデータとして `jbig2::decode(data, globals, 1 << 26)` に渡す |
| `jpeg` | `jpeg::decode` |
| `jpx` | `jpx::decode` |
| `content` | `content::parse` |
| `image` | `image::decode`（`shem diff` が読む PNG と PPM） |

### 種の入力

種の入力は、リポジトリのファイルを、ターゲットごとに次の場所から取る。
種の無いターゲット（`jbig2`、`content`）は空から始める。

| ターゲット | 種 |
|---|---|
| `render` | `tests/` の下のすべての `*.pdf`（同じ名前のものは、パスを名前に入れて分ける） |
| `inflate` | `tests/fixtures/flate/*.zz` |
| `ccitt` | `tests/fixtures/ccitt/*.fax` の頭に、そのファイルの `Params` を上の形の 4 バイトで付けたもの。`fuzz/seeds/ccitt/` にコミットする |
| `jpeg` | `tests/fixtures/jpeg/*.jpg` |
| `jpx` | `tests/fixtures/jpx/*.j2k` と `*.jp2` |
| `image` | `tests/golden/*.png` と `tests/fixtures/jpeg/*.ppm` |

増えたコーパスはコミットせず、CI のキャッシュに置く。

### 定期の CI

- `.github/workflows/fuzz.yml` を足す。
  `schedule`（毎日一度）と `workflow_dispatch` で動き、`push` と `pull_request` では動かない。
- ジョブはターゲットごとの matrix とし、`ubuntu-24.04` で走らせる。
  各ジョブは、`cargo-fuzz` 0.13.2 を `cargo install --locked` で入れ、ターゲットをビルドし、`-max_total_time=600 -timeout=10 -rss_limit_mb=2048 -max_len=2097152` で走らせる。
  `-max_len` は、最も大きい種（1,244,995 バイト）を切り詰めない大きさとする。
- 権限は `contents: read` だけとし、チェックアウトに `persist-credentials: false` を付ける。
  issue やコメントは書かない。
- コーパスは `actions/cache` にターゲットごとに置く。
  走らせた後に `cargo fuzz cmin` で縮めてから保存する。
  キーはターゲットの名前と実行の番号とし、前のものを接頭辞で戻す。
- 見つけたとき（パニック、時間切れ、メモリの超過、`render` の二つの結果の違い）は、ジョブが失敗し、`fuzz/artifacts/<ターゲット>/` を `actions/upload-artifact` で上げる。
- アクションは、ほかのワークフローと同じく、Node 24 で動く最新のメジャー版をコミットのハッシュで固定する（[ADR 0024](0024-provenance-and-pinning-for-ci-and-releases.md)）。

### 見つけたものの扱い

- 見つけた入力は、手元で `cargo fuzz run -O -a -s none <ターゲット> <入力>` で再現してから直す。
- パニックを、仕様がすでに定めるエラー（`corrupt JPEG 2000 data: <内容>` など）に直すだけの変更は、この ADR の下で行う。
  新しい上限を置く変更と、振る舞いを変える変更は、新しい ADR を書いてから行う。
- 直した入力は、`tests/fixtures/fuzz/<ターゲット>/` に置く。
  退行のテスト `tests/fuzz_regressions.rs` が、そこのすべてのファイルをターゲットの関数に通す。
  このテストは、通常の CI の `cargo test` で走る（`Cargo.toml` の `profile.test` は最適化だけを変え、整数のあふれの検査は有効のままである）。
- まだ直していない入力は、`tests/fixtures/fuzz-pending/<ターゲット>/` に置き、退行のテストは読まない。
  ロードマップの項目に、そのパスを書く。

### 今回見つけたもの

- jpx のパニックを直す。
  `style_parameters` の `xcb` と `ycb` を、あふれない形で求め、範囲の外を今までと同じ `corrupt JPEG 2000 data: coding style` のエラーにする。
  入力を `tests/fixtures/fuzz/jpx/` に置く。
- jbig2 の遅い入力は、この ADR では直さない（「実装しないこと」）。
  入力を `tests/fixtures/fuzz-pending/jbig2/` に置き、ロードマップに項目を足す。

### 文書

- 仕様書に「fuzzing」の節を足し、ターゲット、定期の CI、見つけたものの扱いを書く。
- CONTRIBUTING.md と CONTRIBUTING.ja.md に、手元でターゲットを走らせるコマンドと、見つけた入力を退行のテストに加える手順を書く。

## 実装しないこと

- jbig2 の遅い入力を直すこと。
  時間の上限か仕事の上限を置く必要があり、新しい ADR で決める。
- AddressSanitizer など、nightly が要るサニタイザ。
  shem の `unsafe` は wasm のエクスポートだけで、ターゲットはそこを通らない。
- プルリクエストごとの fuzzing と、fuzz の crate のビルドの検査。
  プルリクエストの CI の時間（[ADR 0056](0056-budget-ci-latency.md) の予算）を増やさないためである。
- 見つけたものを issue に自動で書くこと。
  書き込みの権限を CI に渡さないためである。
- 増えたコーパスのコミット。
  `render` のコーパスは、縮めた後も 125 MB あった。
- 機械をまたぐ決定性の検査。
  今あるゴールデンのテストが受け持つ。

## 不変条件

- `I1`: どのターゲットの関数も、どの入力でもパニックしない（デバッグの表明と整数のあふれの検査を含む）。
- `I2`: `jbig2` のほかのターゲットは、どの入力でも、定期の CI の機械で 10 秒以内に終わる。
  `jbig2` は、`tests/fixtures/fuzz-pending/jbig2/` の入力を直す ADR が実装されるまで、この条件から外す。
- `I3`: どのターゲットも、どの入力でも、常駐のメモリが 2,048 MiB を超えない。
- `I4`: `render` のターゲットで、二つの `FontCache` で描いた同じページの結果は、ともにエラーで文が等しいか、ともに画像で大きさと画素のバイト列が等しい。
- `I5`: `tests/fixtures/fuzz/<ターゲット>/` のどのファイルも、同じターゲットの関数に通すと、パニックせずに結果を返す。

| 入力 | 期待 | 不変条件 |
|---|---|---|
| 空のバイト列（八つのターゲットのどれでも） | 結果を返し、パニックしない | `I1` |
| 0x00 の 1 バイトと 0xFF の 1 バイト（八つのターゲットのどれでも） | 同上 | `I1` |
| 0x00 を 1,048,576 バイト（八つのターゲットのどれでも） | 同上 | `I1` |
| 今回の jpx の 108 バイトの入力 | `corrupt JPEG 2000 data: coding style` のエラー | `I1`、`I5` |
| `SPcod` の幅の指数の値が 8、高さの指数の値が 0（`xcb` 10、`ycb` 2、和がちょうど 12） | 今までどおり読む | `I1` |
| 幅の指数の値が 0、高さの指数の値が 8 | 今までどおり読む | `I1` |
| 幅と高さの指数の値がともに 5（和 14、上限を越える） | `corrupt JPEG 2000 data: coding style` のエラー | `I1` |
| 高さの指数の値が 0 で、幅の指数の値が 253、254、255 | 同上 | `I1` |
| 幅の指数の値が 0 で、高さの指数の値が 253、254、255 | 同上 | `I1` |
| `tests/fixtures/golem/sample.pdf` | `render` の二つの結果が等しい | `I4` |
| `tests/fixtures/fuzz/` が空 | 退行のテストは何もせずに通る | `I5` |

## 受けいれ条件

- `A1`: 八つのターゲットが、`cargo fuzz build -O -a -s none` で、リポジトリの固定の版でビルドできる。
- `A2`: `workflow_dispatch` で `fuzz.yml` を一度走らせると、八つのジョブが走り、見つけたものがあればそのジョブが失敗して入力を成果物に上げる。
  見つけたものは、「見つけたものの扱い」に従い、直して `tests/fixtures/fuzz/` に置くか、`tests/fixtures/fuzz-pending/` に置いてロードマップの項目にする。
- `A3`: `tests/fuzz_regressions.rs` が通常の CI で走り、今回の jpx の入力を含む。
- `A4`: shem の `Cargo.toml` と `Cargo.lock` が変わらない。

## テスト設計

- 先に、今回の jpx の入力を `tests/fixtures/fuzz/jpx/` に置き、`adr0081_i1_i5_regression_inputs_end_without_a_panic` を書いて、失敗することを確かめる（`cargo test` は整数のあふれでパニックする）。
  その後に `style_parameters` を直して通す。
- `adr0081_i1_i5_jpx_regression_input_gives_coding_style_error` は、同じ入力が `corrupt JPEG 2000 data: coding style` のエラーを返すことを確かめる。
- `adr0081_i1_jpx_code_block_exponents` は、不変条件の表の `SPcod` の行の値を持つ最小の JPEG 2000 を作り、表のとおりの結果を確かめる。
  幅か高さの指数の値が 254 と 255 の行は、直す前に整数のあふれでパニックして失敗する。
  ほかの行は、直す前から通る退行のテストである。
- `adr0081_i1_short_inputs` は、八つのターゲットの関数に、空、0x00 の 1 バイト、0xFF の 1 バイトを渡し、パニックしないことを確かめる。
- `adr0081_i1_one_mebibyte_of_zeros` は、八つのターゲットの関数に 0x00 を 1,048,576 バイト渡し、パニックしないことを確かめる。
- `adr0081_i4_render_twice_gives_the_same_result` は、`tests/fixtures/golem/sample.pdf` を `render` のターゲットの関数に通し、成功を返すことを確かめる（ターゲットの中の `I4` の表明を、通常の CI でも通す）。
- `adr0081_a3_regression_inputs_include_the_jpx_input` は、`tests/fixtures/fuzz/jpx/` にファイルが一つ以上あることを確かめる。
- `I2` と `I3` は、定期の CI の libFuzzer の `-timeout` と `-rss_limit_mb` が確かめる。
  通常の CI には、時間とメモリのテストを置かない。
- `A1` と `A2` は、実装のプルリクエストの後に、手と `workflow_dispatch` で確かめ、結果をプルリクエストに書く。
- `A4` は、実装のプルリクエストで `git diff --exit-code origin/main -- Cargo.toml Cargo.lock` を手で走らせ、結果をプルリクエストに書く。

## トレードオフ

- `fuzz/` の crate は、10 個の外の crate（libFuzzer の C++ のソースを含む）に依存する。
  CLAUDE.md の「依存は増やさない」は shem の依存についての決まりと読み、shem の `Cargo.toml` と `Cargo.lock` と配布物は変えない。
  カバレッジの計装と変異の探索を自前で書くより、libFuzzer を使うほうが小さい。
- AddressSanitizer を付けないので、nightly を使わずに済む。
  そのかわり、`unsafe` を足したときにメモリの誤りを見つけられない。
  `unsafe` を wasm のエクスポートの外に足すときは、サニタイザを使うかを、その ADR で決める。
- ターゲットの本体は退行のテストが取り込むので、本体が壊れれば通常の CI が知らせる。
  しかし、プルリクエストで fuzz の crate をビルドしないので、包みと `fuzz/Cargo.lock` が壊れたことは、次の定期の CI まで分からない。
- 定期の CI は、毎日、八つのジョブを 10 分ずつ使う。
  機械の時間は増えるが、プルリクエストの待ち時間は変わらない。
- 見つけたものを issue にしないので、メンテナーが Actions の画面で失敗を見る必要がある。
- jbig2 の遅い入力を残したまま入れるので、それを直すまで、`jbig2` のジョブは時間切れで失敗しうる。

## 参考文献

- rust-fuzz, "cargo-fuzz" https://github.com/rust-fuzz/cargo-fuzz
- rust-fuzz, "Rust Fuzz Book" https://rust-fuzz.github.io/book/cargo-fuzz.html
- LLVM, "libFuzzer – a library for coverage-guided fuzz testing." https://llvm.org/docs/LibFuzzer.html
- [ADR 0018](0018-wasm-module-for-the-browser.md)、[ADR 0021](0021-limits-on-hostile-input.md)、[ADR 0024](0024-provenance-and-pinning-for-ci-and-releases.md)、[ADR 0030](0030-limits-on-forms-clips-and-jpeg-scans.md)、[ADR 0056](0056-budget-ci-latency.md)、[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)
