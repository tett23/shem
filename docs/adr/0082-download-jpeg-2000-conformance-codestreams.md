# ADR 0082: JPEG 2000 の適合の試験のファイルを、テストのときに取得して比べる

Status: superseded [{"part":"実装すること（取得するファイルの本数、テストのクラス 0 の比較）、不変条件 I6、受けいれ条件 A1","by":["docs/adr/0084-drop-jpeg-2000-class-0-comparisons.md"],"kind":"replace"}]

## 文脈

[ADR 0071](0071-jpx-decoder.md) の受けいれ条件 `A1` は、ISO/IEC 15444-4 の適合の試験の符号の流れ（クラス 0 と 1）のうち、ライセンスで置けるものを `tests/fixtures/jpx/` に置き、試験の画像と比べると定めた。
しかし、試験のファイルの条件は、JPEG 2000 の規格の用途のほかに権利を与えていない（「調査した事項」）。
そのため、ファイルをリポジトリに置けず、`A1` は実装されないまま、[ADR 0071](0071-jpx-decoder.md) は `accepted-pending` に留まっている。

そこで、この ADR は、ファイルをコミットせずに比べる方法を決める。
ファイルはテストのときに固定の場所から取得し、SHA-256 で確かめ、`.gitignore` で Git の対象から外す。
CI では、取得したファイルをキャッシュに置く。
また、比べる範囲を、全体の解像度で復号して比べられる項目に狭める。
この ADR は、[ADR 0071](0071-jpx-decoder.md) の `A1` を置き換える。

## 調査した事項

### 試験のファイルの置き場

- ITU は、T.803（ISO/IEC 15444-4 と同じ文書）の試験のファイルを `https://www.itu.int/wftp3/Public/t/testsignal/SpeImage/T803/` に置いている。
  `v2002_11/J2KP4files.zip` は 52,204,801 バイトで、SHA-256 は `64a0f69bcee388925b0181cbd3c6be725509bdbf2d4137fa6624e931ccce4e4a` だった。
  中身は 172 ファイルで、`codestreams_profile0/p0_01.j2k` から `p0_16.j2k`、`codestreams_profile1/p1_01.j2k` から `p1_07.j2k`、クラス 0 と 1 の参照の画像（PGX）、`COPYRIGHT.txt`、`VERSION.txt` を含む（`unzip -l`）。
  後の版（`v2021_06`、`v2024_02`）の zip もあるが、中身は確かめていない。
  `v2024_02` の置き場には、`.replaced` と `.replaced2` の付いた zip が並んでいる。
- OpenJPEG の `uclouvain/openjpeg-data` の commit `39524bd3a601d90ed8e0177559400d23945f96a9` には、同じファイルの写しがある。
  符号の流れは `input/conformance/`、参照の画像は `baseline/conformance/` にある。
  ITU の zip と `cmp` で比べると、23 本の符号の流れと、クラス 1 の参照の画像 52 本が、バイト単位で一致した。
  クラス 1 の参照の画像の名前は、ITU の `-C.pgx` が `_C.pgx` に変わっている（`C` は成分の番号）。
- `https://raw.githubusercontent.com/uclouvain/openjpeg-data/39524bd3a601d90ed8e0177559400d23945f96a9/input/conformance/p0_01.j2k` を `curl` で取得した SHA-256 は、`a61ea8d21ad0f7f9b76796e0f841c3e125240f83e308e3b8d626f4356b9a1113` で、写しのファイルと一致した。
  リポジトリ全体の `.git` は 408 MB あるので、clone ではなく、ファイルごとに取得する。
- `VERSION.txt` によると、p0_03 と p0_15 は同じファイルである。

### 条件

- 条件は、ITU の `COPYRIGHT.txt` と openjpeg-data の `input/conformance/COPYRIGHT` に、折り返しのほかは同じ文で書かれている。
- 権利者は、JPEG 2000 の適合の試験と、適合をうたう製品に使う限り、著作権を行使しない。
  それ以外の用途には権利を与えない（原文 "No right to these files is granted for non JPEG 2000 Standard uses."）。
  写しを作るときは、この文を含める。
- shem の使い方（復号器の適合の試験）がこの範囲に入るかの法的な判断は、していない。

### 比べ方と許容の誤差

