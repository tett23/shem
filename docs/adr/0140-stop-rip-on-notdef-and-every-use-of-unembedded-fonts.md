# ADR 0140: `shem rip` は、`.notdef` を使う PDF と、埋め込まれていないフォントを空白や非表示の内容だけに使う PDF でも止まる

Status: superseded [{"part":"不変条件 I2 のうち、rip の TIFF が separate と同じ計算の版と一致する条件","by":["docs/adr/0151-paint-rip-plates-by-pixel-centers-without-dropouts.md"],"kind":"replace"}]

## 文脈

`shem rip` は PDF/X-4 の PDF だけを受けるが、PDF/X-4 のフォントの規定に反する PDF のうち三種類を、何も知らせずに通す。

- 埋め込んだフォントの `.notdef` を使う PDF。
- 埋め込まれていないフォントを、空白だけに使う PDF。
- 埋め込まれていないフォントを、非表示のオプショナルコンテンツの中だけで使う PDF。

[ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) は、埋め込まれていないフォントで文字を描く PDF を止めると決め、この三つを対象から外した。
後の二つを外した理由は、版の画素が変わらないことである。
`.notdef` を外した理由は、代替の問題ではなく入力規則の問題だということである。

しかし、製版では、規格に反する入力をエラーにするのが指示者の方針である。
指示者は、`.notdef` を使う PDF と、埋め込まれていないフォントを空白だけに使う PDF を止めると決めた。
本 ADR は、その条件と文面を定め、残る非表示の内容と不可視の文字の扱いを、規格の範囲に合わせて決める。

本 ADR では、次の三つの語を使う。

- **`.notdef`**：フォントが、対応するグリフの無いコードのために持つグリフ。形はフォントが決め、豆腐（字の無いことを示す四角）のことも、輪郭が空のこともある。
- **不可視の文字**：文字の描画モード 3 で示した文字。
- **非表示の内容**：文書の既定の設定で見えないオプショナルコンテンツの中の内容。

## 調査した事項

断りの無い限り、本節の事実は、コミット 3d2c4e4 のソースと、そのソースの写しに「実装すること」を試作した shem の実行で確かめた。

### PDF/X-4 の規定

ISO 15930-7:2010 の本文で、規定の範囲と例外を確かめた。

| 条項 | 内容 |
| --- | --- |
| 6.5.1 | 使う文字すべてについて、フォントの埋め込みを求める。例外は、描画モード 3 だけに使うフォントである。空白の例外は無い |
| 6.5.2 | どの内容ストリームの文字を描く演算子からも、`.notdef` を参照することを禁じる。描画モードの例外は無い |
| 6.24 | 6.5 の要件を、描かれないものも含めて、すべてのオプショナルコンテンツのフォントに当てはめる |
| 6.1.3、6.2 | ページの内容と、注釈のうち `TrapNet` と `PrinterMark` の外観を、印刷する要素とする。ほかの注釈の外観には、第 6 条の要件を当てはめない |

したがって、非表示の内容の `.notdef` と、非表示の内容だけに使う埋め込まれていないフォントは、どちらも違反である。

### 今の判定

