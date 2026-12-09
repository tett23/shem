# ADR 0080: システムフォントの名前を、空白を除いて比べる

Status: accepted-pending

## 文脈

[ADR 0078](0078-substitute-system-fonts.md) は、埋め込まないフォントを、shem を動かす機械にあるフォント（システムフォント）で代替すると決めた。
代わりのフォントは、名前で探してから、文字で探す。
名前で探す手順は二つある。
「選び方」の 1 は、`BaseFont` から接頭辞と、`,` から後ろを除いた名前を、PostScript 名と比べる。
2 は、その名前の `-` より前を、ファミリー名と比べる。
どちらも、ASCII の大文字と小文字を区別せずに比べる（[ADR 0078](0078-substitute-system-fonts.md) の「索引」）。

この手順では、macOS の ZapfDingbats を選べない。
[ADR 0078](0078-substitute-system-fonts.md) の受けいれ条件 `A2` を macOS 27 で確かめたところ、埋め込まない `Symbol` は `/System/Library/Fonts/Symbol.ttf` で描けた。
一方、埋め込まない `ZapfDingbats` には、代わりのフォントが見つからなかった。
このフォントの PostScript 名は `ZapfDingbatsITC`、ファミリー名は `Zapf Dingbats` である。
前者は、1 で名前 `ZapfDingbats` と一致しない。
後者は空白を含むので、2 で `ZapfDingbats` と一致しない。
この ADR は、名前を比べるときに空白を除くと決め、この組み合わせで代わりのフォントを選べるようにする。

## 調査した事項

- このマシン（macOS 27.0）の `/System/Library/Fonts/ZapfDingbats.ttf`（154,344 バイト）の `name` の表を、作業用のスクリプトで読んだ。
  - 記録は `(1, 0, 0)` と `(3, 1, *)` だけで、`(3, 10, 0x409)` は無い。
  - `(3, 1, 0x409)` が持つのは名前の ID 2（`Regular`）だけである。
  - `(1, 0, 0)` の ID 1（ファミリー名）は `Zapf Dingbats`、ID 4（完全な名前）は `Zapf Dingbats`、ID 6（PostScript 名）は `ZapfDingbatsITC` である。ID 16 は無い。