比べ方の出どころは、OpenJPEG の `uclouvain/openjpeg` の commit `8314119b067c0fc77834731168daaebd379fdb12` の `tests/conformance/CMakeLists.txt` である。
以下の行番号は、このファイルの行である。
これらの値が ISO の表と同じかは、規格の本文で確かめていない。

- 比べる成分の数は、L13-L14 にある。
  p0_13 は 257 成分を持つが、参照のある最初の 4 成分（第 0 から第 3 成分）だけを比べる（L11-L12 の注釈）。
- 判定は、同じ commit の `tests/compare_images.c` の L884-L885 で、成分ごとに `MSE > tol || PEAK > tol` なら失敗とする。
- クラス 1（"Table C.6" と "Table C.7"、L308-L311 と L372-L374）は、全成分を比べる。
  ResFactor（解像度を下げる段の数）は、p0_08 だけが 1 で、ほかは 0 である。
  すべての成分で PEAK と MSE が 0（可逆）のものは、p0_01、02、03、07、08、09、10、11、12、13、14、15、16、p1_01、p1_07 である。
  非可逆のものは、次の表のとおりである。

| 符号の流れ | PEAK（成分ごと） | MSE（成分ごと） |
|---|---|---|
| p0_04 | 5、4、6 | 0.776、0.626、1.070 |
| p0_05 | 2、2、2、0 | 0.302、0.307、0.269、0 |
| p0_06 | 635、403、378、0 | 11287、6124、3968、0 |
| p1_02 | 5、4、6 | 0.765、0.616、1.051 |
| p1_03 | 2、2、1、0 | 0.3、0.210、0.200、0 |
| p1_04 | 624 | 3080 |
| p1_05 | 40、40、40 | 8.458、9.816、10.154 |
| p1_06 | 2、2、2 | 0.6、0.6、0.6 |

- クラス 0（"Table C.1" と "Table C.4"、L25-L28 と L169-L172）は、最初の成分（第 0 成分）だけを比べる。
  この二つの設定は、OpenJPEG ではコメントにしてあり、走っていない。
  ResFactor が 0 のものと、その許容の誤差は次の表のとおりである。
  ほかの項目（p0_04、05、06、08、09、14、p1_02、03、05、06）は、ResFactor が 1 以上である。
  ResFactor が 0 の参照の画像は、`c0p0_01.pgx`、`c0p0_02.pgx`、`c0p0_03r0.pgx`、`c0p0_07.pgx`、`c0p0_10.pgx` から `c0p0_13.pgx`、`c0p0_15r0.pgx`、`c0p0_16.pgx`、`c0p1_01.pgx`、`c0p1_04r0.pgx`、`c0p1_07.pgx` の 13 本である。

| 符号の流れ | PEAK | MSE |
|---|---|---|
| p0_01、02、03、11、12、13、15、16 | 0 | 0 |
| p0_07 | 10 | 0.34 |
| p0_10 | 10 | 2.84 |
| p1_01、p1_07 | 0 | 0 |
| p1_04 | 2 | 0.550 |

- 二つの表の MSE の値は、どれも小数点以下三桁以内である。

### shem の復号器

