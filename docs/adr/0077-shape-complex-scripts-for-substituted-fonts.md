# ADR 0077: 埋め込まないフォントの ToUnicode による代替と、複雑な文字の整形

Status: superseded [{"part":"「そのほか」の文字体系で引けないときの扱い","by":["docs/adr/0078-substitute-system-fonts.md"],"kind":"supplement"},{"part":"製版（`rip`）で代替のグリフを描くことと、引けない文字の送りだけを進めること","by":["docs/adr/0139-stop-rip-on-fonts-that-are-not-embedded.md"],"kind":"replace"}]

## 文脈

[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) は、埋め込まない単純フォントを Liberation で、Adobe の文字集合（`Japan1`、`GB1`、`CNS1`、`Korea1`）の埋め込まない CIDFont を Noto CJK で描くと決める。
残るのは、`Identity` などの文字集合の埋め込まない CIDFont と、文字の形が前後の文字で変わる文字体系（Devanagari、Bengali、Arabic）である。
メンテナーは、話者数の多い 7 つほどの言語を描けるようにし、そのための整形（shaping）を自前で実装すると決めた（2026-12-09）。

埋め込まないフォントでは、元の字形が PDF に残らない。
PDF に残るのは、文字のコードと、ToUnicode などから分かる Unicode の文字列と、グリフの位置だけである。
この ADR は、その三つから代替のグリフを選ぶ決まりを定める。
元のフォントと同じ字形にはならない。

## 調査した事項

### 話者数の多い言語

- Ethnologue の 2026 年の表（第一言語と第二言語の和）の上位 7 つは、英語、中国語（北京語）、ヒンディー語、スペイン語、現代標準アラビア語、フランス語、ベンガル語である（英語版 Wikipedia の「List of languages by total number of speakers」の `action=raw` を `curl` で取って読んだ）。
  8 位から順に、ポルトガル語、インドネシア語、ウルドゥー語、ロシア語が続き、日本語は 13 位である。