埋め込まれていないフォントの判定は、コードごとに代替のグリフを調べ、次の表のとおりに分ける（[src/render.rs L1116-L1125](https://github.com/tett23/shem/blob/3d2c4e41cd67be98809156021a925989c26d4baf/src/render.rs#L1116-L1125)）。
不可視の文字と非表示の内容は、表の前に除く。

| 代替のグリフ | 今の `rip` |
| --- | --- |
| 無い。Unicode の文字列が空白か見えない文字だけ | 通す |
| 無い。それ以外 | 止まる。`no glyph for code <コード> of <BaseFont>, which is not embedded` |
| 輪郭が空 | 通す |
| 輪郭がある | 止まる。`font program not embedded: <BaseFont>` |

非表示の内容も、`rip` は見える内容と同じに解釈し、塗ることだけを省く（[src/render.rs L692-L744](https://github.com/tett23/shem/blob/3d2c4e41cd67be98809156021a925989c26d4baf/src/render.rs#L692-L744)）。
[ADR 0074](0074-optional-content.md) が、隠した内容の壊れた演算子も、見えるときと同じエラーにすると決めたからである。
そのため、判定を非表示の内容に広げるのに、新しい走査は要らない。

埋め込んだフォントの `.notdef` は、コードから求めたグリフの番号（GID）で見分けられる。
shem は、Type3 を除くどの種類のフォントプログラムでも、`.notdef` を GID 0 に置く。

| フォント | GID 0 になるコード |
| --- | --- |
| 単純フォントの TrueType と CFF | エンコーディングでグリフの決まらないコードと、`.notdef` を割り当てたコード |
| 単純フォントの Type 1 | `.notdef` を割り当てたコードと、グリフ名が `CharStrings` に無いコード。プログラムの中の順によらず `.notdef` を GID 0 に置く（[src/font/type1/program.rs L309-L317](https://github.com/tett23/shem/blob/3d2c4e41cd67be98809156021a925989c26d4baf/src/font/type1/program.rs#L309-L317)） |
| CIDFont | CID 0、`CIDToGIDMap` が 0 に写す CID、CMap の定めるどの CID にもグリフが無く CID 0 に落ちるコード（[src/font.rs L1380-L1387](https://github.com/tett23/shem/blob/3d2c4e41cd67be98809156021a925989c26d4baf/src/font.rs#L1380-L1387)） |

`Identity-H` のフォントにグリフの無い CID は、`.notdef` に落ちずに、今も `glyph 65520 is not in the font` のようなエラーで止まる。

### 試作の結果

試作した shem の `rip` に、合成した PDF/X-4 の PDF を渡した。
終了コード 1 の行では何も公開せず、終了コード 0 の行では、標準エラーに何も書かずに 4 版の TIFF を公開した。

| 入力 | 終了コード | 内容 |
| --- | --- | --- |
| 埋め込んだ単純フォント（TrueType、CFF、Type 1）の、グリフの無いコード | 1 | `code <01> of ABCDEF+Lib selects the .notdef glyph` など |
| 上の CFF の `.notdef` の輪郭を空にしたもの | 1 | 同じ形 |
| 埋め込んだ CIDFont の CID 0 と、`CIDToGIDMap` が 0 に写す CID | 1 | `code <0000> of ABCDEF+LibC selects the .notdef glyph` |
| CID 0 を、描画モード 3、描画モード 7（クリップだけ）、非表示の区間、非表示の Form で | 1 | 同上 |
| 埋め込んだ CMap で、CID にグリフの無いコードと、対応の無いコード | 1 | `code <0042> of …`、`code <0044> of …` |
| 埋め込んだ CMap の `notdefrange` が、実在するグリフに写すコード | 0 | |
| Type3 の手続きの無いコード | 0 | |
| Type3 の手続きの中の CID 0。その Type3 を描画モード 0 と 3 で | 1 と 0 | モード 0 は、CID 0 の内容 |
| `PrinterMark` と `Stamp` の注釈の外観の中の CID 0 | 1 | CID 0 の内容 |
| `Popup` の注釈と、`OC` で非表示の `PrinterMark` の外観の中の CID 0 | 0 | |
| 埋め込まない Helvetica の空白 | 1 | `font program not embedded: Helvetica` |
| 埋め込まない Helvetica の空白と `A` を、非表示の区間で | 1 | 同上 |
| 埋め込まない Courier のタイ文字を、非表示の区間で | 1 | `no glyph for code <41> of Courier, which is not embedded` |
| 埋め込まない Helvetica の、不可視の空白、不可視で非表示の `A`、選択だけ | 0 | |

`rip-check` は、`mode` が `pdf` と `pdfx4` の計画のどちらでも、`.notdef`（見えるもの、不可視、非表示）と、埋め込まない Helvetica の空白（見えるもの、非表示）を、`rip-capability` の `unsupported` とした。
理由は `rip` のエラーと同じ文面で、終了コードは 1、`inputConformance` の集約は `satisfied` だった。
`separate` と `render` は、CID 0（見えるもの、不可視、非表示）と、非表示の空白の PDF を、今と同じく終了コード 0 で書いた。

試作の上で `cargo test --locked` を動かすと、1324 件が通り、失敗は 0 件だった。
手で取得する試料が要る 1 件は、既定で飛ばした。
この実行の前に、「テスト設計」に挙げる四つの行の期待を、成功からエラーに変えた。

### 手元の PDF への影響

手元の Golem などのリポジトリにある 155 個の PDF を、`.notdef` と埋め込まれていないフォントの使用を記録する試作の `render` で描いた。
不可視の文字と非表示の内容も記録した。

- 138 個は、最後のページまで描けた。このうち 6 個が `.notdef` を使っていた。どれも描画モード 0 で、見える内容だった。不可視か非表示の `.notdef` と、埋め込まれていないフォントを使う PDF は無かった。
- 14 個は、暗号化、文書の破損や未対応の内容のために途中でエラーになり、確かめていない。
- 3 個は、制限時間内に描き終わらなかった。コンテンツストリームの `Identity-H` のコードを数え、0000 が一つも無いことを確かめた。

`.notdef` を使う 6 個を試作の `rip` に渡すと、どれも `.notdef` を調べる前に、入力規則の違反で止まった。
入力規則の検査は変えていないので、この 6 個は今の `rip` でも通らない。

| PDF | 個数 | `.notdef` を選ぶコードの数 | 止まった規則 |
| --- | --- | --- | --- |
| InDesign が書いた調査用の PDF | 3 | 1、4、63 | `pdfx4-declaration` |
| Golem が組んだ書籍と戯曲 | 3 | 1、22、118 | `output-intents` |

したがって、確かめた PDF の中に、本 ADR のために新しく止まるものは無い。

戯曲の PDF の `.notdef` は、輪郭が空だった。
ページの上では空白に見え、`.notdef` を使っていることは分からない。

### 組版ソフトウェアの扱い

InDesign と Golem は、`.notdef` を使う PDF を PDF/X-4 として書かない。
InDesign は、PDF/X-4 の宣言を外して書き出す（[golem の調査の E-01、E-02](https://github.com/tett23/golem/blob/112aa36af0e0211e56ce1753b8b8736153a478f1/docs/golem-pdf/research/pdf-x-4-indesign-decisions.md)）。
Golem 0.1.0-rc4 は、出力インテントを指定した組版で、フォントに無い文字をエラーにして PDF を書かない（[golem-pdf ADR 0019](https://github.com/tett23/golem/blob/112aa36af0e0211e56ce1753b8b8736153a478f1/docs/golem-pdf/adr/0019-meet-the-pdf-x-4-readings-of-0017-in-golem-output.md)）。

一方で、U+25A1（□）を使う原稿は、同じ指定で PDF になり、その PDF は試作の `rip` も通った。
□ は、フォントが持つ実在のグリフだからである。

## 案の比較

埋め込んだフォントの `.notdef` の扱いとして、次の三つを比べた。

| 案 | 内容 | 利点 | 欠点 |
| --- | --- | --- | --- |
| A. エラーにする | 何も公開しない | 規格に反する入力をエラーにする方針のとおりになる。字の欠けた版が製版に回らない | 豆腐を意図して `.notdef` で描いた PDF も止まる |
| B. 警告して通す | 終了コード 0 で公開し、標準エラーに書く | `.notdef` で描いた豆腐を通せる | 規格に反する入力を通す。標準エラーを読まない呼び出し側は、字の欠けに気づかない |
| C. ジョブで明示したときだけ通す | 既定ではエラーにし、`job.json` の指定で通す | 意図の有無を機械で判定できる | 指定すれば規格に反する入力を通す。同じ PDF の意図しない `.notdef` も通る。ジョブの形式の変更が要る |

本 ADR は案 A を採る。理由は三つある。

1. 6.5.2 の違反であり、ほかの入力規則の違反と扱いを分ける理由が無い。
2. 意図した豆腐と、フォントに無い文字がたまたま `.notdef` になったものを、PDF から区別できない。後者は文字の欠けである。`.notdef` の輪郭が空のフォントでは、版を目で見ても欠けに気づけない。
3. 豆腐は、`.notdef` を使わずに描ける。フォントが持つ四角の文字か、パスの図形を使えば、規格に合う PDF になる。止めても、描けなくなるものは無い。

## 実装すること

### 止める条件

製版の分版は、示したコードが次の表のどれかに当たれば、エラーで止まる。
一つのコードでは、上の行を先に調べる。

| 条件 | 当たるコード | 内容 |
| --- | --- | --- |
| 1 | 埋め込んだフォントで、GID が 0 である | `code <コード> of <BaseFont> selects the .notdef glyph` |
| 2 | 埋め込まれていないフォントで、代替にグリフが無い。Unicode の文字列が分からないか、空白でも見えない文字でもない文字を含む | `no glyph for code <コード> of <BaseFont>, which is not embedded` |
| 3 | 埋め込まれていないフォントの、2 に当たらないすべてのコード | `font program not embedded: <BaseFont>` |

条件 2 と 3 の文面は、[ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) の二つの条件と同じである。
グリフの無い空白のコードを条件 3 に入れるのは、`no glyph` と書くと、見える文字が欠けたと読めるからである。
条件 1 の文面にコードを書くのは、フォントに無い文字を PDF から探す手がかりになるからである。

GID の求め方は、今の描画と同じである。
条件 1 では、`.notdef` の輪郭が空かどうかと、コードの Unicode の文字列が空白かどうかを問わない。
条件 1 の判定は、グリフの輪郭を読む前に行う。

次のものは条件 1 に当たらない。

- CMap の `notdefchar` か `notdefrange` が、GID 0 でないグリフに写したコード。選ぶのは `.notdef` ではなく、フォントの別のグリフだからである。
- Type3 フォントの、手続きの無いコード。Type3 は `.notdef` のグリフを持たないからである。

コードを一つも示さない使い方では止まらない。
フォントを選んだだけのとき、空文字列、`TJ` の数値だけの配列がこれに当たる。

### 不可視の文字

不可視の文字は、条件 1 では数え、条件 2 と 3 では数えない。
6.5.1 は描画モード 3 だけに使うフォントを除くが、6.5.2 にはその例外が無いからである。

条件 2 と 3 で除くのは、フォントではなくコードである。
同じフォントをほかの描画モードでも使えば、そのコードで止まるので、6.5.1 の例外と同じ結果になる。

### 非表示の内容

非表示の内容は、三つの条件のどれでも、見える内容と同じに数える。
理由は二つある。

1. 6.24 は、描かれないオプショナルコンテンツのフォントにも 6.5 を当てはめる。レイヤーは、表示の設定を変えて別の版を作るために使うものなので、今の設定で版に出ないことは、違反でない理由にならない。
2. `rip` は、非表示の内容の壊れた演算子を、すでにエラーにしている。フォントの違反だけを見逃すと、扱いがそろわない。

[ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) が非表示の内容を除いた理由は、版に何も描かないことだった。
本 ADR は、版の画素ではなく規格の範囲を基準にするので、この除外をやめる。

### 検査の範囲

三つの条件は、`rip` が版を描くために解釈する内容だけを調べる。
そのため、次の場所にある違反は見つけない。

- 描かない注釈の外観。`Popup`、`OC` で非表示の注釈、選ばれていない状態の外観などである。
- どこからも `Do` で呼ばれない Form と、選ばれない Type3 の手続き。
- 描画モード 3 か 7 で示した Type3 のコードの手続き。

このうち少なくとも、`OC` で非表示の `TrapNet` と `PrinterMark` の外観と、描画モード 3 か 7 の Type3 の手続きは、6.5 の対象である。
PDF 全体の適合を確かめるには、プリフライトの検査が別に要る。

逆に、`rip` が描く注釈の外観は、6.2 が第 6 条の対象から外すもの（`Stamp` など）でも調べる。
`rip` はその外観を版に描くので、字の欠けや代替の字形が、ページの内容と同じに版へ出るからである。

### 順、場所と公開

エラーの場所の書き方、最初の一つだけを書くこと、終了コードと公開の扱いは、[ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) のとおりとする。
`<コード>` と `<BaseFont>` の書き方も同じである。`<BaseFont>` には、サブセットの接頭辞（`ABCDEF+`）も含める。

ほかのエラーとの優先順も、[ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) の「一つ目で止まる」のとおりとする。
条件 1 のエラーは、条件 2 と 3 と同じく、ページごとの分版のエラーである。
入力規則の違反があれば、そちらを先に書く。

### API と `rip-check`

`rip::TiffJob::render_pdf` は、`RipMode::Pdf` でも `RipMode::PdfX4` でも同じエラーを返す。
`rip-check` は、計画の `mode` によらず、同じ文面を `rip-capability` の `unsupported` として報告し、終了コード 1 を返す。
`inputConformance` の規則と判定は変えない。

`separate`、`render`、wasm、`Session::render_separations` と `Session::render_proof_page` は変えない。
これらは PDF/X-4 でない PDF も受け、6.5 を守る前提が無いからである。
[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) の `separate` の警告の条件も、そのまま使う。

型、引数、オプションと、ヘルプの文面は変えない。

### 文書

- [specifications.md](../specifications.md) の「製版で止める文字」に、三つの条件、不可視の文字と非表示の内容の扱い、検査の範囲を書く。`separate` の警告の節の、`rip` に触れる一文を直す。
- README.md の「Produce plate TIFFs」に、`.notdef` と、埋め込まれていないフォントの空白でも止まることを書く。続けて、豆腐を描くには、フォントが持つ □（U+25A1）などの文字か、パスの図形を使うことを一文で書く。README.ja.md を訳し直す。

### ほかの ADR との関係

本 ADR を採択するコミットで、[ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) のステータスを `accepted` から次の値に変える。

```text
superseded [{"part":"止める条件のうち、輪郭が空のグリフ、空白か見えない文字だけのコードと、非表示のオプショナルコンテンツの除外","by":["docs/adr/0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md"],"kind":"replace"},{"part":"対象にしないもののうち、埋め込んだフォントの `.notdef` で止めないこと","by":["docs/adr/0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md"],"kind":"replace"}]
```

[ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md) のステータスは変えない。
`separate` の決まりは残り、`rip` に関する部分は [ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) がすでに置き換えたからである。

## 実装しないこと

- 豆腐を描くための機能。Golem で豆腐を描く emet は、Golem の側で別に作る。本 ADR の決定は、それを前提にしない。
- `.notdef` を通す指定。
- PDF/X-4 の 6.5 の規則を `inputConformance` に足すこと。[ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) と同じく、別に決める。
- `rip` が解釈しない内容の走査。
- Type3 の手続きの無いグリフの検出。
- 規格に合わない入力でも TIFF を出力する開発用のモード。条件は [ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) の「実装しないこと」のとおりである。

## CLI の呼び出しとヘルプ

呼び出し構文と、`shem rip --help` と `shem rip-check --help` の文面は変えない。
埋め込んだフォントの `.notdef` を使う PDF では、次のように書く。

```text
$ shem rip book.pdf --plates plates.json --job job.json --output plates
shem: book.pdf: page 2: offset 26: code <0000> of ABCDEF+LibC selects the .notdef glyph
$ echo $?
1
$ ls plates
ls: plates: No such file or directory
```

埋め込まれていない Helvetica を空白だけに使う PDF では、次のように書く。

```text
$ shem rip blank.pdf --plates plates.json --job job.json --output plates
shem: blank.pdf: page 1: offset 23: font program not embedded: Helvetica
$ echo $?
1
```

## 不変条件

「当たるコード」は、「止める条件」の 1 から 3 のどれかに当たるコードを指す。

- `I1`: `rip` が解釈する内容に当たるコードがあれば、`rip` は終了コード 1 で終わり、標準出力は空で、出力先を作らず、一時ディレクトリを残さない。
- `I2`: 特色の無い PDF に当たるコードが一つも無く、`render_pdf` が成功するとき、TIFF の集合とバイト列は、同じ出力プロファイルを渡した `Session::render_separations` の版を `TiffJob::encode_page` で変えたものに等しい。
- `I3`: 処理の順で最初のエラーが当たるコードのとき、標準エラーは、ページ、演算子、コードの順で最初の当たるコードの場所と、その条件の内容を持つ一行である。
- `I4`: 同じ PDF、ジョブ、`plates.json` で、`RipMode::Pdf` と `RipMode::PdfX4` がともに入力の照合を通るとき、`render_pdf` の二つのエラーと、`rip-check` の `rip-capability` の理由は、当たるコードについて同じ文面になる。
- `I5`: 内容を非表示の区間に入れても、当たるコードと条件は変わらない。
- `I6`: `separate` は、当たるコードがあっても、それを理由に失敗せず、`.notdef` の警告を書かない。

期待の「条件 1」から「条件 3」は、「止める条件」のその番号に当たり、対応する文面のエラーで止まることを指す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 文字の無いページ | 成功 | `I2` |
| 埋め込んだフォントの、グリフのある文字だけ | 成功 | `I2` |
| 埋め込まない Helvetica を選ぶだけ、空文字列、`TJ` の数値だけ | 成功 | `I2` |
| 埋め込んだ単純フォントの TrueType、CFF、Type 1 の、グリフの無いコード一つ | 条件 1、2 桁のコード | `I1`, `I3` |
| 埋め込んだ TrueType の `A` の後に、グリフの無いコード | 後のコードで条件 1 | `I3` |
| 輪郭が空の `.notdef` | 条件 1 | `I1` |
| CID 0 と、`CIDToGIDMap` が 0 に写す CID | 条件 1、4 桁のコード | `I1`, `I3`, `I4`, `I6` |
| 埋め込んだ CMap の、CID にグリフの無いコードと、対応の無いコード | 条件 1、CID ではなく元のコード | `I3` |
| 埋め込んだ CMap の `notdefrange` が、実在するグリフに写すコード | 成功 | `I2` |
| `Identity-H` の、フォントにグリフの無い CID | 今の `glyph N is not in the font` のエラー | `I1` |
| CID 0 を、描画モード 3 と 7 で | 条件 1 | `I1` |
| CID 0 を、非表示の区間と、非表示の Form で | 条件 1 | `I1`, `I5`, `I6` |
| 埋め込まない Helvetica の空白一つ | 条件 3 | `I1`, `I3`, `I4`, `I6` |
| 埋め込まないフォントの U+200B だけ | 条件 3 | `I1`, `I3` |
| 埋め込まない Helvetica の空白と `A`、Courier のタイ文字を、それぞれ非表示の区間で | 順に、条件 3、条件 3、条件 2 | `I1`, `I5` |
| 埋め込まない Helvetica の `A` を、描画モード 3 で、見える区間と非表示の区間に | 成功 | `I2`, `I5` |
| 埋め込まない Helvetica の空白を、描画モード 3 と 0 で一度ずつ | 描画モード 0 のコードで条件 3 | `I3` |
| CID 0 の後に、埋め込まない Helvetica の空白。その逆の順 | 条件 1。逆の順では条件 3 | `I3` |
| Type3 の手続きの無いコード | 成功 | `I2` |
| Type3 の手続きの中の CID 0。その Type3 を描画モード 0 と 3 で | 条件 1。描画モード 3 では成功 | `I1`, `I2` |
| `PrinterMark` と `Stamp` の外観の中の CID 0 | 条件 1 | `I1` |
| `Popup` の外観と、`OC` で非表示の `PrinterMark` の外観の中の CID 0 | 成功 | `I2` |
| 1 ページ目は埋め込んだフォントの `A`、2 ページ目に CID 0 | 条件 1、`page 2`、1 ページ目の TIFF も無い | `I1`, `I3` |
| CID 0 があり、`output-intents` の違反もある | `output-intents` の違反 | `I3` |

## 受けいれ条件

- `A1`: `cargo test` で、上の不変条件のテストが通る。
- `A2`: `cargo test` で、「テスト設計」に挙げたテストのほかの今あるテストが、期待する値を変えずに通る。

## テスト設計

テストは、合成した PDF/X-4 の PDF と `fixture_profile()` を使い、機械のフォントに頼らない。
入力は、[ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) のテストが使う `tests/common/production_text.rs` に足す。

同じファイルの今ある四つの行は、期待を成功からエラーに変える。

| 今の行 | 新しい期待 |
| --- | --- |
| `spaces` | 条件 3 |
| `a zero width space` | 条件 3 |
| `the .notdef of an embedded font` | 条件 1 |
| `a hidden layer` | 条件 2 |

不変条件の変わった今のテストは、名前を本 ADR の番号に付け直す。

| 今の名前 | 新しい名前 | 確かめること |
| --- | --- | --- |
| `adr0139_i1_a_font_that_is_not_embedded_publishes_nothing` | `adr0140_i1_a_font_violation_publishes_nothing` | 終了コード、空の標準出力と、親ディレクトリに残るファイル |
| `adr0139_i2_other_text_keeps_the_same_tiffs` | `adr0140_i2_other_text_keeps_the_same_tiffs` | TIFF のバイト列 |
| `adr0139_i3_the_first_code_is_reported` | `adr0140_i3_the_first_code_is_reported` | 標準エラーの一行の全体 |
| `adr0139_i4_i5_modes_and_rip_check_agree` | `adr0139_i5_adr0140_i4_modes_and_rip_check_agree` | 空白と `.notdef` の PDF を入力に足し、二つのモードと `rip-check` の理由を比べる |

次のテストを足す。

- `adr0140_i5_hidden_content_is_checked_as_visible`: 境界の表の `I5` の行の文字列を、そのままと非表示の区間とで `render_pdf` に渡し、成否とエラーの内容が、場所を除いて同じことを確かめる。
- `adr0140_i6_separations_accept_notdef`: 境界の表の `I6` の行を `separate` に渡し、終了コード 0 と、警告の行に `.notdef` のものが無いことを確かめる。

`A1` と `A2` は、CI の `cargo test --locked` の成否で確かめる。

## トレードオフ

今まで成功した `rip` の一部が失敗する。
その中には、版の画素に影響の無い理由で止まるものがある。
埋め込まれていないフォントを空白だけに使う PDF、不可視の文字の層に `.notdef` のある PDF、使わないレイヤーに違反のある PDF である。
利用者は、フォントを埋め込むか、当たる文字を取り除いて PDF を作り直す必要がある。

空白、不可視の文字と非表示の内容は、PDF の表示から場所を探しにくい。
手がかりは、エラーが示すページ、オフセット、コードとフォントの名前である。

エラーは一つ目で止まるので、違反が複数あると、直して動かし直すたびに次の一つが見つかる。
この点は [ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md) と同じである。

`.notdef` で豆腐を描いた PDF は、作り直しが要る。
代わりの描き方は、「案の比較」の理由 3 のとおりである。

`rip` が通ることは、6.5 に適合することの証明にならない。
「検査の範囲」に挙げた場所の違反は、`rip` では見つからない。

## 参考文献

- [ADR 0139](0139-stop-rip-on-fonts-that-are-not-embedded.md)：埋め込まれていないフォントで文字を描く PDF を止める決定。
- [ADR 0138](0138-warn-of-substitutes-and-missing-glyphs-in-separate.md)：`separate` の警告と、空白か見えない文字の定義。
- [ADR 0074](0074-optional-content.md)：オプショナルコンテンツと、非表示の内容の解釈。
- [ADR 0075](0075-type3-fonts.md)、[ADR 0076](0076-stored-annotation-appearances.md)：Type3 の手続きと、注釈の外観。
- [ADR 0092](0092-verify-rip-output.md)、[ADR 0101](0101-align-pdf-x4-decisions-with-golem.md)：`rip-check` と PDF/X-4 の入力規則。
- [golem-pdf ADR 0019](https://github.com/tett23/golem/blob/112aa36af0e0211e56ce1753b8b8736153a478f1/docs/golem-pdf/adr/0019-meet-the-pdf-x-4-readings-of-0017-in-golem-output.md)：`.notdef` を描く PDF を PDF/X-4 として書かない決定。
- [golem の InDesign の調査](https://github.com/tett23/golem/blob/112aa36af0e0211e56ce1753b8b8736153a478f1/docs/golem-pdf/research/pdf-x-4-indesign-decisions.md)：E-01、E-02。
- ISO、[ISO 15930-7:2010](https://www.iso.org/standard/55843.html)、6.1.3、6.2、6.5.1、6.5.2、6.24。
