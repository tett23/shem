# ADR 0138: `shem separate` でフォントの代替と文字の欠けを警告する

Status: superseded [{"part":"実装の位置のうち `rip` の今の出力と標準エラーを保つこと","by":["docs/adr/0139-stop-rip-on-fonts-that-are-not-embedded.md"],"kind":"replace"}]

## 文脈

`shem separate` は、ページを版ごとのグレースケール PNG に書き出す（[ADR 0137](0137-write-separation-plates-per-page.md)）。
分版は、PDF に埋め込まれていないフォントを同梱の代替フォントで描き、代替にグリフの無い文字を描かずに送る。
しかし、`separate` はどちらの場合も終了コード 0 で終わり、標準エラーに何も書かない。
そのため、利用者は、版の画像が元のフォントの字形と違うことや、文字が抜けていることに、画像を見比べるまで気づけない。

`shem render` は、フォントを代替したことと、相互参照の表を再構築したことを警告する（[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md)、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)）。
本 ADR は、`separate` に同じ警告を足し、加えて、描けずに抜けた文字の警告を決める。

## 調査した事項

本節の事実は、コミット d188bf9 のソースと、そこから組んだ shem に合成した小さな PDF を渡した実行で確かめた。

### 今の警告

`render` の警告は次のとおりである。
どれも標準エラーに `shem: <入力>: warning: <内容>` の一行で書き、終了コードを変えない。