- 同じマシンの `/System/Library/Fonts/Symbol.ttf`（78,196 バイト）は、`(1, 0, 0)` の ID 1、4、6 がどれも `Symbol` である。
- main の [`e07327b`](https://github.com/tett23/shem/tree/e07327bd9388cb8778a3f1bfeb6bdedb04df7ae1) のリリースビルドで、`FontDescriptor` の無い埋め込まない `Symbol` と `ZapfDingbats` を一つずつ使う PDF を、既定の場所で描いた。
  - `Symbol` だけを使うページは描けて、警告 `substituted system font /System/Library/Fonts/Symbol.ttf#0 for Symbol` と `output depends on the system fonts of this machine` が出た。
  - `ZapfDingbats` を使うページは、エラー `a simple Type 1 font without a FontDescriptor` で止まった。
- shem の実装（同じコミット）は、次のとおりである。
  - 名前の ID ごとに、`(3, 1, 0x409)`、`(3, 10, 0x409)`、`(1, 0, 0)` の順で、その ID を持つ最初の記録を使う（[src/font/system.rs L388-L436](https://github.com/tett23/shem/blob/e07327bd9388cb8778a3f1bfeb6bdedb04df7ae1/src/font/system.rs#L388-L436)）。
    そのため、ZapfDingbats.ttf の索引は、PostScript 名 `ZapfDingbatsITC` とファミリー名 `Zapf Dingbats` を持つ。
  - 1 と 2 は、索引の名前と `eq_ignore_ascii_case` で比べる。
    1 の名前と 2 の `-` より前は、それぞれ空なら比べない（[src/font/system.rs L184-L211](https://github.com/tett23/shem/blob/e07327bd9388cb8778a3f1bfeb6bdedb04df7ae1/src/font/system.rs#L184-L211)）。
    この空の名前の扱いは、[ADR 0078](0078-substitute-system-fonts.md) には書かれていない。
- ISO 32000-1:2008 の 9.6.3 は、TrueType のフォントの `BaseFont` の決め方を定める。
  `name` の表に PostScript 名があればそれを使う。
  無ければ OS でのフォントの名前から作り、名前に空白があれば空白を除く（"If the name contains any SPACEs, the SPACEs shall be removed."）。
  ISO 32000-2 は確かめていない。

## 実装すること

- [ADR 0078](0078-substitute-system-fonts.md) の「選び方」の 1 と 2 で名前を比べるときは、比べる両方から空白（0x20）を除いてから、ASCII の大文字と小文字を区別せずに比べる。
  - 両方とは、`BaseFont` から作った名前（1 では名前、2 では `-` より前）と、索引の PostScript 名またはファミリー名である。
  - 除くのは 0x20 だけとし、ほかの空白の文字（タブ、U+00A0 など）と `-` は除かない。
- 1 の名前と 2 の `-` より前のそれぞれについて、空白を除いて空になったものは、その手順で何とも一致しない。
  今の実装の、空の名前を比べない扱いを、この ADR で規則として決める。
- 1、2、3 の順、「最も近い」の比べ方、索引の順、1 と 2 でも引く文字を引けるフォントだけを使うこと（[ADR 0078](0078-substitute-system-fonts.md) の「いつ使うか」の 1 のとき）は、[ADR 0078](0078-substitute-system-fonts.md) のとおりとする。
- 警告 `substituted system font <パス>#<番号> for <BaseFont>` の書き方は変えない。

## 実装しないこと

- Linux の ZapfDingbats の代わり（URW のフォントなど、名前の違うもの）を、名前の別名の表で探すこと。
  Linux の名前は、このマシンでは確かめていない。
- 名前の ID 4（完全な名前）と比べること。
  ZapfDingbats.ttf では ID 1 と ID 4 が同じなので、この ADR の問題は ID 1 で解ける。
- 空白のほかの記号（`-`、`_`）を除いて比べること。
  `-` は、2 でファミリー名と字体を分ける区切りとして使っている。

## 不変条件

ここでの「一致」は、空白（0x20）を除いた後に、ASCII の大文字と小文字を区別せずに等しいことをいう。
「候補」は、[ADR 0078](0078-substitute-system-fonts.md) の「いつ使うか」の 1 のときは引く文字を引けるフォント、2 のときは索引のすべてのフォントをいう。

- `I1`: 1 は、`BaseFont` から作った名前と一致する PostScript 名を持つ候補のうち、字体の希望に最も近く、同じなら索引の順で先のものを選ぶ。
- `I2`: 1 で選ぶものが無ければ、2 は、`BaseFont` から作った名前の `-` より前と一致するファミリー名を持つ候補のうち、字体の希望に最も近く、同じなら索引の順で先のものを選ぶ。
- `I3`: 1 の名前か 2 の `-` より前が、空白を除いて空になれば、その手順では何も選ばない。
- `I4`: 名前に 0x20 を含まない索引と `BaseFont` では、選ぶフォントは [ADR 0078](0078-substitute-system-fonts.md) の手順と同じである。
- `I5`: `SHEM_SYSTEM_FONT_DIRS` が空の文字列のときの出力は、この ADR の前と同じである。

境界の表の「Tamil の入力」は、埋め込まない単純フォントで、`ToUnicode` がコードを U+0BA4（Liberation に無い Tamil の文字）にするものとする。
置くフォントは、どれも U+0BA4 を引ける。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 埋め込まない `ZapfDingbats`、PostScript 名 `ZapfDingbatsITC` とファミリー名 `Zapf Dingbats` のフォント | そのフォントを選ぶ | `I2` |
| 埋め込まない `ZapfDingbats`、PostScript 名 `ZapfDingbatsITC` とファミリー名 `Zapf  Dingbats`（空白が二つ）のフォント | そのフォントを選ぶ | `I2` |
| 埋め込まない `ZapfDingbats`、PostScript 名 `ZapfDingbatsITC` とファミリー名 `Zapf-Dingbats` のフォント | 選ばない（[ADR 0078](0078-substitute-system-fonts.md) のとおりエラー） | `I2` |
| 埋め込まない `ZapfDingbats`、PostScript 名 `ZapfDingbatsITC` とファミリー名 `Zapf<タブ>Dingbats` のフォント | 選ばない | `I2` |
| 埋め込まない `ZapfDingbats`。PostScript 名 `Zapf Dingbats` とファミリー名 `Other` のフォント A と、PostScript 名 `Other-Regular` とファミリー名 `ZapfDingbats` のフォント B。索引の順は B が先 | A を選ぶ | `I1` |
| 埋め込まない `ZapfDingbats`。PostScript 名 `Zapf Dingbats` の 400 のフォントと、PostScript 名 `ZapfDingbats` の 700 のフォント。字体の希望は 400 | 400 のもの | `I1` |
| Tamil の入力で `BaseFont` `/Foo#20Bar`。PostScript 名 `FooBar` のフォント | そのフォントを選ぶ | `I1` |
| Tamil の入力で `BaseFont` `/FooBar,Bold`。ファミリー名 `Foo Bar` の 400 と 700 のフォント | 700 のもの | `I2` |
| Tamil の入力で `BaseFont` `/#20`。ファミリー名 ` `（空白だけ）のフォント A と、名前の違うフォント B。索引の順は A が先 | 名前では選ばず、3 で A を選ぶ（索引の順） | `I3` |
| Tamil の入力で `BaseFont` `/#20-Bold`。ファミリー名 ` ` のフォント A と、名前の違うフォント B。索引の順は B が先 | 名前では選ばず、3 で B を選ぶ | `I3` |
| 名前に空白を含まない索引と `BaseFont`（[ADR 0078](0078-substitute-system-fonts.md) のテスト） | [ADR 0078](0078-substitute-system-fonts.md) のとおり | `I4` |
| 既存のゴールデンを、`SHEM_SYSTEM_FONT_DIRS` を空の文字列にして描く | 変わらない | `I5` |

## 受けいれ条件

- `A1`: 不変条件のテストと、[ADR 0078](0078-substitute-system-fonts.md) のテストと、既存のゴールデンを通す。
- `A2`: macOS で、埋め込まない `Symbol` と `ZapfDingbats` の PDF を既定の場所で描き、`/System/Library/Fonts/Symbol.ttf#0` と `/System/Library/Fonts/ZapfDingbats.ttf#0` を選ぶことを、警告で確かめる（手で確かめる）。

## テスト設計

テストの名前は `adr0080_i1_…` の形とする。

- `I1`、`I2`、`I3`: `tests/system_fonts.rs` の、テストの中で作る小さな TrueType を、境界の表の名前で置き、選ぶフォントを警告で確かめる。
  選ばないときは、[ADR 0078](0078-substitute-system-fonts.md) のとおりのエラーか、3 で選んだフォントを確かめる。
- 境界の表の 1、2、5、6、7、8 行のテストは、実装の前に書いて失敗を確かめる。
  3、4、9、10 行と `I4`、`I5` は、今の実装でも通る退行のテストとする。
- `I4`: [ADR 0078](0078-substitute-system-fonts.md) の `adr0078_*` のテストを変えずに通す。
- `I5`: 既存のゴールデンを、`SHEM_SYSTEM_FONT_DIRS` を空の文字列にして通す。
- `A2`: 既定の場所（`SHEM_SYSTEM_FONT_DIRS` を設定しない）で、手で描いて警告を読み、結果を PR に書く。
  この確かめが通ったら、[ADR 0078](0078-substitute-system-fonts.md) の `A2` も通ったものとして、[ADR 0078](0078-substitute-system-fonts.md) のステータスを決める。

## 前の ADR の変更と仕様書の更新

- [ADR 0078](0078-substitute-system-fonts.md) の「索引」の名前の比べ方と、「選び方」の 1 と 2 を、この ADR で補う。
  採択の後に、[ADR 0078](0078-substitute-system-fonts.md) のステータスを `superseded-pending`（`part` は「選び方」、`kind` は `supplement`）にする。
  [ADR 0078](0078-substitute-system-fonts.md) の残りが無くなったら、`superseded` にする。
- 仕様書の「システムフォントによる代替」の節に、空白を除いて比べることと、空になった名前の扱いを書く。

## トレードオフ

- 空白だけが違う別のフォントを、同じ名前として選びうる。
  規格は、PostScript 名の無いときに空白を除いた名前を `BaseFont` にすると定める。
  そのため、規格に従う Writer の `BaseFont` は空白を含まず、空白を区別して得る正しさは小さいと判断した。
- 別名の表を持てば、名前の全く違うフォント（Linux の URW のものなど）も選べる。
  しかし、表は OS とその版ごとに保つ必要がある。
  この ADR では、規格が `BaseFont` の作り方として定める、空白の除去だけを扱う。

## 参考文献

- ISO 32000-1:2008, 9.6.3 TrueType Fonts.
- [ADR 0078](0078-substitute-system-fonts.md)
- [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)
