# ADR 0139: `shem rip` は、埋め込まれていないフォントで文字を描く PDF では止まり、何も公開しない

Status: superseded [{"part":"止める条件のうち、輪郭が空のグリフ、空白か見えない文字だけのコードと、非表示のオプショナルコンテンツの除外","by":["docs/adr/0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md"],"kind":"replace"},{"part":"対象にしないもののうち、埋め込んだフォントの `.notdef` で止めないこと","by":["docs/adr/0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md"],"kind":"replace"}]

## 文脈

`shem rip` は、PDF/X-4 の PDF から製版用の TIFF を作り、一組がそろったときだけ公開する（[ADR 0087](0087-planar-rip-and-tiff.md)、[ADR 0090](0090-gpu-rip-preview.md)）。
しかし、フォントが埋め込まれていない PDF では、`rip` は同梱の代替フォントで文字を描き、代替にグリフの無い文字は描かずに送る。
どちらの場合も、終了コード 0 で TIFF を公開し、標準エラーでも知らせない。
そのため、文字の欠けた版や、元と字形の違う版が、そのまま製版に回りうる。

[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) は、版を確かめる `shem separate` では警告して続けると決め、`rip` の扱いを別の ADR に残した。
本 ADR は、`rip` では警告で済ませず、エラーで止めると決める。

本 ADR では、次の二つの語を使う。