| 内容 | 書く時点 | 出どころ |
| --- | --- | --- |
| `rebuilt the cross-reference table` | 文書を読んだ直後 | [src/pdf/rebuild.rs L108](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/pdf/rebuild.rs#L108) |
| `unreadable ICC profile in object <番号>` | 全ページを書いた後 | [src/pdf.rs L436-L447](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/pdf.rs#L436-L447) |
| `substituted <代替> for <BaseFont>` | ICC の警告の後 | [src/font/substitute.rs L634-L650](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/font/substitute.rs#L634-L650) |
| `substituted system font <パス>#<番号> for <BaseFont>` | 同上 | [src/font/system.rs L532-L533](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/font/system.rs#L532-L533) |
| `output depends on the system fonts of this machine` | 同上 | [src/render.rs L1080-L1093](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/render.rs#L1080-L1093) |

- 同じ内容の行は一つの文書で一度だけ書く（[src/cli.rs L383-L392](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/cli.rs#L383-L392)）。ページの警告は、ページの番号の順、その中では演算子の順に並べる（[src/render.rs L3258-L3281](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/render.rs#L3258-L3281)）。
- 検査か描画が失敗すると、`render` は ICC とページの警告を書く前に戻る（[src/cli.rs L404-L457](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/cli.rs#L404-L457)）。再構築の警告は、その前に書き終えている。
- `--on-unsupported mark` の通知もページの警告として書くが、今は対象が無い（[specifications.md の「静的コンテンツの代替表示」](../specifications.md#静的コンテンツの代替表示)）。
- `rip` の警告は `embedded halftone ignored` だけで、終了コードは 0 のままである（[src/cli/rip.rs L110-L125](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/cli/rip.rs#L110-L125)）。
- 警告を JSON などの機械可読な形で出すコマンドは無い。`--profile json` の報告は警告を含まず、警告の行の後に同じ標準エラーへ続けて書かれる。`shem help render --ai` の JSON にも警告の記述は無い。

### `separate` の振る舞い

`separate` は `Document::warnings()` もページの警告も読まない（[src/cli/separate.rs L171-L220](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/cli/separate.rs#L171-L220)）。
分版の描画は代替の警告を作業領域に残すが、`render_separations` はその作業領域を捨てる（[src/render.rs L3211-L3217](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/render.rs#L3211-L3217)）。

次の表は、`separate --output-icc` と、`SHEM_SYSTEM_FONT_DIRS` を空にした `render` に、一つの文字か図形を描く PDF を渡した結果である。
「再構築」は `rebuilt the cross-reference table`、「代替」は `substituted <代替> for <BaseFont>` の警告を指す。

| 入力 | `separate` の終了と標準エラー | `separate` の K 版 | `render` の終了と警告 |
| --- | --- | --- | --- |
| `startxref` の無い PDF | 0、なし | 描く | 0、再構築と代替 |
| 埋め込まない Helvetica の `A` | 0、なし | 代替で描く | 0、代替 |
| 埋め込まない Helvetica、グリフ名 `uni0E01`（タイ文字） | 0、なし | 空白 | 0、代替だけ |
| 埋め込まない Helvetica、`WinAnsiEncoding` に無いコード 0x01 | 0、なし | その文字だけ抜ける | 0、代替だけ |
| 埋め込まない Japan1 の、Unicode の対応が無い CID 60000 | 0、なし | 空白 | 0、代替だけ |
| 埋め込まない Identity の CIDFont、`ToUnicode` がタイ文字 | 0、なし | 空白 | 0、なし |
| 同上、`ToUnicode` に項目が無いコード | 0、なし | 空白 | 0、なし |
| 埋め込まない Identity の CIDFont、`ToUnicode` なし | 1、`font program not embedded` | なし | 1、同じエラー |
| 埋め込まない `Symbol` | 1、`without a FontDescriptor` | なし | 1、同じエラー |
| 埋め込んだ TrueType、グリフの無いコード（単純フォント）か CID 0 | 0、なし | フォントの `.notdef` を描く | 0、なし |
| 埋め込んだ TrueType、フォントに無い CID | 1、`glyph 9 is not in the font` | なし | 1、同じエラー |
| Type3、手続きの無いグリフ | 0、なし | 空白 | 0、なし |
| 読めない ICC の `ICCBased`（直接か、特色の代替色）で塗る | 1、`the ICCBased profile cannot be used for proofing` | なし | 0、`unreadable ICC profile in object 5` |
| 同じ `ICCBased` をリソースに置くだけで使わない | 0、なし | 描く | 0、なし |

この結果から、文字が黙って抜けるのは、埋め込まれていないフォントのコードに代替のグリフが無いときと、Type3 の手続きが無いときである。
前者の一部では、`render` も代替の警告さえ書かない。
単純フォントと Japan1 などの CIDFont は、フォントを選んだ時点で代替の警告を作るが、代替のフォントを文字ごとに選ぶ「Unicode による代替」は、描けるグリフが無ければ警告を作らないからである（[src/font.rs L1347-L1356](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/font.rs#L1347-L1356)）。
代替の警告があるときも、その文面からは文字が抜けたことが分からない。

`separate` では、`render` より多くの文字が抜ける。
`render` は既定でシステムフォントを探すので、上のタイ文字を macOS の `Arial Unicode.ttf` で描き、`substituted system font` の警告を書いた。
`separate` は機械によらない版を書くためにシステムフォントを使わず（[src/cli/separate.rs L187-L189](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/cli/separate.rs#L187-L189)）、同じ文字を空白にする。

`rip` も同じ分版の描画を使い、代替を知らせない。
埋め込まない Helvetica を使う PDF/X-4 の試料を `rip` に渡すと、終了コード 0 で TIFF を公開し、`H` は代替で描き、タイ文字は空白にした。標準エラーには `embedded halftone ignored` だけを書いた。

### 試作

下の「実装すること」を手元の写しに試作し、警告の行を確かめた。
8 ページの PDF の警告の行と出力のバイト列は、`--jobs` が 1、2、8 で同じだった。
この PDF の出力のバイト列は、試作の前とも同じだった。
試作の上で `cargo test` を動かし、手で取得する試料が要るために既定で飛ばす 1 件を除いて、すべて通った。

## 案の比較

文字の欠けを知らせる方法として、次の三つを比べた。

| 案 | 内容 | 利点 | 欠点 |
| --- | --- | --- | --- |
| A. `separate` に警告を足す | 終了コード 0 のまま、抜けた文字のあるフォントを知らせる | `render` の警告と同じ形で読める。今まで成功した入力が失敗しない | 標準エラーを読まない利用者は気づかない |
| B. 文字の欠けをエラーにする | 終了コード 1 で何も公開しない | 見落とさない | 本文の一文字のために、確かめたい特色の版まで見られなくなる。代替の描き方を決めた [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の「送りだけを進める」と食い違う |
| C. 代替の警告だけを足す | `render` と同じ警告に揃え、文字の欠けは知らせない | 新しい検出が要らない | 上の表の Identity の CIDFont のように、文字が抜けても何も書かない場合が残る |

本 ADR は案 A を採る。
`separate` は版を確かめるためのコマンドなので、描けた版を見せたうえで、信用できない所を知らせるのがよい。

## 実装すること

### 警告の種類

`separate` は、次の三種類の警告を標準エラーに `shem: <入力>: warning: <内容>` の一行で書く。

1. `rebuilt the cross-reference table`。条件は `render` と同じである。
2. `substituted <代替> for <BaseFont>`。条件と `<代替>`、`<BaseFont>` の書き方は `render` と同じである。
3. `no glyph for some characters of <BaseFont>`。下の「文字の欠けの検出」の条件に当たるフォントで書く。`<BaseFont>` は 2 と同じ書き方にする。

システムフォントの二つの警告は、`separate` がシステムフォントを使わないので起きない。
読めない ICC のプロファイルは、分版では使えば必ずエラーになるので、警告にしない。

### 文字の欠けの検出

文字の欠けとは、埋め込まれていないフォントで描こうとしたコードに、同梱の代替のグリフが一つも無く、何も描かずに送りだけを進めることをいう。
具体的には、描画が次のどちらかに当たるときである。

- [Unicode による代替](../specifications.md#unicode-による代替)の対象でないコードで、代替のグリフ ID が 0 である（[src/font.rs L1492-L1496](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/font.rs#L1492-L1496)）。
- Unicode による代替の対象のコードで、描くグリフの列が空である（[src/render.rs L1454](https://github.com/tett23/shem/blob/d188bf96dddd706a79e5e8f2add98b355b849805/src/render.rs#L1454)）。

ただし、次のどれかに当たるコードは数えない。

- 文字の描画モードが 3（不可視）である。
- 非表示のオプショナルコンテンツの中にある。
- コードの Unicode の文字列が分かり、空でなく、そのすべての文字が空白か見えない文字である。該当するのは U+0000〜U+0020、U+007F〜U+00A0、U+00AD、U+061C、U+1680、U+180E、U+2000〜U+200F、U+2028〜U+202F、U+205F〜U+206F、U+3000、U+FE00〜U+FE0F、U+FEFF、U+E0000〜U+E0FFF とする。

Unicode の文字列が分からないコードは、見えない文字かどうかを決められないので数える。
見落とすより、余分に知らせるほうを選ぶ。

埋め込まれたフォントは対象にしない。
グリフの無いコードに `.notdef` を描くことも、Type3 の手続きの無いグリフで何も描かないことも、PDF に入っているフォントのとおりの結果であり、shem の代替が原因ではないからである。

### 書く順と時点

再構築の警告は、文書を読んだ直後、ページを読む前に書く。
代替と文字の欠けの警告は、すべてのページを書き、出力先を公開した後に書く。
順は、選んだページの番号の順とし、同じページの中では起きた演算子の順とする。
同じ内容の行は、種類とページによらず、一つの文書で最初の一度だけ書く。
`--profile` の報告は、今の `render` と同じく警告の行の後に書く。

### 失敗と終了コード

警告は終了コードを変えない。
終了コードが 1 のときは、再構築の警告があればそれを書いた後にエラーの一行を書き、代替と文字の欠けの警告は書かない。
並列に分版したページのうち、どこまで進んでから失敗したかは `--jobs` によって変わるので、途中までの警告を書くと決定的でなくなるからである。
終了コードが 64 のときは警告を書かない。

### 実装の位置

分版の描画は、`Session` がページごとに持つ警告の置き場に、検査の経路と同じく警告を残す。
`separate` は公開の後に、`render` と同じ `Session::page_warnings` で集める。
`Session::render_separations` の引数、戻り値と画素は変えず、ライブラリと wasm は警告を返さない。
文字の欠けの検出は分版の描画のときだけ行い、`render` の警告を変えない。
`rip` も分版の描画を使うが、集めた警告を書かず、今の出力と標準エラーを保つ。

### 文書

[specifications.md](../specifications.md) の「版ごとの PNG」に、三種類の警告、検出の条件、順、失敗したときの扱いを書く。
README.md の「Write separation plates」に、代替したフォントと抜けた文字を警告することを一文で足し、README.ja.md を訳し直す。

### [ADR 0137](0137-write-separation-plates-per-page.md) との関係

[ADR 0137](0137-write-separation-plates-per-page.md) の「書き出しと終了コード」は、エラーの形を決めたが、警告には触れていない。
本 ADR はその節を補い、標準出力に何も書かないこと、エラーの形、終了コード、不変条件 [ADR 0137](0137-write-separation-plates-per-page.md) I1〜I7 を変えない。
本 ADR を採択するコミットで、[ADR 0137](0137-write-separation-plates-per-page.md) のステータスの行の値を、今の `accepted` から次の値に変える。

```text
superseded [{"part":"書き出しと終了コード","by":["docs/adr/0138-warn-of-substitutes-and-missing-glyphs-in-separate.md"],"kind":"supplement"}]
```

## 実装しないこと

- `render` の文字の欠けの警告。`render` でも文字は黙って抜けるが、システムフォントで描けることが多く、足すと既存の利用者の標準エラーが変わる。要るときは、本 ADR の検出の条件を使う別の ADR で決める。
- `rip` の代替と文字の欠けの警告。`rip` は製版の発注に向けたコマンドなので、警告で足りるか、エラーにして公開を止めるかを、別の ADR で決める必要がある。
- 警告を終了コードに反映するオプション、警告を消すオプション、警告の JSON。今のどのコマンドにも無い。
- 抜けた文字のコード、個数、ページの番号の表示。
- 一つのコードの Unicode の文字列のうち、一部の文字だけが描けないことの検出。
- 埋め込まれたフォントの `.notdef` と、Type3 の手続きの無いグリフの警告。
- `separate` でのシステムフォントの使用。

## CLI の呼び出しとヘルプ

呼び出し構文と `shem separate --help` の文面は変えない。
Helvetica と、Courier のタイ文字を埋め込まずに使い、`startxref` の無い PDF では、次のように書く。

```text
$ shem separate --output-icc JapanColor2011Coated.icc book.pdf plates
shem: book.pdf: warning: rebuilt the cross-reference table
shem: book.pdf: warning: substituted LiberationSans-Regular.ttf for Helvetica
shem: book.pdf: warning: substituted LiberationMono-Regular.ttf for Courier
shem: book.pdf: warning: no glyph for some characters of Courier
$ echo $?
0
```

同じ PDF の 2 ページ目に、分版が扱わないパターンがあれば、次のように書く。

```text
$ shem separate --output-icc JapanColor2011Coated.icc book.pdf plates
shem: book.pdf: warning: rebuilt the cross-reference table
shem: book.pdf: page 2: offset 31: unsupported in page separations: patterns
$ echo $?
1
```

## 不変条件

- `I1`: 警告の有無は、標準出力（常に空）、終了コード、公開したファイルの集合とバイト列を変えず、各版の画素は `Session::render_separations` の結果から [ADR 0137](0137-write-separation-plates-per-page.md) の式で求めた値に等しい。
- `I2`: `separate` と、`SHEM_SYSTEM_FONT_DIRS` を空にした `render` が、同じ入力、`--pages`、`--box` でともに成功するとき、`separate` の警告から `no glyph` の行を除いた列は、`render` の警告から `unreadable ICC profile` の行を除いた列に等しい。
- `I3`: 成功した `separate` の警告に `no glyph for some characters of <BaseFont>` があるのは、選んだページに「文字の欠けの検出」の条件に当たるコードを持つ、その `BaseFont` のフォントがあるときに限り、そのときは必ずある。
- `I4`: 一回の実行の警告に同じ行は二つなく、行の列は `--jobs` によらず、再構築の警告を先頭に、残りを最初に起きたページと演算子の順に並べたものである。
- `I5`: 終了コードが 1 のとき、標準エラーの警告は再構築の警告だけであり、エラーの一行はその後にある。終了コードが 64 のとき、警告は無い。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 文字の無いページ | 警告なし | `I1`, `I3` |
| 埋め込まない Helvetica の `A` | 代替の 1 行 | `I1`, `I2`, `I3` |
| 埋め込まない Helvetica のタイ文字だけ | 代替と `no glyph` の 2 行、K 版は空白 | `I1`, `I2`, `I3` |
| 埋め込まない Helvetica の `A` とコード 0x01 | 代替と `no glyph` の 2 行 | `I3` |
| 埋め込まない Japan1 の CID 60000 | 代替と `no glyph` の 2 行 | `I2`, `I3` |
| 埋め込まない Identity の CIDFont、`ToUnicode` がタイ文字か、項目なし | `no glyph` の 1 行 | `I2`, `I3` |
| 埋め込まないフォントの U+200B だけ | 代替の 1 行 | `I3` |
| 描画モード 3 のタイ文字、非表示のオプショナルコンテンツのタイ文字 | 代替の 1 行 | `I3` |
| 描画モード 7（クリップだけ）のタイ文字 | 代替と `no glyph` の 2 行 | `I3` |
| 埋め込んだフォントの `.notdef`、Type3 の手続きの無いグリフ | 警告なし | `I3` |
| `startxref` の無い、2 種類のフォントを 8 ページで繰り返し使う PDF を `--jobs` 1 と 8 で | 同じ 5 行（再構築、代替が 2、`no glyph` が 2） | `I4` |
| 同じ PDF で、片方のフォントだけのページを `--pages` で選ぶ | 選んだページのフォントの警告と再構築だけ | `I2`, `I4` |
| `startxref` が無く、2 ページ目にパターンがある | 終了 1、再構築の 1 行とエラーの 1 行 | `I5` |
| `startxref` のある同じ PDF、出力先がすでにある | 終了 1、エラーの 1 行 | `I5` |
| 読めない ICC の `ICCBased` で塗る | 終了 1、エラーの 1 行 | `I5` |
| `--depth 12` | 終了 64、警告なし | `I5` |

## 受けいれ条件

- `A1`: `cargo test` で、上の不変条件のテストが通る。
- `A2`: `cargo test` で、[ADR 0137](0137-write-separation-plates-per-page.md)、[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md)、[ADR 0066](0066-icc-color-management-and-rendering-intents.md)、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)、[ADR 0078](0078-substitute-system-fonts.md) の今あるテストが、期待する値を変えずに通る。`render` と `rip` の標準エラーを変えないことを、これで確かめる。

## テスト設計

テストは合成した PDF と `fixture_profile()` を使い、`tests/cli_and_pdf/separate.rs` で `shem separate` を実行して標準エラーを比べる。
`render` と比べるテストは、`SHEM_SYSTEM_FONT_DIRS` を空にして機械のフォントに頼らないようにする。

- `adr0138_i1_warnings_do_not_change_the_plates`: 文字の無いページ、代替したページ、文字が抜けたページを書き、終了コード、空の標準出力と、`render_separations` から求めた画素を確かめる。タイ文字だけのページは K 版が空白であることも確かめる。
- `adr0138_i2_warnings_match_render_without_system_fonts`: 境界の表のうち `I2` の行と、再構築の要る PDF で、`separate` と `render` の行を比べる。
- `adr0138_i3_missing_glyphs_are_warned`: 境界の表のうち `no glyph` を書く行を確かめる。
- `adr0138_i3_invisible_and_embedded_glyphs_are_not_warned`: 境界の表のうち `no glyph` を書かない `I3` の行を確かめる。
- `adr0138_i4_order_does_not_depend_on_jobs`: 8 ページの PDF を `--jobs` 1 と 8 で書き、期待する行の列と比べる。`--pages` で一部を選んだときの列も比べる。
- `adr0138_i5_failure_writes_only_the_rebuild_warning`: 境界の表の `I5` の行で、終了コードと標準エラーの行を確かめる。
- `A1` と `A2` は、CI の `cargo test --locked` の成否で確かめる。

## トレードオフ

文字の欠けの警告はフォントごとに一行なので、どのページの何の文字が抜けたかは分からない。
文字ごとに書くと、埋め込みの無い本文では行が文字の種類の数だけ増え、ほかの警告が埋もれる。
利用者は `--pages` でページを絞って場所を調べられる。

`separate` だけが文字の欠けを警告するので、同じ PDF で `render` より警告が多くなることがある。
`render` の標準エラーを変えずに済むことを選び、差は仕様書に書く。

Unicode の文字列が分からない制御コードなど、元のフォントでも何も描かないコードで、余分な警告が出ることがある。

失敗したときは、代替と文字の欠けを知らせない。
利用者はエラーを直した後の実行で初めてそれらを知るが、その代わり、標準エラーが `--jobs` によらず同じになる。

## 参考文献

- [ADR 0062](0062-reconstruct-broken-cross-reference-tables.md)：壊れた相互参照の表の再構築と、警告の形。
- [ADR 0066](0066-icc-color-management-and-rendering-intents.md)：ICC の色の変換と、読めないプロファイルの警告。
- [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)：埋め込まないフォントの代替と、その警告。
- [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md)：Unicode による代替。
- [ADR 0078](0078-substitute-system-fonts.md)：システムフォントによる代替と、その警告。
- [ADR 0086](0086-webgl2-separation-preview-and-soft-proof.md)：分版と、分版で使う ICC の条件。
- [ADR 0137](0137-write-separation-plates-per-page.md)：`shem separate`。