- shem の `jpx::decode` は、成分ごとの標本を `Image::planes` に、成分の格子の大きさのまま返す（[src/jpx.rs L46-L94](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jpx.rs#L46-L94)）。
  `Plane` は精度を持つが、符号の有無を持たない。
  符号付きの成分は、`2^(p − 1)` を足した符号なしの値で返る（同じ箇所の注釈と、仕様書の JPEG 2000 の節）。
- shem は、解像度を下げる復号を持たない。
  PDF の描画は、いつも全体の解像度で復号するためである。

## 実装すること

### 取得するファイルと、その一覧

- 取得するのは、openjpeg-data の commit `39524bd3a601d90ed8e0177559400d23945f96a9` の、次の 86 本である。
  - `input/conformance/` の p0_01 から p0_16 と p1_01 から p1_07 の 23 本。
  - `input/conformance/COPYRIGHT` の 1 本。
  - `baseline/conformance/` のクラス 1 の参照の画像 52 本のうち、p0_08 の 3 本を除く 49 本。
  - `baseline/conformance/` のクラス 0 の参照の画像のうち、ResFactor が 0 の 13 本。
- `tests/fixtures/jpx/conformance.sha256` に、86 本の SHA-256 と、openjpeg-data の中のパスを、`sha256sum` の形（ハッシュ、空白二つ、パス）で書き、コミットする。

### 取得のスクリプト

- `scripts/fetch-jpx-conformance.sh` を足す。
  POSIX の `sh` で書き、macOS の BSD のコマンドと Linux の GNU のコマンドの両方で動かす。
- スクリプトは、三つの環境変数を読む。
  - `SHEM_JPX_CONFORMANCE_BASE`：取得の先の頭。既定は `https://raw.githubusercontent.com/uclouvain/openjpeg-data/39524bd3a601d90ed8e0177559400d23945f96a9`。
  - `SHEM_JPX_CONFORMANCE_LIST`：一覧のパス。既定は `tests/fixtures/jpx/conformance.sha256`。
  - `SHEM_JPX_CONFORMANCE_DIR`：置き場。既定は `tests/fixtures/jpx/conformance`。
- スクリプトは、一覧の各行について、`<頭>/<パス>` を `curl` で取得し、置き場の `<ファイル名>` に置く。
  すでにあり、SHA-256 が一覧と合うファイルは、取得しない。
- 取得したファイルの SHA-256 が一覧と合わなければ、そのファイルを消し、ファイル名と二つのハッシュを標準エラーに書いて、0 でない終了コードで終わる。
  SHA-256 は、`sha256sum` があればそれを、無ければ `shasum -a 256` を使う。
- `.gitignore` に `/tests/fixtures/jpx/conformance/` を足す。
  `COPYRIGHT` は、ほかのファイルと同じ置き場に取得されるので、取得した写しには、いつも条件の文が添う。

### テスト

- `tests/jpx_conformance.rs` に、適合の試験のテストを置く。
  テストは `#[ignore]` を付け、通常の `cargo test` では走らせない。
  ファイルが無い機械でも、`cargo test` を通すためである。
- テストは、各符号の流れを `jpx::decode` で復号し、比べる成分ごとに、`Image::planes` の標本を参照の PGX と比べる。
  - クラス 1 は、p0_08 のほかの 22 本の全成分（p0_13 は第 0 から第 3 成分）を比べる。
  - クラス 0 は、ResFactor が 0 の 13 本の第 0 成分を比べる。
- PGX の読み取りは、テストの中に書く（見出しのエンディアン、符号の有無、精度、幅と高さを読む）。
- 符号付きの参照は、標本に `2^(p − 1)` を足してから比べる。
  符号の有無は、参照の見出しだけで読み、復号の結果とは比べない。
- 幅、高さ、成分の数、精度が参照と違えば、その成分は落ちたとする。
- PEAK は、成分の標本の差の絶対値の最大とする。
  MSE の許容の値は、テストの表に千分の一を単位にした整数で書く。
  比べるときは、`差の二乗の和 × 1000 ≦ 許容の値 × 標本の数` を `u128` で求める。
- p0_08 は、解像度を下げる復号が要るので、クラス 1 でも比べない。
- ファイルが無いときは、テストは「`sh scripts/fetch-jpx-conformance.sh` で取得する」と書いて失敗する。

### 落ちる項目の扱い

- 実装の前にテストを走らせ、落ちる項目（符号の流れと成分）を記録する。
- 落ちた項目は、テストの表に「既知の失敗」として、落ちた理由（エラーの文、または PEAK と MSE）とともに書く。
  テストは、既知の失敗の項目が今も落ちることを確かめ、通るようになったら失敗して、表から外すよう知らせる。
- 既知の失敗の項目ごとに、ロードマップに項目を足す。
  直すときは、仕様がすでに定める振る舞いの誤りならこの ADR の下で直し、範囲を変えるなら新しい ADR を書く。

### CI

- `ci.yml` の共有の段 `&rust-steps` に、`if: env.RUNNER_LABEL == 'ubuntu-24.04'` を付けて、次の段を足す。
  共有の段は `rust-linux-arm` と `rust-macos` も使うので、条件で `rust-linux` だけで走らせる。
  1. `actions/cache/restore` で `tests/fixtures/jpx/conformance/` を戻す。
  2. `sh scripts/fetch-jpx-conformance.sh` を走らせる。
  3. `actions/cache/save` で同じ置き場を保存する（キャッシュが戻らなかったときだけ）。
     テストが落ちたときもキャッシュを残すため、テストの前に保存する。
  4. `sh scripts/test-fetch-jpx-conformance.sh` を走らせる。
  5. `cargo test --locked --test jpx_conformance -- --ignored` を走らせる。
- キャッシュのキーは、`tests/fixtures/jpx/conformance.sha256` のハッシュとする。
- アクションは、`ci.yml` がすでに使っている `actions/cache` と同じコミットのハッシュで固定する（[ADR 0024](0024-provenance-and-pinning-for-ci-and-releases.md)）。

### 文書

- 仕様書の JPEG 2000 の節に、適合の試験のどの項目をこの方法で確かめているかを書き、この ADR にリンクする。
- CONTRIBUTING.md と CONTRIBUTING.ja.md に、ファイルを取得してテストを走らせる手順と、ファイルの条件（適合の試験のほかの用途に権利が無いこと）を書く。
- `tests/fixtures/README.md` の `jpx/` の節に、`conformance.sha256` と、取得の置き場 `conformance/` を書く。
- 採択の後に、[ADR 0071](0071-jpx-decoder.md) のステータスを `superseded-pending [{"part":"受けいれ条件 A1","by":["docs/adr/0082-download-jpeg-2000-conformance-codestreams.md"],"kind":"replace"}]` にする。
  [ADR 0071](0071-jpx-decoder.md) の `A2` は、テスト `adr0071_a2_the_97_is_within_2_of_openjpeg` と `tests/fixtures/README.md` の記録で確かめてある。
  そのため、この ADR を実装し終えたら、[ADR 0071](0071-jpx-decoder.md) を `superseded` にする。

## 実装しないこと

- 試験のファイルのコミット。
- ResFactor が 1 以上の項目（クラス 0 の 10 本と、クラス 1 の p0_08）。
  どれも解像度を下げる復号が要り、shem はそれを持たない。
- ITU の zip からの取得。
  一つの URL で済むが、ITU が後の版で zip を差し替えた跡がある（`v2024_02` の `.replaced`）ので、commit で固定できる openjpeg-data を使う。
- 既知の失敗を、この ADR の実装の中で直すこと。

## 不変条件

- `I1`: `scripts/fetch-jpx-conformance.sh` が 0 で終わったとき、置き場の一覧のファイルは、どれも一覧の SHA-256 と合う。
- `I2`: 取得したファイルの SHA-256 が一覧と合わないとき、スクリプトはそのファイルを残さず、0 でない終了コードで終わる。
- `I3`: 既知の失敗でない可逆の項目では、比べるどの成分も、参照の PGX と標本がすべて等しい。
- `I4`: 既知の失敗でない非可逆の項目では、比べるどの成分も、PEAK と MSE が表の値以下である。
- `I5`: ファイルが無いとき、`cargo test` は通り、`cargo test --test jpx_conformance -- --ignored` は取得の手順を書いて失敗する。
- `I6`: 既知の失敗の項目は、どれも落ちる。

| 入力 | 期待 | 不変条件 |
|---|---|---|
| 置き場が空の状態でスクリプトを走らせる | 一覧のすべてを取得し、0 で終わる | `I1` |
| すべてそろった状態でもう一度走らせる | 何も取得せず、0 で終わる | `I1` |
| 一本の中身を 1 バイト変えてから走らせる | その一本だけ取得し直し、0 で終わる | `I1` |
| 一覧の SHA-256 を一つ変えた別の一覧で走らせる | そのファイルを消し、0 でない終了コード | `I2` |
| クラス 1 の p0_01 | すべての標本が等しい | `I3` |
| クラス 1 の p0_13 | 第 0 から第 3 成分のすべての標本が等しい | `I3` |
| クラス 1 の p1_04 | PEAK 624 以下、MSE 3080 以下 | `I4` |
| クラス 0 の p1_04 | PEAK 2 以下、MSE 0.550 以下 | `I4` |
| クラス 1 の p0_06 の第 3 成分 | PEAK 0、MSE 0 | `I4` |
| MSE がちょうど許容の値になる差 | 通る | `I4` |
| MSE が許容の値を千分の一の単位で超える差 | 落ちる | `I4` |
| 符号付き 8 ビットの PGX の -128 と、復号の 0 | 等しい | `I3` |
| 置き場が無い | 通常のテストは通り、適合のテストは失敗する | `I5` |

## 受けいれ条件

- `A1`: CI の `rust-linux`（`ubuntu-24.04`）で、適合の試験のテストが走り、クラス 1 の 22 本とクラス 0 の 13 本のうち、既知の失敗のほかがすべて通り、既知の失敗がすべて落ちる。
- `A2`: 手元の macOS で、スクリプトでファイルを取得し、同じテストが同じ結果になる。

## テスト設計

- `adr0082_i3_i4_i6_conformance` は、`tests/jpx_conformance.rs` の `#[ignore]` のテストとし、表のすべての項目を比べる。
  落ちた項目をすべて集めてから、既知の失敗の表と比べて失敗する。
  まず、既知の失敗の表を空にして実装の前に走らせ、落ちる項目を記録する。
- `adr0082_i3_i4_pgx_and_error_measure` は、通常のテストとし、小さな PGX（符号付きと符号なし、8 と 16 ビット）を作って読み取りを確かめ、PEAK と MSE の比べ方を、表の境界（ちょうど許容の値、千分の一だけ超える値）で確かめる。
- `adr0082_i5_missing_files_message` は、通常のテストとし、ファイルの無い置き場を渡したときに、取得の手順を書いたエラーを返すことを確かめる。
- `I1` と `I2` は、`scripts/test-fetch-jpx-conformance.sh` で、表の四つの場合を確かめる。
  テストは、`SHEM_JPX_CONFORMANCE_BASE` を一時のディレクトリの `file://` の置き場に、`SHEM_JPX_CONFORMANCE_LIST` をテストが作る一覧に、`SHEM_JPX_CONFORMANCE_DIR` を一時のディレクトリにして、ネットワークを使わずに走らせる。
- `A1` は実装のプルリクエストの CI で、`A2` は手で確かめ、結果をプルリクエストに書く。

## トレードオフ

- ファイルをコミットしないので、リポジトリは写しを配らない。
  そのかわり、テストのたびにネットワークか、キャッシュが要る。
- 適合のテストを `#[ignore]` にするので、手元の `cargo test` だけでは走らない。
  CI では必ず走らせ、ファイルが無いときは失敗させて、知らないうちに飛ばされないようにする。
- openjpeg-data の commit で固定するので、ITU の版が改められても追わない。
  改められた版に移るときは、一覧を変える。
- ResFactor が 1 以上の項目を比べないので、解像度を下げる復号の正しさは確かめない。
  shem はその復号を使わないので、描画の結果には関わらない。
- 既知の失敗を表に残して入れるので、試験のすべてに通ったとは言えない状態で `A1` を満たしうる。
  そのかわり、落ちる項目が、ロードマップとテストの表の両方に見える。
- CI の `rust-linux` は、キャッシュの無いときに約 52 MB を取得し、適合のテストの時間が加わる。
  プルリクエストの CI の時間の予算（[ADR 0056](0056-budget-ci-latency.md)）への影響は、実装のプルリクエストで測る。

## 参考文献

- ISO/IEC 15444-4（JPEG 2000 の適合の試験）、ITU-T T.803
- ITU-T test signals, T.803 https://www.itu.int/wftp3/Public/t/testsignal/SpeImage/T803/
- uclouvain/openjpeg-data（commit `39524bd3a601d90ed8e0177559400d23945f96a9`） https://github.com/uclouvain/openjpeg-data/tree/39524bd3a601d90ed8e0177559400d23945f96a9
- uclouvain/openjpeg の `tests/conformance/CMakeLists.txt` https://github.com/uclouvain/openjpeg/blob/8314119b067c0fc77834731168daaebd379fdb12/tests/conformance/CMakeLists.txt
- uclouvain/openjpeg の `tests/compare_images.c` https://github.com/uclouvain/openjpeg/blob/8314119b067c0fc77834731168daaebd379fdb12/tests/compare_images.c#L884-L885
- [ADR 0024](0024-provenance-and-pinning-for-ci-and-releases.md)、[ADR 0056](0056-budget-ci-latency.md)、[ADR 0071](0071-jpx-decoder.md)