- 文字体系は、英語、スペイン語、フランス語がラテン文字、中国語が漢字、ヒンディー語が Devanagari、アラビア語が Arabic、ベンガル語が Bengali である。
  ラテン文字は [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の Liberation で、漢字は [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の Noto CJK で描ける。

### 今の振る舞い

- shem は ToUnicode を読まない（`rg -i tounicode src` は一件も無い）。
- グリフの名前から Unicode を引く処理は、Adobe Glyph List の `glyphlist.txt` の、一つの BMP の値を持つ名前だけを引く（[src/font/truetype/simple_encoding.rs:212-229](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font/truetype/simple_encoding.rs#L212-L229)）。
  `uni0915` のような名前は引けない。
- 文字は、`Tj` と `TJ` の中で一つずつ、すぐに描く（[src/render.rs:795-820](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/render.rs#L795-L820)）。
  前後の文字を見て形を決める処理は無い。

### 規格

ISO 32000-1:2008 を、Adobe の配る写しを `pdftotext` で文字にして読んだ。

- 9.10.3 は ToUnicode の CMap を定める。
- 表 124（CIDFont のフォントの記述子の追加の項目）は、`Lang`（PDF 1.5）を、フォントの言語を示す RFC 3066 の名前とする。

### 代替のフォント（2026-12-09 に確かめた）

notofonts の各リポジトリの最新のリリースの zip を取って読んだ。
どの zip も `OFL.txt` を持ち、SIL Open Font License 1.1 である。
ヒンティングの無い TTF を使う（shem はヒンティングを使わない）。

| フォント | リリース（タグのコミット） | Regular のバイト | Bold のバイト |
| --- | --- | --- | --- |
| Noto Sans Devanagari | [NotoSansDevanagari-v2.007](https://github.com/notofonts/devanagari/commit/28eb70b4e0527c1c17eabf47f21b3e573971e2f1) | 184,228 | 183,412 |
| Noto Sans Bengali | [NotoSansBengali-v3.011](https://github.com/notofonts/bengali/commit/7256b5004bd4a9915cb13d9d6f97e1dd45c7d104) | 103,704 | 102,440 |
| Noto Naskh Arabic | [NotoNaskhArabic-v2.021](https://github.com/notofonts/arabic/commit/328d7871d15aa3cb2e4182388ad15e52df2550ae) | 158,580 | 158,172 |

Regular の `GSUB` と `GPOS` を、作業用のスクリプトで読んだ。

| フォント | 文字体系の札 | `GSUB` の機能 | `GSUB` の lookup の型 | `GPOS` の lookup の型 |
| --- | --- | --- | --- | --- |
| Devanagari | `dev2`、`deva`、`DFLT` | `abvs`、`akhn`、`blwf`、`blws`、`cjct`、`half`、`locl`、`nukt`、`pres`、`psts`、`rkrf`、`rphf`、`ss01` | 1、2、4、5、6 | 1、2、4、6、8 |
| Bengali | `bng2` | `abvs`、`akhn`、`blwf`、`blws`、`cjct`、`half`、`init`、`locl`、`nukt`、`pres`、`pstf`、`psts`、`rclt`、`rlig`、`rphf`、`ss01`、`vatu` | 1、2、4、5、6 | 1、2、4、6、8 |
| Naskh Arabic | `arab`、`latn`、`DFLT` | `aalt`、`ccmp`、`dlig`、`fina`、`init`、`liga`、`locl`、`medi`、`pnum`、`rlig`、`rtlm`、`tnum` | 1、2、3、4、5、6 | 4、5、6 |

- どのフォントも、拡張の lookup（`GSUB` の型 7、`GPOS` の型 9）と、`GSUB` の型 8 を使わない。
- Naskh Arabic の `cmap`（`3, 1` の形式 4）は、Arabic の表示形（U+FE70〜U+FEFF のうち 141、U+FB50〜U+FDFF のうち 631）を引ける。

### HarfBuzz の整形の結果

HarfBuzz 14.5.1 の `hb-shape` で、上のフォントの Regular を使って整形した。

| 文字列 | 出力（グリフの名前） |
| --- | --- |
| क्ष | `k_ssa-deva` |
| क्‍（ZWJ で終わる） | `k-deva`（半字）と、幅 0 の `space` |
| र् | `ra-deva` と `halant-deva`（単独ではレフにならない） |
| र्क | `ka-deva` と `reph-deva` |
| ◌्र | `dottedCircle` と `rakar-deva` |
| ◌ि | `iMatra-deva` と `dottedCircle` |
| কো | `eMatra-beng.init`、`ka-beng`、`aaMatra-beng` |
| ببب | 右から `uni066E.init`、`uni066E.medi`、`uni066E.fina`（点は `dotbelowar` に分かれる） |
| لا | `uni0644.init.rlig` と `uni0627.fina.rlig` |
| ﺑ（U+FE91） | `uniFE91` |

一つの PDF のグリフの ToUnicode が、音節の一部（半字やレフ）だけのとき、その文字列を単独で整形すると、元の形にならない。

### Unicode の文字のデータ

Unicode 17.0.0 の `ArabicShaping.txt`（2025-08-14）、`IndicSyllabicCategory.txt`（2025-08-01）、`IndicPositionalCategory.txt`（2025-07-29）を取って読んだ。
たとえば U+0628 BEH の結合の型は `D`、U+0627 ALEF は `R`、U+094D は `Virama` である。

## 実装すること

### Unicode の文字列

- ToUnicode の CMap（`beginbfchar`、`beginbfrange` の値と配列の形）を読み、文字のコードを UTF-16BE の文字列から Unicode のスカラー値の並びにする。
  サロゲートの組が壊れた値と、512 バイトを超える値は、その項目を無いものとする。
- 代替の経路だけが使う、グリフの名前から Unicode を引く関数を新しく作る。今の `unicode` の関数（埋め込んだ TrueType の `cmap` の経路でも使う）は変えない。
  新しい関数は、`glyphlist.txt` に加えて、Adobe Glyph List の規約の `uniXXXX`（4 桁の十六進の並び）と `uXXXX`〜`uXXXXXX` の名前と、`_` で区切った合字の名前と、`.` から後ろの接尾辞を除く規則を引く。
- 代替で描く文字のコードの Unicode の文字列は、次のとおり決める。
  - 単純フォント: [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の手順（符号化からグリフの名前、名前から Unicode）で決め、決まらなければ ToUnicode を使う。
  - Adobe の文字集合の CIDFont: [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の手順で描く。[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) でグリフが引けなかったコードだけ、ToUnicode を使う。このときの Noto CJK の地域は、`Lang` ではなく [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の `Ordering` の規則で決める。
  - そのほかの CIDFont: Type0 のフォントの辞書の `ToUnicode` を使う。Type0 のフォントに `ToUnicode` が無ければ、今と同じく `font program not embedded` のエラーにする。
- Unicode の文字列が決まらないコードは、グリフを描かず、送りだけを進める。

### 代替のフォントの選び方

- 上の表の 6 つのファイルを、`fonts/noto/` に置き、`include_bytes!` でバイナリに入れる。
  ライセンスの文と著作権の表示を、同じディレクトリと README に置く。
  ファイルは変えない。
- 文字列の文字体系は、次の順で決める。
  1. 文字列の中で、`Script` の値が `Common` でも `Inherited` でもない最初の文字の `Script` とする。
  2. そのような文字が無ければ、文字列の最初の文字の `Script_Extensions` を見る。値が一つならそれとする。二つ以上で、隣りの文脈（下の「隣りのグリフ」の並びで、この文字の直前のグリフ）の文字体系を含めばそれとし、含まなければ、`Devanagari`、`Bengali`、`Arabic`、`Han`、`Hiragana`、`Katakana`、`Hangul`、`Bopomofo` の順で最初に含まれるものとする。
  3. どれでもなければ「そのほか」とする。
  たとえば U+3001 と U+30FC は Noto CJK に、U+0640 TATWEEL は Noto Naskh Arabic に、U+0964 DANDA は直前のグリフが Bengali なら Noto Sans Bengali に回る。
- 文字体系ごとに、次のフォントを使う。

  | 文字体系 | フォント | 太さ |
  | --- | --- | --- |
  | `Devanagari` | Noto Sans Devanagari | [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の CJK の太さの規則と同じ。名前の語は ASCII、UTF-8、UTF-16BE で比べる |
  | `Bengali` | Noto Sans Bengali | 同上 |
  | `Arabic` | Noto Naskh Arabic | 同上 |
  | `Han`、`Hiragana`、`Katakana`、`Hangul`、`Bopomofo` | Noto CJK（地域は下の規則、字体は [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の規則） | [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) |
  | そのほか | Liberation（[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の単純フォントの規則） | [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) |

- Noto CJK の地域は、CIDFont の `FontDescriptor` の `Lang`、無ければ文書のカタログの `Lang` で決める。
  値を `-` で区切った部分の並びとして、次の順に調べ、最初に当たったものを使う。大文字と小文字を区別しない。
  1. 最初の部分が `ja` なら `jp`、`ko` なら `kr`。
  2. 最初の部分が `zh` で、後の部分に `HK` か `MO` があれば `hk`。
  3. 最初の部分が `zh` で、後の部分に `Hant` か `TW` があれば `tc`。
  4. 最初の部分が `zh` なら `sc`。
  5. どれでもなければ `jp`。
- 漢字とラテン文字などのグリフは、選んだフォントの `cmap` で文字列の最初の文字を引き、`WMode` 1 なら [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の `vert` を当てる。
  二つ以上の文字の文字列は、最初の文字だけを描く。
- Devanagari、Bengali、Arabic のグリフは、下の整形で決める。

### 前の読み取り

- テキストオブジェクト（`BT` から `ET` まで）に、整形するグリフ（Devanagari、Bengali、Arabic）を描く文字が一つでもあれば、描く前に、そのオブジェクトの文字の位置と Unicode の文字列を、描かずに求める。
  位置は、今の描き方と同じ計算（文字の間隔、単語の間隔、`TJ` の調整、行列）で求める。
- その後で、今と同じ順に描く。描く順と、整形しないグリフの画素は変えない。
- 一つのテキストオブジェクトで求める文字の数の上限を 65,536 とし、超えたら `too many characters in a text object` のエラーにする。

### 隣りのグリフ

- 整形の文脈は、同じテキストオブジェクトの中で、デバイス空間の基線が同じグリフの並びとする。
  基線が同じとは、グリフの原点の、テキスト空間の y 軸の方向の成分が、デバイス空間の 1/64 画素の単位で等しいことをいう。
- 左から右の文字体系（Devanagari、Bengali）では、原点の x の小さい順に並べる。右から左の文字体系（Arabic）では、大きい順に並べる。この順を論理の順とする。
- 並びの中の続く二つのグリフは、二つのあいだの隙間が、後ろのグリフのフォントの大きさの 1/10 以下（デバイス空間）で、あいだに別のグリフが無いとき、隣り合うとする。
  隙間は、左から右では、前のグリフの送りの終わりから後ろのグリフの原点まで、右から左では、後ろのグリフの送りの終わりから前のグリフの原点までの距離とする。
  空白などのほかの文字体系のグリフも、並びに入り、隣りを切る。

### Arabic の整形

- 文字列が Arabic の表示形（U+FB50〜U+FDFF、U+FE70〜U+FEFF）だけなら、`cmap` で引いたグリフを、形を変えずに使う。
- そのほかは、Unicode の `ArabicShaping.txt` の結合の型で形を決める。
  1. グリフの文字列の、結合の型が `T` でない最初の文字を頭、最後の文字を尾とする。
  2. 論理の順で前に隣り合うグリフの尾が `D`、`L`、`C` のどれかで、このグリフの頭が `D`、`R`、`C` のどれかなら、前と結ぶ。
  3. 論理の順で後ろに隣り合うグリフの頭が `D`、`R`、`C` のどれかで、このグリフの尾が `D`、`L`、`C` のどれかなら、後ろと結ぶ。
  4. 文字列の中の文字は、前と後ろの結びを境界の条件にして、Unicode の Arabic の結合の規則で `isol`、`init`、`medi`、`fina` のどれかを決める。
- 機能を、`ccmp`、`isol`、`fina`、`medi`、`init`、`rlig`、`liga` の順に、文字体系 `arab` の既定の言語系の lookup で当てる。
  形の機能は、その形に決めた文字のグリフにだけ当てる。
- `GPOS` の `mark` と `mkmk` を当てる。
- 整形したグリフの並びは、論理の順に右から左へ置き、並びの左の端を PDF のグリフの原点に合わせる。

### Devanagari と Bengali の整形

- 文字体系の札 `dev2` と `bng2` の、Microsoft の Typography の文書「Developing OpenType Fonts for Devanagari Script」と「… Bengali Script」（どちらも `dev2`、`bng2` の新しい形を定める版。参考文献の URL）の手順で、グリフの文字列を整形する。
  手順は、音節の切り出し、Bengali の二つに分かれる母音記号の分解、基字の決定、レフと前に置く母音記号の並べ替え、機能の適用である。
- 機能は次の順に当てる。
  1. 基本の機能: `locl`、`nukt`、`akhn`、`rphf`、`rkrf`、`pref`、`blwf`、`abvf`、`half`、`pstf`、`vatu`、`cjct`。当てるグリフは、上の文書の「Applying the basic shaping features」の、基字に対する位置（基字の前、基字、基字の下、基字の後ろ）で決める。
  2. 表示の機能: `init`（Bengali で、論理の順で前に隣り合う Bengali のグリフが無いグリフ）、`pres`、`abvs`、`blws`、`psts`、`haln`、`rclt`、`rlig`。
  3. `GPOS`: `dist`、`abvm`、`blwm`、`mark`、`mkmk`。
- 一つの PDF のグリフの文字列が音節の一部のときは、隣りのグリフを見て、次のとおり文字列を補ってから整形する。
  ここで子音とは、`IndicSyllabicCategory` が `Consonant`、`Consonant_Dead`、`Consonant_Placeholder` の文字をいう。
  従属の記号とは、`Vowel_Dependent`、`Virama`、`Nukta`、`Bindu`、`Visarga`、`Syllable_Modifier`、`Cantillation_Mark` の文字をいう（Unicode 17.0.0 で U+0900〜U+09FF にある値は、これらと `Avagraha`、`Number`、`Vowel_Independent` である）。
  1. 文字列が `Ra` と `Virama` だけで、論理の順で前に隣り合うグリフの文字列が子音か従属の記号で終わり、後ろに隣り合うグリフの文字列が子音で始まらなければ、レフとする。`Ra` と `Virama` に `rphf` を当てる。
  2. そうでなく、文字列が `Virama` で終わり、論理の順で後ろに隣り合うグリフの文字列が子音で始まれば、文字列の後ろに ZWJ を足す（半字になる）。
  3. 文字列が従属の記号で始まれば、前に U+25CC を足す。
- 整形の後に、補った文字（U+25CC と ZWJ）だけから来たグリフを除く。
  グリフの出どころは、入力の文字の添字の集合として持つ。合字は集合を合わせ、分解は集合を引き継ぐ。
- 整形したグリフの並びは、論理の順に左から右へ置き、並びの左の端を PDF のグリフの原点に合わせる。

### 整形の器械

- `GDEF` のグリフの種類、記号の付き方の種類、記号の集合を読む。
- `GSUB` の型 1〜6 と、`GPOS` の型 1、2、4、5、6、8 を読む。lookup の印（`IgnoreBaseGlyphs`、`IgnoreLigatures`、`IgnoreMarks`、`MarkAttachmentType`、`UseMarkFilteringSet`）を守る。
- 位置の値はフォントの単位の整数で持ち、描くときに今の行列と同じ固定小数点の計算で拡大する。
- 一つの文字列の整形で当てる lookup の回数の上限を 4,096、グリフの数の上限を 64 とし、超えたら `too much shaping for a glyph` のエラーにする。
- Unicode の文字のデータ（`Script`、一般カテゴリ、結合の型、Indic の音節と位置の分類）は、Unicode 17.0.0 の表から、使う範囲だけを Rust の表にしてソースに置く。

### 警告

- 代替で描いたことは、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) と同じ警告 `substituted <代替のファイルの名前> for <BaseFont>` で書く。
  一つのフォントで二つ以上の代替を使えば、使ったフォントごとに一つ書く。OTC のフォントは、`<代替のファイルの名前>` の代わりに `NotoSansCJKjp-Regular` のような PostScript 名を書く（[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の警告も同じ）。

## 実装しないこと

- Devanagari、Bengali、Arabic のほかの複雑な文字体系（Tamil、Thai、Hebrew の記号など）の整形。それらは上の「そのほか」の行に従う。
- ウルドゥー語の Nastaliq の書体（Naskh で描く）。
- 双方向のアルゴリズム（論理の順は、位置だけから決める）。
- Unicode でない独自の符号化の Indic のフォント（ToUnicode もグリフの名前も Unicode にならないもの）。
- `dlig`、`ss01`、`aalt`、言語ごとの `locl`、`GSUB` の型 7 と 8、`GPOS` の型 3、7、9。
- グリフのあいだのカーニング（位置は PDF が決める）。
- 元のフォントと同じ字形にすること。

## 不変条件

- `I1`: フォントのプログラムを埋め込んだフォントと、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の代替でグリフを引けるコードだけを使う PDF の出力は、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) を実装した後と同じである。
- `I2`: 代替で描く文字のコードの Unicode の文字列は、「Unicode の文字列」の節の順で決まり、同じ入力に同じ文字列を返す。
- `I3`: 選ぶフォントは、文字列の文字体系と、`BaseFont`、`Flags`、`FontWeight`、`ItalicAngle`、`Lang`、`Ordering` だけで決まる。
- `I4`: 前と後ろに結ぶ Arabic のグリフは `medi` の、前だけに結ぶものは `fina` の、後ろだけに結ぶものは `init` の、どちらにも結ばないものは `isol` の lookup を当てたグリフで描かれる。
- `I5`: 二つの Arabic のグリフは、隙間がフォントの大きさの 1/10 以下で、あいだに別のグリフが無ければ結び、そうでなければ結ばない。
- `I6`: Arabic の表示形だけの文字列は、隣りによらず、`cmap` で引いたグリフで描かれる。
- `I7`: `Virama` で終わり、子音で始まるグリフが後ろに隣り合う Indic のグリフは、文字列に ZWJ を足して整形したグリフ（ZWJ のグリフを除く）で描かれる。
- `I8`: `Ra` と `Virama` だけのグリフは、前に子音か従属の記号で終わるグリフが隣り合い、後ろに子音で始まるグリフが隣り合わないときに限り、`rphf` を当てたグリフで描かれる。
- `I9`: 従属の記号で始まる Indic のグリフは、前に U+25CC を足して整形し、U+25CC のグリフを除いたグリフで描かれる。
- `I10`: 補わない Indic と Arabic の文字列の整形の結果のグリフ ID の並びは、同じフォントと文字列の `hb-shape` の出力と同じである。
- `I11`: 整形したグリフの並びは、PDF のグリフの原点から置かれ、文字の送りは今と同じく PDF の幅で決まる。
- `I12`: `ToUnicode` の無い Type0 のフォントで、Adobe の文字集合でない埋め込まない CIDFont を持つものは、今と同じエラーになる。
- `I13`: 一つのテキストオブジェクトの文字は 65,536 まで、一つの文字列の整形の lookup の適用は 4,096 回まで、グリフは 64 まで描け、超えれば決まった文のエラーになる。
- `I14`: 512 バイトを超える ToUnicode の値と、壊れたサロゲートの組の値は、項目が無いものとして扱われる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 既存の fixture | 今と同じ | `I1` |
| `Identity-H` の埋め込まない CIDFont、ToUnicode で U+0041 | Liberation Sans の「A」 | `I2`, `I3` |
| 同じく U+4E00、`Lang` 無し | `NotoSansCJKjp-Regular` の「一」 | `I3` |
| 同じく U+4E00、`Lang` が `zh-Hans` | `NotoSansCJKsc-Regular` の「一」 | `I3` |
| 単純フォント、グリフの名前 `uni0915` | Noto Sans Devanagari の `ka-deva` | `I2`, `I3` |
| 単純フォント、グリフの名前 `u1F600` | Liberation で引けず、送りだけ | `I2` |
| 隣り合う三つの BEH（右から左） | 右から `init`、`medi`、`fina` | `I4` |
| 二つの BEH、隙間が大きさの 1/10 | 結ぶ（`init` と `fina`） | `I5` |
| 二つの BEH、隙間が大きさの 1/10 と 1/64 画素 | 結ばない（`isol` 二つ） | `I5` |
| BEH と BEH のあいだに空白のグリフ | 結ばない | `I5` |
| ToUnicode が U+FE91 | `uniFE91` | `I6` |
| ToUnicode が lam と alef の一つのグリフ | `uni0644.init.rlig` と `uni0627.fina.rlig` | `I10` |
| `क्` の後ろに `ष` | `k-deva`（半字） | `I7` |
| `क्` の後ろに空白 | `ka-deva` と `halant-deva` | `I7` |
| `र्` の前に `क`、後ろに無し | `reph-deva` | `I8` |
| `र्` の前にも後ろにも無し | `ra-deva` と `halant-deva` | `I8` |
| ToUnicode が `ि` だけ | `iMatra-deva` | `I9` |
| ToUnicode が `्र` だけ | `rakar-deva` | `I9` |
| ToUnicode が `क्ष` | `k_ssa-deva` | `I10` |
| ToUnicode が `কো` | `eMatra-beng.init`、`ka-beng`、`aaMatra-beng` | `I10` |
| 整形の結果が三つのグリフ | 原点から置き、送りは PDF の幅 | `I11` |
| `ToUnicode` の無い Type0、`Identity-H` の埋め込まない CIDFont | `font program not embedded` | `I12` |
| 65,536 の文字のテキストオブジェクト（Arabic を含む） | 描く | `I13` |
| 65,537 の文字のテキストオブジェクト（Arabic を含む） | `too many characters in a text object` | `I13` |
| 整形の結果がちょうど 64 のグリフ | 描く | `I13` |
| 整形の結果が 65 のグリフ | `too much shaping for a glyph` | `I13` |
| lookup の適用がちょうど 4,096 回 | 描く | `I13` |
| lookup の適用が 4,097 回 | `too much shaping for a glyph` | `I13` |
| ToUnicode の値が 512 バイト | その値を使う | `I14` |
| ToUnicode の値が 514 バイト | 項目が無いものとし、送りだけ | `I14` |
| ToUnicode の値が対になっていない U+D800 | 項目が無いものとし、送りだけ | `I14` |
| ToUnicode が U+3001 だけ | Noto CJK の「、」 | `I3` |
| ToUnicode が U+0640 で、両側に BEH | Noto Naskh Arabic の TATWEEL、両側の BEH と結ぶ | `I3`, `I4` |
| ToUnicode が U+0964、直前が Bengali | Noto Sans Bengali の DANDA | `I3` |
| `Lang` が `zh-Hant-HK` | `hk` | `I3` |
| `Lang` が `ZH-tw` | `tc` | `I3` |
| `Lang` が `en` | `jp` | `I3` |
| 単純フォント、斜体、ToUnicode が U+0041 だけ（名前で引けない） | Liberation の Italic | `I3` |

## 受けいれ条件

- `A1`: 境界の表の行の PDF をテストの中で作って描く。
- `A2`: `I10` の文字列の表（Devanagari、Bengali、Arabic でそれぞれ 50 以上の文字列）の期待の値を、`hb-shape` で作ってリポジトリに置く。作り方のスクリプトは、シェルで書いて `scripts/` に置く。
- `A3`: 同梱したフォントのライセンスの文がリポジトリと README にあることを、テストで確かめる。

## テスト設計

テストの名前は `adr0077_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 既存のゴールデンと、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) のテストを通す。
- `I13`、`I14`: 境界の表の行の PDF をテストの中で作って確かめる。
- `I2`、`I3`: ToUnicode とグリフの名前と `Lang` の組の表で、文字列と選ぶファイルを確かめる。
- `I4`〜`I9`、`I11`、`I12`: 境界の表の行の PDF を描き、描いたグリフ ID と位置を、描画の記録の関数で取り出して比べる。
- `I10`: `A2` の表の文字列を整形の器械に直に渡し、グリフ ID の並びを比べる。`hb-shape` はテストの時には動かさない。

## 前の ADR の変更と仕様書の更新

- [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の「`Ordering` がこの 4 つでない埋め込まない CIDFont」を、この ADR で補う。
  [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の `I9` の「引けなければ送りだけ」と、境界の表の「`UniJIS-UTF16-H` に無いもの」の行は、`ToUnicode` があるとき、この ADR の手順で置き換える。採択の後に [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) のステータスに記録する。
- 仕様書の「文字」の節と、README の依存とライセンスの記述を書き直す。

## トレードオフ

- 代替の字形は、元のフォントと違う。音節の一部だけのグリフは、隣りから役割を推し量るので、元の形と違う形になることがある。
- 論理の順と結びを位置と隙間の閾値で決めるので、文字を一つずつ離して置く PDF や、カシーダで引き伸ばした PDF では、結びを誤ることがある。
- テキストオブジェクトを二度読むので、整形するグリフを含むオブジェクトの描画は遅くなる。整形するグリフを含まないオブジェクトは、今と同じく一度だけ読む。
- 同梱するフォントは 6 つのファイルで 890,536 バイト増える。
- 整形の器械を自前で書くので、HarfBuzz と違う結果になる文字列が残りうる。`I10` の表で、その範囲を確かめる。

## 参考文献

- [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)
- [ADR 0062](0062-reconstruct-broken-cross-reference-tables.md)
- ISO 32000-1:2008 9.10.3（ToUnicode CMaps）、表 124（CIDFont のフォントの記述子の追加の項目）
- ISO 32000-2:2020 9.10.3
- Adobe Glyph List Specification（`uniXXXX` と `uXXXX` の名前）
- OpenType 1.9 `GSUB`、`GPOS`、`GDEF`
- Microsoft Typography「Developing OpenType Fonts for Devanagari Script」（https://learn.microsoft.com/en-us/typography/script-development/devanagari ）、「… Bengali Script」（https://learn.microsoft.com/en-us/typography/script-development/bengali ）、「… Arabic Script」（https://learn.microsoft.com/en-us/typography/script-development/arabic ）
- Unicode 17.0.0 `ArabicShaping.txt`、`IndicSyllabicCategory.txt`、`IndicPositionalCategory.txt`、`Scripts.txt`、`ScriptExtensions.txt`、The Unicode Standard 9.2（Arabic の結合）
- Ethnologue「What are the top 200 most spoken languages?」（2026、英語版 Wikipedia の「List of languages by total number of speakers」経由）
- [notofonts/devanagari](https://github.com/notofonts/devanagari)、[notofonts/bengali](https://github.com/notofonts/bengali)、[notofonts/arabic](https://github.com/notofonts/arabic)
- HarfBuzz 14.5.1 `hb-shape`
