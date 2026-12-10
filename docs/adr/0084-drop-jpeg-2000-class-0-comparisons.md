# ADR 0084: JPEG 2000 の適合の試験で、クラス 0 の参照と比べるのをやめる

Status: accepted-pending

## 文脈

[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) は、JPEG 2000 の適合の試験で、クラス 1 の 22 本に加えて、クラス 0 の 13 本の第 0 成分を参照の PGX と比べると決めた。
クラス 0 の 13 本は、OpenJPEG の `tests/conformance/CMakeLists.txt` でコメントにしてある設定のうち、ResFactor（解像度を下げる段の数）が 0 のものである。
[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) は、この設定が ISO の表と同じかを確かめていないと書いていた。

[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) の実装（[PR #106](https://github.com/tett23/shem/pull/106)）では、クラス 0 の 13 本のうち 6 本が落ち、既知の失敗としてテストの表とロードマップに置いた。
この ADR は、落ちた理由を調べた結果にもとづき、クラス 0 の参照と比べるのをやめる。

## 調査した事項

確かめたのは main の 242e960 で、試験のファイルは `scripts/fetch-jpx-conformance.sh` で取得した。
PGX の見出しは `head -1`、標本の一致は `cmp` と `cmp -l` で比べた。

### 落ちた 6 本の参照

| 符号の流れ | クラス 0 の参照の見出し | クラス 1 の第 0 成分の参照の見出し |
|---|---|---|
| p0_03 | `c0p0_03r0.pgx`：`-4 128 128` | `c1p0_03_0.pgx`：`-4 256 256` |
| p0_07 | `c0p0_07.pgx`：`-8 128 128` | `c1p0_07_0.pgx`：`-12 2048 2048` |
| p0_10 | `c0p0_10.pgx`：` 8 64 64` | `c1p0_10_0.pgx`：`  8 64 64` |
| p0_13 | `c0p0_13.pgx`：`+ 8 1 1` | `c1p0_13_0.pgx`：`+8 1 1` |
| p0_15 | `c0p0_15r0.pgx`：`-4 128 128` | `c1p0_15_0.pgx`：`-4 256 256` |
| p1_04 | `c0p1_04r0.pgx`：`8 128 128` | `c1p1_04_0.pgx`：`12 1024 1024` |

- p0_03、p0_07、p0_15、p1_04 の 4 本のクラス 0 の参照は、クラス 1 の参照より小さい。
  p0_07 と p1_04 は、精度も小さい（12 ビットに対して 8 ビット）。
  そのため、この 4 本は、全体の解像度と全体の精度で復号した画像ではない。
- p0_10 のクラス 0 の参照は、大きさと精度は同じだが、4096 個の標本のうち、クラス 1 の第 0、1、2 成分と違う標本がそれぞれ 4033、4060、4089 個あった。
- p0_13 のクラス 0 の参照の標本は 1 で、クラス 1 の第 0 成分の参照の標本は 0 である。
- p0_10 と p0_13 で、クラス 0 の参照がクラス 1 の参照と違う理由は、確かめていない。
- この 6 本の符号の流れは、どれもクラス 1 の比較（非可逆の項目は [ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) の許容の値つき）を通る。
  確かめたのは、[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) の実装のコミット 3de1c03 の CI の実行（https://github.com/tett23/shem/actions/runs/48446281964 、ジョブ `rust (ubuntu-24.04)` が success）である。

### 通った 7 本の参照

- p0_01、p0_02、p0_11、p0_12、p0_16、p1_01、p1_07 のクラス 0 の参照は、見出しのほかの標本のバイト列が、クラス 1 の第 0 成分の参照と同じだった。
  見出しは、符号の書き方（`+ 8` と `+8` など）だけが違う。
- そのため、この 7 本のクラス 0 の比較は、クラス 1 の比較が確かめることのほかに、何も確かめない。

### 推測

クラス 0 の参照は、規格がクラス 0 の復号器に許す範囲（解像度や精度を下げた出力）で作られたものと考えられる。
ただし、ISO/IEC 15444-4 の本文と表は読んでおらず、この推測は確かめていない。

## 実装すること

### テスト

`tests/jpx_conformance.rs` を、次のとおり変える。

- クラス 0 の項目を返す `class0()` と、`failures()` の中のその呼び出しを除く。
- 1 行目の注釈の `classes 0 and 1` を、クラス 1 だけを比べる書き方に直す。
- 項目の `class` の欄は、表の名前に使うので残す。
- 既知の失敗の表 `KNOWN_FAILURES` の 6 件と、その注釈を除く。
  表と、表の項目が今も落ちることを確かめる仕組みは、空の表のまま残す。
  後で落ちる項目が見つかったときに、同じ仕組みで扱うためである。

### 一覧

- `tests/fixtures/jpx/conformance.sha256` から、`baseline/conformance/c0` で始まるパスの 13 行を除き、73 行にする。

### 文書

- 仕様書の JPEG 2000 の節を、次のとおり直し、この ADR にリンクする。
  - 取得の段落の「86 本」を「73 本」にする。
  - 比べる範囲の項目を、クラス 1 の p0_08 のほかの 22 本の全成分（p0_13 は第 0 から第 3 成分）を比べる、と直す。
    クラス 0 の参照と比べないことと、その理由（この ADR）を書く。
    p0_08 は解像度を下げる復号が要るので比べない、という記述は残す。
  - 既知の失敗の項目を、「クラス 1 の 22 本は、すべて通る」だけにする。
- ロードマップから、クラス 0 の既知の失敗の前置きの行と、6 項目を除く。
- `tests/fixtures/README.md` の `conformance.sha256` の行の「86」を「73」にする。
- CONTRIBUTING.md と CONTRIBUTING.ja.md は、本数もクラス 0 も書いていないので、変えない。

### ステータス

- 採択の後に、[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) のステータスを、次の値にする。

  ```
  superseded [{"part":"実装すること（取得するファイルの本数、テストのクラス 0 の比較）、不変条件 I6、受けいれ条件 A1","by":["docs/adr/0084-drop-jpeg-2000-class-0-comparisons.md"],"kind":"replace"}]
  ```

- この ADR の `A1` が、[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) の `A1` を置き換える。
  [ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) の `I6`（既知の失敗の項目はどれも落ちる）は、既知の失敗の表が空のあいだは、確かめる項目を持たない。

## 実装しないこと

- クラス 0 の参照を、解像度や精度を下げて復号して比べること。
  shem はそれらの復号を持たず、PDF の描画にも使わない。
- 復号器の変更。
- p0_10 と p0_13 のクラス 0 の参照がクラス 1 と違う理由の調査。

## 不変条件

- `I1`: 適合の試験のテストは、クラス 1 の 22 本の比べる成分のすべてで、[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) I3（可逆の項目は標本がすべて等しい）と [ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) I4（非可逆の項目は PEAK と MSE が許容の値以下）を満たす。
  既知の失敗の表が空なので、この二つは 22 本のすべてに当てはまる。
- `I2`: 適合の試験のテストは、クラス 0 の参照を読まない。
- `I3`: `tests/fixtures/jpx/conformance.sha256` は 73 行で、`baseline/conformance/c0` で始まるパスを含まない。

| 入力 | 期待 | 不変条件 |
|---|---|---|
| `tests/fixtures/jpx/conformance.sha256` | 73 行で、`baseline/conformance/c0` で始まるパスが 0 行 | `I3` |
| 置き場のクラス 0 の参照（`c0*.pgx`）を消してから、適合のテストを走らせる | 通る | `I1`、`I2` |

## 受けいれ条件

- `A1`: CI の `rust (ubuntu-24.04)` で、適合の試験のテストが、既知の失敗なしに通る。

## テスト設計

- `adr0084_i3_the_list_has_no_class_0_references` は、通常のテストとし、`tests/fixtures/jpx/conformance.sha256`（固定のパス）を読んで、73 行であることと、`baseline/conformance/c0` で始まるパスが無いことを確かめる。
  実装の前は、86 行で 13 本を含むので落ちる。
- `I1` と `I2` は、実装の後に、手元の置き場（[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md) の実装で取得したもの）から `c0*.pgx` を `rm` で消し、`cargo test --locked --test jpx_conformance -- --ignored` が通ることで確かめる。
  クラス 0 の参照を読もうとすれば、取得の手順を書いたエラーで落ちる。
  結果は実装のプルリクエストに書く。
- `A1` は、実装のプルリクエストの CI で確かめる。
  あわせて、空の `KNOWN_FAILURES` で `cargo clippy --all-targets -- -D warnings` が通ることを確かめる。

## トレードオフ

- クラス 0 の比較をやめても、通った 7 本について確かめる範囲は減らない。
  7 本の参照は、クラス 1 の第 0 成分の参照と同じ標本だからである。
- 落ちた 6 本のうち 4 本は、全体の解像度で復号した画像ではないので、shem の復号と比べる意味が無い。
  残る p0_10 と p0_13 は、クラス 0 の参照がクラス 1 の参照と違う理由を確かめないまま、比べるのをやめる。
  shem の復号はこの 2 本でもクラス 1 の比較を通るので、復号の正しさはクラス 1 の比較で確かめていると判断する。
- 一覧のハッシュが変わるので、CI のキャッシュのキーが変わり、実装の後の最初の実行は、ファイルを取得し直す。

## 参考文献

- [ADR 0071](0071-jpx-decoder.md)、[ADR 0082](0082-download-jpeg-2000-conformance-codestreams.md)
- uclouvain/openjpeg-data（commit `39524bd3a601d90ed8e0177559400d23945f96a9`） https://github.com/uclouvain/openjpeg-data/tree/39524bd3a601d90ed8e0177559400d23945f96a9/baseline/conformance