- **文字の欠け**：[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の「文字の欠けの検出」の条件に当たること。埋め込まれていないフォントのコードに代替のグリフが無く、何も描かずに送りだけを進めることをいう。
- **フォントの代替**：埋め込まれていないフォントのコードを、同梱のフォントのグリフで描くこと。

## 調査した事項

本節の事実は、コミット d188bf9 のソースと、そのソースから組んだ shem に合成した PDF/X-4 の PDF を渡した実行で確かめた。

### 今の振る舞い

次の表は、一つの文字列を描く PDF を `shem rip` に渡した結果である。
終了コード 0 の行では、どれも標準エラーに何も書かず、TIFF を公開した。

| 入力 | 終了コード | K 版 |
| --- | --- | --- |
| 埋め込まない Helvetica の `A` | 0 | 代替で描く |
| 埋め込まない Courier、グリフ名 `uni0E01`（タイ文字） | 0 | 空白 |
| 埋め込まない Helvetica の `A` と、`WinAnsiEncoding` に無いコード 0x01 | 0 | `A` だけを描く |
| 埋め込まない Japan1 の CID 34 | 0 | 代替で描く |
| 埋め込まない Japan1 の、Unicode の対応が無い CID 60000 | 0 | 空白 |
| 埋め込まない Identity の CIDFont、`ToUnicode` がタイ文字か、項目なし | 0 | 空白 |
| 埋め込まない Identity の CIDFont、`ToUnicode` なし | 1、`font program not embedded: no FontFile2` | なし |
| 埋め込まない `Symbol` | 1、`a simple Type 1 font without a FontDescriptor` | なし |
| 埋め込んだ TrueType、グリフの無いコードか CID 0 | 0 | フォントの `.notdef` を描く |
| Type3、手続きの無いグリフ | 0 | 空白 |

代替の描き方を持たないフォントは、今もエラーになる。
つまり、同じ「埋め込みが無い」という原因でも、同梱のフォントで代えられるかどうかで、止まるか黙って公開するかが分かれている。

`rip` が警告を書くのは、埋め込み網点を無視したときだけである（[src/cli/rip.rs L112-L120](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/cli/rip.rs#L112-L120)）。

### PDF/X-4 の規定と、入力規則の検査

ISO 15930-7:2010 の本文で、フォントの規定を確かめた。

- 6.5.1 は、使う文字のグリフを含むフォントの埋め込みを求める。例外は、描画モード 3 だけで使うフォントである。また、読む側には、代替のフォントではなく埋め込まれたフォントで描くことを求める。
- 6.5.2 は、文字を描く演算子が `.notdef` のグリフを参照することを禁じる。

しかし、`rip` の入力規則の検査は、6.5 のどの規則も調べない。
検査は、色、グラフィックス、色材、`ExtGState`、文書の識別の規則を集めるだけである（[src/rip_input/pdfx4.rs L78-L86](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/rip_input/pdfx4.rs#L78-L86)）。
この範囲は、三つの ADR が決めた。

- [ADR 0092](0092-verify-rip-output.md) は、調べる条項を 6.4、6.13、6.20 の一部とした。
- [ADR 0101](0101-align-pdf-x4-decisions-with-golem.md) は、規則の根拠を定め直したが、対象を [ADR 0092](0092-verify-rip-output.md) の規則に限った。
- [ADR 0103](0103-check-pdf-x4-document-identification.md) は、文書の識別の規則を足した。

三つの ADR と、もとになった[差異の調査](../research/2026-12-13-shem-pdf-x4-decision-alignment.md)には、フォントの規則を除く理由も、除くという決定も書かれていない。
[仕様書の規則の表](../specifications.md#製版ジョブの検査コマンド)にも、フォントの規則は無い。

### エラーの形と順

`rip` は、最初のエラーで止まり、`shem: <入力>: <場所>: <内容>` の一行を書いて終了コード 1 を返す（[src/cli/rip.rs L122-L125](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/cli/rip.rs#L122-L125)）。
TIFF は、全ページがそろってから書くので、途中のエラーでは何も公開しない（[src/cli/rip.rs L135-L159](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/cli/rip.rs#L135-L159)）。

エラーの順は、処理の順で決まる。
出力先の有無、ファイルの読み取り、ジョブの解析、入力規則、`plates.json` と発注条件の照合の順に調べ、その後にページを順に描く（[src/rip/pdf.rs L47-L176](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/rip/pdf.rs#L47-L176)）。
ページは一つのスレッドで番号の順に描き、一ページを描くごとに TIFF に変える。

### 同じ処理を使うもの

- `shem rip` と `shem rip-check` は、同じ `TiffJob` の処理で版を作る。`rip-check` は、描画のエラーを `rip-capability` の `unsupported` として JSON に書き、終了コード 1 を返す（[src/rip_input/check/cli.rs L726-L755](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/rip_input/check/cli.rs#L726-L755)）。
- `Session::render_separations`、`Session::render_proof_page` と wasm の分版は、同じ描画の経路を通るが、製版の設定を持たない（[src/render.rs L3156-L3189](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/render.rs#L3156-L3189)）。
- `rip_preview` は、分版済みの版から表示用の格子を作り、PDF を読まない（[src/rip_preview.rs](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/rip_preview.rs)）。

Golem と Aleph の使い方も、ソースで確かめた。

- Golem のスクリプトと CI は、`shem rip` と `rip-check` を呼ばない。使うのは、サンプルの README に書いた手作業の手順である（[surface-study](https://github.com/tett23/golem/blob/2479fd9d0bea5f9fd5aae1061eabc6d80c346a11/samples/surface-study/README.md)、[monet-catalog](https://github.com/tett23/golem/blob/2479fd9d0bea5f9fd5aae1061eabc6d80c346a11/samples/monet-catalog/README.md)）。サンプルの製版用の 4 つの PDF では、フォントの記述子の数と埋め込んだプログラムの数が一致した。
- `golem preflight` は、描画モード 3 だけで使うフォントを除き、埋め込まれていないフォントを G09019 で知らせる（[docs/diagnostics/09.md](https://github.com/tett23/golem/blob/2479fd9d0bea5f9fd5aae1061eabc6d80c346a11/docs/diagnostics/09.md)）。
- Aleph は、`shem render`、`shem cover-preview` と wasm を呼び、`rip`、`rip-check` と Rust のライブラリを使わない（[app/preview/pdf.ts](https://github.com/tett23/aleph/blob/d7cf0a1c663b5dbec24c637d5fa8a935ce129cd5/app/preview/pdf.ts)、[app/preview/finishing.ts](https://github.com/tett23/aleph/blob/d7cf0a1c663b5dbec24c637d5fa8a935ce129cd5/app/preview/finishing.ts)、[app/preview/proof/wasm.ts](https://github.com/tett23/aleph/blob/d7cf0a1c663b5dbec24c637d5fa8a935ce129cd5/app/preview/proof/wasm.ts)）。

### 試作と、今あるテスト

下の「実装すること」を手元の写しに試作し、「不変条件」の表のうち一つの PDF を `rip` か `rip-check` に渡す行で、終了コードとエラーの文面を確かめた。
成功した入力の TIFF は、試作の前とバイト単位で同じだった。

試作の上で `cargo test --locked` を動かすと、1313 件が通り、失敗は 0 件だった。
手で取得する試料が要る 1 件は、既定で飛ばした。
この試作は [ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の実装を含まない。

`rip` と `rip-check` の今あるテストは、どれも文字を描かない。
リポジトリにある 42 個の PDF の試料は、`SHEM_SYSTEM_FONT_DIRS` を空にした `render` で、代替の警告を一つも出さなかった。
したがって、代替に頼って `rip` に成功しているテストと試料は 0 件であり、直すものは無い。

## 案の比較

文字の欠けは、必ずエラーにする。
版に無い文字は印刷物でも抜け、TIFF を公開した後では、警告を読まない限り気づけないからである。

残る問いは、フォントの代替、つまり文字は欠けないが字形が変わる場合の扱いである。
次の三つの案を比べた。

| 案 | フォントの代替の扱い | 利点 | 欠点 |
| --- | --- | --- | --- |
| A. 知らせない | 今のまま描く | 変更が最も小さい | 字形の違う版を黙って公開する。`separate` が警告する入力を、製版の `rip` が見逃す |
| B. 警告して続ける | `separate` と同じ警告を書き、終了コード 0 で公開する | 今まで成功した入力が、文字の欠けを除いて失敗しない | 終了コードだけを見る呼び出し側は気づかない。埋め込みの無い同じフォントが、使う文字によって止まったり通ったりする |
| C. エラーにする | 文字の欠けと同じく、何も公開しない | 埋め込みの無いフォントで描いた版が製版に回らない。直し方も文字の欠けと同じで、フォントを埋め込めばよい | 代替の字形で構わない利用者も、PDF を作り直す必要がある |

本 ADR は案 C を採る。理由は三つある。

1. PDF/X-4 は、使うフォントの埋め込みを求め、代替での描画を認めない。`rip` は PDF/X-4 の入力だけを受けるので、代替で描けることを当てにしてよい入力が無い。
2. 字形の違いは、TIFF を元の書体と見比べないと見つからない。製版の後で見つかれば、版を作り直すことになる。版を見るためのコマンドには `separate` があり、そちらは描けた版を見せて警告する。
3. 案 B では、止まるかどうかが同梱のフォントの持つグリフで決まる。原稿に一文字足すと急に止まり、原因である埋め込みの欠落は、それまで警告でしか分からない。

## 実装すること

### 止める条件

製版の分版は、埋め込まれていないフォントのコードを描くときに次のどちらかに当たれば、エラーで止まる。

1. 文字の欠け。条件は [ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の「文字の欠けの検出」と同じで、数えないコードも同じである。
2. フォントの代替で、輪郭が空でないグリフを描く。一つのコードを複数のグリフで描くときは、そのどれかの輪郭が空でなければ当たる。

2 でも、文字の描画モードが 3（不可視）のコードと、非表示のオプショナルコンテンツの中のコードは数えない。
どちらも版に何も描かないからである。
空白のように輪郭が空のグリフも、版の画素が代替の字形によらないので、エラーにしない。

判定は、フォントを選んだときではなく、コードを描くときに行う。
リソースにあるだけのフォントや、選んだだけで使わないフォントでは止まらない。
ただし、代替を持たないフォントのエラー（`font program not embedded: no FontFile2` など）は、今のとおり、フォントを選んだときに起きる。

### 対象にしないもの

埋め込んだフォントの `.notdef` と、Type3 の手続きの無いグリフでは、[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) と同じく止めない。
版の画素は、PDF に入っているフォントのとおりだからである。
`.notdef` の参照は PDF/X-4 の 6.5.2 の違反だが、代替の問題ではなく入力規則の問題なので、「実装しないこと」に置く。

### エラーの文面と場所

エラーの内容は、当たった条件ごとに次のとおりとする。

| 条件 | 内容 |
| --- | --- |
| 1 | `no glyph for code <コード> of <BaseFont>, which is not embedded` |
| 2 | `font program not embedded: <BaseFont>` |

- `<コード>` は、文字列の中のコードのバイト列を、大文字の十六進で `<` と `>` に挟んで書く。1 バイトのコードは `<41>`、2 バイトのコードは `<0E01>` のようになる。
- `<BaseFont>` は、代替の警告と同じ書き方にする（[specifications.md の「埋め込まないフォントの代替」](../specifications.md#埋め込まないフォントの代替)）。
- 場所は、分版のほかのエラーと同じ形で、ページの番号と、文字を描く演算子のオフセットを書く。Form の中ではオブジェクトの番号も付く。

代替のフォントの名前は書かない。
そのフォントでは描かずに止まるので、利用者がすべきことは、元のフォントを埋め込むことだけだからである。

### 一つ目で止まる

エラーは、最初に当たった一つだけを書く。
順は、ページの番号、演算子、文字列の中のコードの順である。
ページは一つのスレッドで順に描くので、同じ入力では必ず同じエラーになる。

ほかのエラーとの優先順は、今の処理の順のとおりとする。

1. 引数の誤り（終了コード 64）。
2. 出力先がすでにある、ファイルを読めない、ジョブの JSON が誤っている。
3. PDF の解析と、PDF/X-4 の入力規則の違反。
4. `plates.json` の照合、発注条件、特色と出力プロファイルの照合。
5. ページごとの分版のエラー。本 ADR のエラーは、パターンなどの分版の未対応と同じく、演算子の順で先に起きたほうを書く。
6. そのページの TIFF への変換。ジョブの版名と分版した版名の不一致は、ここで見つかる。

したがって、1 ページ目の文字の欠けは、ジョブの版名の不一致より先に書かれ、2 ページ目の文字の欠けは、1 ページ目で見つかる版名の不一致より後になる。

### 終了と公開

`rip` は終了コード 1 を返し、標準出力に何も書かない。
出力先も、一時ディレクトリも残さない。
`--profile` の報告は、今の失敗と同じく、エラーの行の後に書く。
埋め込み網点の警告は、今と同じく成功したときだけ書く。

### API と `rip-check`

判定は、製版の設定を持つ分版（`Session::render_rip_page`）の描画で行う。
[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の実装が文字の欠けを検出する所で、製版の設定があれば、警告を残す代わりにエラーを返す。
これにより、次のとおりになる。

- `rip::TiffJob::render_pdf` は、`RipMode::Pdf` でも `RipMode::PdfX4` でも同じエラーを返し、TIFF を一つも返さない。どちらも製版用の TIFF を返す関数であり、「案の比較」の理由 2 と 3 は、PDF/X-4 でない PDF にも当てはまる。
- `rip-check` は、計画の `mode` によらず、同じ文面を `rip-capability` の `unsupported` として報告し、終了コード 1 を返す。再計算に依存する検査は `unverified` になる。`inputConformance` の規則と判定は変わらない。
- `Session::render_separations`、`Session::render_proof_page`、wasm、`rip_preview`、`separate`、`render` は変わらない。

当たるコードを見つける処理と、見つけたときにエラーを返す処理は分ける。
開発用のモードを後で足すときに、検出の条件を変えずに、エラーを警告に替えられるようにするためである。

型、引数、オプションと、ヘルプの文面は変えない。

### 文書

- [specifications.md](../specifications.md) の「製版コマンド」と「PDF からの製版」に、止める条件、文面、優先順を書く。「製版ジョブの検査コマンド」に、`rip-check` での報告を書く。「埋め込まないフォントの代替」と「Unicode による代替」に、製版では代替で描かずにエラーにすることを書く。
- README.md の「Produce plate TIFFs」に、埋め込まれていないフォントの文字を描く PDF はエラーになり、TIFF を公開しないことを一文で足す。README.ja.md を訳し直す。

### ほかの ADR との関係

本 ADR を採択するコミットで、次の四つの ADR のステータスを変える。
どれも、下の要素を変更の配列の末尾に足し、今ある要素を残す。

[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の「実装の位置」は、`rip` が警告を書かず、今の出力を保つと決めた。
本 ADR はこの一文を置き換える。
[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の実装が先に main に入る前提なので、ステータスは `accepted` から次の値になる。

```text
superseded [{"part":"実装の位置のうち `rip` の今の出力と標準エラーを保つこと","by":["docs/adr/0139-stop-rip-on-fonts-that-are-not-embedded.md"],"kind":"replace"}]
```

[ADR 0087](0087-planar-rip-and-tiff.md) には、製版を止める条件を一つ補う。

```text
{"part":"PDF/X-4 入力と発注条件","by":["docs/adr/0139-stop-rip-on-fonts-that-are-not-embedded.md"],"kind":"supplement"}
```

[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) と [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) は、描く経路を区別せずに、代替で描き、引けない文字は送りだけを進めると決めた。
製版に限ってこれを置き換えるので、どちらにも同じ要素を足す。

```text
{"part":"製版（`rip`）で代替のグリフを描くことと、引けない文字の送りだけを進めること","by":["docs/adr/0139-stop-rip-on-fonts-that-are-not-embedded.md"],"kind":"replace"}
```

[ADR 0090](0090-gpu-rip-preview.md) と [ADR 0101](0101-align-pdf-x4-decisions-with-golem.md) のステータスは変えない。
前者のコマンドの引数と一組での公開も、後者の入力規則とその判定も、そのまま使うからである。

## 実装しないこと

- PDF/X-4 の 6.5 の入力規則（フォントの埋め込み、`.notdef` の参照、幅の一致、エンコーディング）の検査。`inputConformance` に規則を足すには、描画されない注釈や非表示のオプショナルコンテンツも含めて適用範囲を決める必要があり、[ADR 0101](0101-align-pdf-x4-decisions-with-golem.md) の手順で別に決める。
- 埋め込んだフォントの `.notdef` と、Type3 の手続きの無いグリフの検出。
- 規格に合わない入力でも、警告して TIFF を出力する開発用のモード。後で足す可能性があり、そのときは別の ADR で決める。足すときの条件は、開発用の出力であることが画面で分かることと、出力のファイル名にも開発用の印を付けることの二つとする。それまでは、代替の版を見るだけなら `separate` を使える。
- 当たったフォントやコードの一覧の表示と、警告の追加。
- システムフォントの使用。`rip` は今も使わない。
- `separate`、`render` と wasm の振る舞いの変更。

## CLI の呼び出しとヘルプ

呼び出し構文と `shem rip --help` の文面は変えない。
2 ページ目で、埋め込まれていない Courier のタイ文字を使う PDF では、次のように書く。

```text
$ shem rip book.pdf --plates plates.json --job job.json --output plates
shem: book.pdf: page 2: offset 34: no glyph for code <41> of Courier, which is not embedded
$ echo $?
1
$ ls plates
ls: plates: No such file or directory
```

埋め込まれていない Helvetica の `A` を描く PDF では、次のように書く。

```text
$ shem rip book.pdf --plates plates.json --job job.json --output plates
shem: book.pdf: page 1: offset 34: font program not embedded: Helvetica
$ echo $?
1
```

## 不変条件

「当たるコード」は、「止める条件」の 1 か 2 に当たるコードを指す。

- `I1`: どれかのページに当たるコードがあれば、`render_pdf` はエラーを返し、`rip` は終了コード 1 で終わり、標準出力は空で、出力先を作らず、一時ディレクトリを残さない。
- `I2`: 特色の無い PDF に当たるコードが一つも無く、`render_pdf` が成功するとき、TIFF の集合とバイト列は、同じ出力プロファイルを渡した `Session::render_separations` の版を `TiffJob::encode_page` で変えたものに等しい。
- `I3`: 処理の順で最初のエラーが当たるコードのとき、エラーは、ページ、演算子、コードの順で最初の当たるコードの場所と、その条件の文面を持つ一行である。
- `I4`: 同じ PDF、ジョブ、`plates.json` で、`RipMode::Pdf` と `RipMode::PdfX4` がともに入力の照合を通るとき、`render_pdf` の二つの結果と、`rip-check` の `rip-capability` の理由は、当たるコードについて同じ文面になる。
- `I5`: 当たるコードの有無は、`rip-check` の `inputConformance` を変えない。
- `I6`: `render_separations` と `separate` は、当たるコードがあっても成功する。

期待の「条件 1」と「条件 2」は、「止める条件」のその番号に当たり、対応する文面のエラーで止まることを指す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 文字の無いページ | 成功、空白の版 | `I2` |
| 埋め込まない Helvetica を選ぶだけで、文字を描かない | 成功 | `I2` |
| 埋め込まない Helvetica の空白だけ | 成功、空白の版 | `I2` |
| 埋め込まない Helvetica の `A` | 条件 2 | `I1`, `I3`, `I4`, `I6` |
| 埋め込まない Courier のタイ文字 | 条件 1、`<41>` | `I1`, `I3`, `I4`, `I6` |
| 埋め込まない Helvetica の `A` とコード 0x01 をこの順に | 条件 2 | `I3` |
| 埋め込まない Helvetica のコード 0x01 だけ | 条件 1、`<01>` | `I3` |
| 埋め込まない Japan1 の CID 34 と、CID 60000 | それぞれ、条件 2 と、条件 1 の `<EA60>` | `I1`, `I3` |
| 埋め込まない Identity の CIDFont、`ToUnicode` がタイ文字か、項目なし | 条件 1 | `I1`, `I3` |
| 埋め込まない Identity の CIDFont、`ToUnicode` が `A` | 条件 2 | `I1`, `I3` |
| 埋め込まないフォントの U+200B だけ | 成功 | `I2` |
| 描画モード 3 の `A` とタイ文字、非表示のオプショナルコンテンツのタイ文字 | 成功 | `I2` |
| 描画モード 7（クリップだけ）の `A` と、タイ文字 | それぞれ、条件 2 と、条件 1 | `I1` |
| 埋め込んだフォントの `.notdef`、Type3 の手続きの無いグリフ | 成功 | `I2` |
| Form の中のタイ文字 | 条件 1、Form のオブジェクトの番号つき | `I3` |
| 1 ページ目は埋め込んだフォント、2 ページ目にタイ文字 | 条件 1、`page 2`、1 ページ目の TIFF も無い | `I1`, `I3` |
| タイ文字の後にパターン | 条件 1 | `I3` |
| パターンの後にタイ文字 | パターンのエラー | `I1`, `I3` |
| タイ文字があり、`plates.json` のハッシュが違うか、出力先がすでにある | 今のエラー。すでにある出力先は変えない | `I3` |
| タイ文字があり、ジョブに K の版が無い | 1 ページ目のタイ文字なら条件 1、2 ページ目なら版名の不一致 | `I3` |
| タイ文字のある PDF を `mode` が `pdf` と `pdfx4` の計画で `rip-check` に渡す | 終了 1、`rip-capability` が `unsupported`、`inputConformance` は `pdfx4` のとき `satisfied` | `I4`, `I5` |

## 受けいれ条件

- `A1`: `cargo test` で、上の不変条件のテストが通る。
- `A2`: `cargo test` で、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)、[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md)、[ADR 0087](0087-planar-rip-and-tiff.md)、[ADR 0090](0090-gpu-rip-preview.md)、[ADR 0092](0092-verify-rip-output.md)、[ADR 0101](0101-align-pdf-x4-decisions-with-golem.md)、[ADR 0137](0137-write-separation-plates-per-page.md)、[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の今あるテストが、期待する値を変えずに通る。

## テスト設計

テストは、合成した PDF/X-4 の PDF と `fixture_profile()` を使い、機械のフォントに頼らない。
`rip` のテストは `tests/rip/rip_cli.rs` に、`render_pdf` と比べるテストは `src/rip/tests.rs` に、`rip-check` のテストは `src/rip_input/check/cli/tests.rs` に置く。

- `adr0139_i1_a_font_that_is_not_embedded_publishes_nothing`: 境界の表の `I1` の行を `rip` に渡し、終了コード、空の標準出力と、親ディレクトリに入力のファイルだけが残ることを確かめる。
- `adr0139_i2_other_text_keeps_the_same_tiffs`: 境界の表の `I2` の行で、`render_pdf` の TIFF を、`render_separations` と `encode_page` から作ったものとバイト単位で比べる。
- `adr0139_i3_the_first_code_is_reported`: 境界の表の `I3` の行で、標準エラーの一行の全体を比べる。
- `adr0139_i4_i5_modes_and_rip_check_agree`: `render_pdf` の二つのモードのエラーと、二つの `mode` の計画の `rip-check` の理由を比べる。`inputConformance` は、当たるコードのある PDF と、同じ文字を埋め込んだフォントで描く PDF とで、各規則の ID と判定を比べる。
- `adr0139_i6_separations_still_draw_substitutes`: `A` とタイ文字の PDF で、`render_separations` と `separate` が成功し、`separate` が [ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の警告を書くことを確かめる。
- `A1` と `A2` は、CI の `cargo test --locked` の成否で確かめる。

## トレードオフ

今まで成功した `rip` の一部が失敗する。
対象は埋め込みの無いフォントで文字を描く PDF だけで、その PDF は PDF/X-4 の規定にも合わない。
利用者は、フォントを埋め込んで PDF を作り直すか、文字をアウトラインに変える必要がある。

エラーは一つ目で止まるので、埋め込みの無いフォントが複数あると、直して動かし直すたびに次の一つが見つかる。
`separate` を先に動かせば、代替したフォントと文字の欠けたフォントを一度に確かめられる。

`A` のような描ける文字が先にあると、エラーは条件 2 の文面になり、後ろに代替でも描けない文字があることは分からない。
直し方はどちらも同じなので、全体を調べてから文面を選ぶ処理は足さない。

埋め込みの無いフォントを空白だけに使う PDF は、PDF/X-4 の 6.5.1 に反するが、`rip` は通す。
版の画素に影響しない違反は、入力規則の検査を足すときに扱う。

埋め込んだフォントにグリフの無い文字は、`.notdef` の形で版に描かれ、公開される。
`.notdef` が空白のフォントでは文字が抜けて見えるので、6.5.2 の検査を足すまでは、入稿前の PDF の検査で見つける必要がある。

Unicode の文字列が分からない制御コードなど、元のフォントでも何も描かないコードで止まることがある。
[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) では余分な警告で済むが、本 ADR では止まるので、フォントを埋め込む必要がある。

## 参考文献

- [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)：埋め込まないフォントの代替。
- [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md)：Unicode による代替。
- [ADR 0087](0087-planar-rip-and-tiff.md)：PDF からの製版と TIFF。
- [ADR 0090](0090-gpu-rip-preview.md)：`shem rip` のコマンド。
- [ADR 0092](0092-verify-rip-output.md)、[ADR 0101](0101-align-pdf-x4-decisions-with-golem.md)、[ADR 0103](0103-check-pdf-x4-document-identification.md)：`rip-check` と PDF/X-4 の入力規則。
- [ADR 0137](0137-write-separation-plates-per-page.md)、[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md)：`shem separate` と、その警告。
- ISO、[ISO 15930-7:2010](https://www.iso.org/standard/55843.html)、6.5.1、6.5.2。[差異の調査](../research/2026-12-13-shem-pdf-x4-decision-alignment.md)が参照したものと SHA-256 が同じ本文で確かめた。
