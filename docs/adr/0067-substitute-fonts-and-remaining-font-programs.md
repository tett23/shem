# ADR 0067: 埋め込まないフォントの代替と、残りのフォントの形式

Status: superseded [{"part":"`Ordering` がこの 4 つでない埋め込まない CIDFont","by":["docs/adr/0077-shape-complex-scripts-for-substituted-fonts.md"],"kind":"supplement"},{"part":"I9 の「引けなければ送りだけ」と、境界の表の「`UniJIS-UTF16-H` に無いもの」の行（`ToUnicode` があるとき）","by":["docs/adr/0077-shape-complex-scripts-for-substituted-fonts.md"],"kind":"replace"},{"part":"`Symbol` と `ZapfDingbats` の代替をしない","by":["docs/adr/0078-substitute-system-fonts.md"],"kind":"supplement"},{"part":"製版（`rip`）で代替のグリフを描くことと、引けない文字の送りだけを進めること","by":["docs/adr/0139-stop-rip-on-fonts-that-are-not-embedded.md"],"kind":"replace"}]

## 文脈

shem は、フォントのプログラムを埋め込んだ Type1、TrueType、Type0 のフォントだけを描く（[ADR 0047](0047-render-embedded-simple-truetype-fonts.md)、[0050](0050-render-embedded-type1c-fonts.md)、[0051](0051-render-embedded-type1-fontfiles.md)、[0055](0055-render-embedded-opentype-fonts.md)、[0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)）。
汎用の PDF には、標準の 14 のフォントを埋め込まずに使うものや、TrueType Collection、可変フォント、CFF2、MMType1 のフォントがある。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 2c の残りにあたる。
メンテナーは、埋め込まないフォントには、自由なライセンスのメトリック互換の代替を同梱すると決めた（2026-12-09）。
メンテナーは、埋め込まない CJK のフォントにも、等幅を含めて Noto CJK を同梱すると決めた（2026-12-09）。
フォントを実行の時に取得する案は、通信が要り、オフラインで結果が変わるので採らなかった（同じ日）。
ToUnicode から字を引く代替と、Devanagari、Bengali、Arabic の整形は、[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) で決める。
Type3 のフォントは [ADR 0075](0075-type3-fonts.md) で決める。

## 調査した事項

### 今の振る舞い

- フォントの `Subtype` は `Type0`、`TrueType`、`Type1` だけを読み、ほかは `unsupported font Subtype` のエラーにする（[src/font.rs:396-405](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font.rs#L396-L405)）。
- CIDFont の `Subtype` が `CIDFontType0` と `CIDFontType2` のほかなら、`unsupported CIDFont Subtype` のエラーにする（[src/font.rs:474](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font.rs#L474)）。
- フォントのプログラムが無ければ、`font program not embedded` のエラーにする（[src/font.rs:510](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font.rs#L510)、[src/font.rs:541](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font.rs#L541)）。
- TrueType の読み込みは、次をエラーにする（[src/font/truetype.rs:184-227](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font/truetype.rs#L184-L227)、[src/font/truetype.rs:435](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font/truetype.rs#L435)）。
  - `FontFile2` の CFF のアウトライン（`OTTO`）
  - TrueType Collection（`ttcf`）
  - `fvar` を持つ可変フォント
  - `CFF2`
  - `SCALED_COMPONENT_OFFSET` の複合グリフ
- CFF は、二つ以上のフォントを持つものと、Top DICT の PostScript をエラーにする（[src/font/cff.rs:795](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font/cff.rs#L795)、[src/font/cff.rs:809](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font/cff.rs#L809)）。

### 代替のフォントのライセンス（2026-12-09 に各ページを読んだ）

| ファミリー | ライセンス | 同梱 | 対応する標準のフォント | 形式 |
| --- | --- | --- | --- | --- |
| Liberation Serif、Sans、Mono（[liberationfonts/liberation-fonts](https://github.com/liberationfonts/liberation-fonts)） | SIL Open Font License 1.1 | 「may be bundled, redistributed and/or sold with any software」。著作権の表示とライセンスの文を添える。変えた版は予約名（Liberation）を使えない | Times New Roman、Arial、Courier New とのメトリック互換をうたう。Symbol と ZapfDingbats は無い | TTF |
| TeX Gyre Termes、Heros、Cursor（[GUST](https://www.gust.org.pl/projects/e-foundry/tex-gyre)） | GUST Font License（LPPL 1.3c と同じ） | LPPL 1.3c の条件（全文は読んでいない） | URW Nimbus からの派生。読んだページにメトリック互換の記述は無かった | Type 1、OTF |
| URW base 35（[ArtifexSoftware/urw-base35-fonts](https://github.com/ArtifexSoftware/urw-base35-fonts)） | AGPL-3.0 と、PostScript と PDF の文書に含める例外 | プログラムに同梱する例外は無い。MIT の shem には同梱できない | PostScript の 35 のフォントの代替 | Type 1、OTF、TTF |

Symbol と ZapfDingbats の、同梱できる自由な代替は、ここで読んだ範囲には無かった。

### CJK の代替のフォント（2026-12-09 に確かめた）

- Noto Sans CJK と Noto Serif CJK のライセンスは、SIL Open Font License 1.1 である（[Sans/LICENSE](https://github.com/notofonts/noto-cjk/blob/main/Sans/LICENSE)、[Serif/LICENSE](https://github.com/notofonts/noto-cjk/blob/main/Serif/LICENSE)）。
  OFL は、著作権の表示とライセンスの文を添えれば、ソフトウェアに同梱してよいとする。
  フォントの `name` の著作権の表示は「Copyright 2014-2021 Adobe」で始まる（`strings` で読んだ）。
- 全地域のフォントをまとめた OpenType Collection（OTC）の大きさは、次のとおりである（`gh api repos/notofonts/noto-cjk/contents/<パス>` の `size`）。
  Sans の 2 つはコミット [165c01b4](https://github.com/notofonts/noto-cjk/commit/165c01b46ea533872e002e0785ff17e44f6d97d8)、Serif の 2 つはコミット [9b0f1436](https://github.com/notofonts/noto-cjk/commit/9b0f1436e455d902de067a2501422e5dc71ad16b) が最後の変更である。

| ファイル | バイト |
| --- | --- |
| `Sans/OTC/NotoSansCJK-Regular.ttc` | 19,484,784 |
| `Sans/OTC/NotoSansCJK-Bold.ttc` | 20,050,760 |
| `Serif/OTC/NotoSerifCJK-Regular.ttc` | 26,411,360 |
| `Serif/OTC/NotoSerifCJK-Bold.ttc` | 27,397,052 |

- `NotoSansCJK-Regular.ttc` と `NotoSerifCJK-Regular.ttc` を、作業用のスクリプトで読んで、次を確かめた。
  - Sans は 10 のフォントを持つ。`NotoSansCJK{jp,kr,sc,tc,hk}-Regular` と、等幅の `NotoSansMonoCJK{jp,kr,sc,tc,hk}-Regular` である。
  - Serif は 5 のフォントを持つ。`NotoSerifCJK{jp,kr,sc,tc,hk}-Regular` である。等幅は無い。
  - 一つのファイルの中のフォントは、どれも同じ位置の `CFF` を指し、輪郭を共有する。`cmap`、`GSUB`、`hmtx` などはフォントごとに持つ。
  - どのフォントも、`cmap` の形式 4（`3, 1`）と形式 12（`3, 10`）を持つ。
  - `GSUB` の `vert` の機能の lookup は、どのフォントでも単一置換（型 1）で、拡張（型 7）を使わない。
  - CFF の ROS の文字列 `AdobeIdentity` を持つ（`grep -a -c`）。日本語だけの `NotoSansJP-Regular.otf` を読んだときは、ROS が `Adobe-Identity-0` で、CID の数が 65,529 だった。
    PDF の Adobe-Japan1 などの CID の並びではないので、PDF の CID を、そのまま引けない。
- shem は、`src/font/cmap/adobe/` に、Adobe-Japan1 の `UniJIS-UTF16-H`、Adobe-GB1 の `UniGB-UTF16-H`、Adobe-CNS1 の `UniCNS-UTF16-H`、Adobe-Korea1 の `UniKS-UTF16-H` を持つ。どれも `usecmap` を使わない（`grep usecmap`）。
  H は、縦の字形の CID 7887 を U+FE11 に写す（`UniJIS-UTF16-H:14455`）。
  H で二つ以上の Unicode に写る CID には、最も小さい値が康熙部首になるものがある（CID 1200「一」は U+2F00 と U+4E00）。
- 今の TrueType の `cmap` の読み取りは、形式 0、4、6 だけを読む（[src/font/truetype/simple_map.rs:118](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font/truetype/simple_map.rs#L118)）。
- shem には、`GSUB` を読む処理が無い（`rg GSUB src` は一件も無い）。
- 今の CIDFontType0 の経路は、OpenType から CFF を取り出し、CID から charset でグリフを引く（[src/font/cff.rs:909-914](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font/cff.rs#L909-L914)）。

## 実装すること

### 埋め込まないフォントの代替

- Liberation Serif、Sans、Mono の Regular、Bold、Italic、Bold Italic の 12 のファイルを、`fonts/liberation/` に置き、`include_bytes!` でバイナリに入れる。ライセンスの文と著作権の表示を、同じディレクトリと README に置く。ファイルは変えない（予約名の条件のため）。
- 単純フォント（`Type1`、`TrueType`）と、`MMType1` のうちプログラムを埋め込まないものは、次の順で代替を選ぶ。
  1. `BaseFont` から接頭辞（`ABCDEF+`）と、`,` か `-` から後ろの字体の名前を除いた名前が、次の表にあれば、その代替を使う。
     表はこの ADR で決めるもので、規格の表ではない。

     | 名前 | 代替 |
     | --- | --- |
     | `Times`、`TimesNewRoman`、`TimesNewRomanPS`、`TimesNewRomanPSMT` | Serif |
     | `Helvetica`、`Arial`、`ArialMT` | Sans |
     | `Courier`、`CourierNew`、`CourierNewPS`、`CourierNewPSMT` | Mono |

  2. それ以外は、`FontDescriptor` の `Flags` の `FixedPitch` なら Mono、`Serif` なら Serif、どちらでもなければ Sans。
  3. 太さは、名前の `Bold` か、`FontWeight` が 600 以上で選ぶ。
     斜体は、名前の `Italic` か `Oblique` か、`ItalicAngle` が 0 でないか、`Flags` の `Italic` で選ぶ。
- 文字のコードは、フォントの符号化（`Encoding` と `Differences`、無ければ標準の符号化）でグリフの名前にし、Adobe Glyph List で Unicode にして、代替の `cmap` でグリフを引く。
  引けなければ、グリフを描かず、送りだけを進める（ToUnicode があれば [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) の手順を使う）。
- 送りの幅は、今と同じく PDF の `Widths` を使う。`Widths` が無い標準の 14 のフォントは、代替の `hmtx` の幅を使う。標準の 14 でないフォントに `Widths` が無ければ、今と同じエラーにする。グリフを幅に合わせて伸縮しない。
- `Symbol` と `ZapfDingbats` と、記号のフォント（`Flags` の `Symbolic` で、`Encoding` を持たないもの）を埋め込まなければ、今と同じく `font program not embedded` のエラーにする。

### 埋め込まない CJK のフォントの代替

- 上の表の 4 つの OTC を、`fonts/noto-cjk/` に置き、`include_bytes!` でバイナリに入れる。
  ライセンスの文と著作権の表示を、同じディレクトリと README に置く。
  ファイルは変えない。
- `CIDSystemInfo` の `Ordering` が `Japan1`、`GB1`、`CNS1`、`Korea1` の CIDFont で、プログラムを埋め込まないものに、この代替を使う。
- 地域は、`Ordering` で決める。`Japan1` は `jp`、`GB1` は `sc`、`Korea1` は `kr` とする。`CNS1` は、Type0 の `Encoding` の CMap の名前が `HKscs` で始まれば `hk`、そうでなければ `tc` とする。
- 字体は、CIDFont の辞書（`DescendantFonts` の要素）の `BaseFont` と `FontDescriptor` で、次の順に選ぶ。
  名前は、`BaseFont` から接頭辞を除き、`#xx` を戻したバイト列とする。
  名前が語を「含む」とは、語の ASCII のバイト列か、語を次の符号化にしたバイト列のどれかを含むことをいう。
  符号化は、UTF-8 と UTF-16BE と、地域の符号化（`jp` は Shift_JIS、`sc` は GBK、`tc` と `hk` は Big5、`kr` は UHC）である。
  1. 名前が、地域の Serif の語のどれかを含めば Serif とする。
  2. そうでなく、`Flags` の `FixedPitch` が立つか、名前が `Mono` を含めば、等幅（`NotoSansMonoCJK`）とする。
  3. そうでなく、名前が地域の Sans の語のどれかを含めば Sans とする。
  4. そうでなく、`Flags` の `Serif` が立てば Serif、立たなければ Sans とする。
  5. 名前が `Bold` を含むか、`W` の直後に十進の数字の並びが続きその値が 6 以上か、`FontWeight` が 600 以上なら Bold、そうでなければ Regular とする。

  | 地域 | Serif の語 | Sans の語 |
  | --- | --- | --- |
  | `jp` | `Mincho`、`Ryumin`、明朝 | `Gothic`、`Maru`、ゴシック |
  | `sc` | `Song`、`Sun`、`Kai`、宋、楷 | `Hei`、黑 |
  | `tc`、`hk` | `Ming`、`Sung`、`Kai`、明、宋、楷 | `Hei`、黑 |
  | `kr` | `Batang`、`Myeongjo`、바탕、명조 | `Dotum`、`Gulim`、`Gothic`、돋움、굴림、고딕 |

  表はこの ADR で決めるもので、規格の表ではない。
- CID は、次のとおり代替のグリフ ID にする。
  1. CMap で文字のコードを CID にする手順（notdef の対応と CID 0 の規則を含む）は、今と同じとする。
  2. CID の Unicode の候補を、`Ordering` の Unicode の CMap（`UniJIS-UTF16-H`、`UniGB-UTF16-H`、`UniCNS-UTF16-H`、`UniKS-UTF16-H`）の対応を逆に引いて集める。`WMode` によらず、H だけを使う（縦の字形の CID、たとえば CID 7887 は、H で縦書きの形の U+FE11 に写る）。
  3. 候補を、CJK 部首補助と康熙部首（U+2E80〜U+2FDF）でないものを先に、それぞれの中では値の小さい順に並べ、代替の `cmap` で最初に引けたグリフ ID を使う。
  4. `WMode` 1 なら、そのグリフ ID に `GSUB` の `vert` の機能の単一置換（型 1）を当てる。`vert` は、文字体系 `kana`、`hani`、`hang`、`DFLT` の順に既定の言語系を探し、最初に見つかったものを使う。
  5. どの候補も引けなければ、グリフを描かず、送りだけを進める（ToUnicode があれば [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) の手順を使う）。
- 代替の輪郭は、CFF の charset を通さず、グリフ ID で直に引く。
- 代替の `cmap` は、形式 12（`3, 10`）を使い、無ければ形式 4（`3, 1`）を使う。今の読み取りに形式 12 を足す。
- `GSUB` は、`vert` の単一置換（型 1）だけを読む。
- 送りと縦書きの位置は、今と同じく PDF の `W`、`DW`、`W2`、`DW2` を使う。
- `Ordering` がこの 4 つでない埋め込まない CIDFont は、[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) で扱う。
- 代替で描いたことは、[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) の警告の形で、内容 `substituted <代替のファイルの名前> for <BaseFont>` として書く。OTC のフォントは、ファイルの名前の代わりに `NotoSansCJKjp-Regular` のような PostScript 名を書く。
  `BaseFont` の ASCII の印字できる文字でないバイトは `#xx` で書く。
  ライブラリと wasm は、この警告を返さない。

### 残りの形式

| 形式 | 扱い |
| --- | --- |
| `MMType1` | 埋め込んだプログラムを `Type1` と同じに読む（インスタンスのフォントとして書かれたもの）。埋め込まないものは上の代替 |
| `FontFile2` の `OTTO` | `FontFile3` の `OpenType` と同じに読む |
| TrueType Collection | `BaseFont` の名前と `name` の PostScript 名が合うフォントを、無ければ最初のフォントを使う |
| 可変フォント（`fvar`） | 既定のインスタンスで描く（`gvar` と `HVAR` を使わない） |
| `CFF2` | 既定のインスタンスで描く。`vsindex` と VariationStore から領域の数 k を求め、`blend` の被演算子 n×(k+1)+1 個のうち、既定の値の n 個を残して差分を捨てる |
| `SCALED_COMPONENT_OFFSET` | 位置 (dx, dy) にも部品の 2×2 の変換を掛けてから足す。`ARGS_ARE_XY_VALUES` の無い点の照合は、今のとおりエラーにする |
| CFF の二つ以上のフォント | `BaseFont` の名前と合うフォントを、無ければ最初のフォントを使う |
| CFF の Top DICT の PostScript | 読み飛ばす |

## 実装しないこと

- Symbol と ZapfDingbats の同梱の代替（システムフォントでの代替は [ADR 0078](0078-substitute-system-fonts.md)）。
- `Identity` などの、Adobe の文字集合でない埋め込まない CIDFont の代替（[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md)）。
- Serif の等幅（Noto CJK に無い）。
- `GSUB` の `vert` のほかの機能（`vrt2`、合字、字形の選択）。
- 代替のグリフを `Widths` に合わせる伸縮。
- 可変フォントの既定でないインスタンス（PDF は軸の値を持たない）。
- URW base 35 の同梱（ライセンスが合わない）。

## 不変条件

- `I1`: フォントのプログラムを埋め込んだ PDF の出力は、今と同じである。
- `I2`: 代替は、`BaseFont`、`Flags`、`FontWeight`、`ItalicAngle` だけで決まり、同じ入力に同じ代替を選ぶ。
- `I3`: 代替で描いた文字の送りは、`Widths` があればそれと同じである。
- `I4`: 既定のインスタンスで描いた可変フォントのグリフは、同じフォントを既定のインスタンスで静的にした TrueType のグリフと同じ覆いになる。
- `I5`: TrueType Collection から選んだフォントは、同じフォントを単独のファイルにしたものと同じ画素を描く。
- `I6`: `SCALED_COMPONENT_OFFSET` の複合グリフは、部品の位置に部品の変換を掛けて置いた単純なグリフと同じ覆いになる。
- `I7`: `Symbol`、`ZapfDingbats`、記号のフォントを埋め込まなければ、今と同じエラーになる。
- `I8`: 埋め込んだ `MMType1` は、同じプログラムを `Type1` として書いたものと同じ画素を描く。
- `I9`: 埋め込まない `Japan1`、`GB1`、`CNS1`、`Korea1` の CIDFont の CID `c` は、`Ordering` の Unicode の CMap で `c` に写る候補を、部首でないものを先に値の小さい順に試して、代替の `cmap` で最初に引けたグリフで描かれる。
- `I10`: `WMode` 1 の CID は、`I9` で選んだグリフに `vert` の単一置換を当てたグリフで描かれる（`vert` に無ければ `I9` と同じグリフ）。
- `I11`: CJK の代替の地域と字体は、`Ordering`、Type0 の CMap の名前、`BaseFont`、`Flags`、`FontWeight` だけで決まる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 既存の fixture | 今と同じ | `I1` |
| 埋め込まない `Helvetica` | Liberation Sans で描く | `I2` |
| 埋め込まない `Times-BoldItalic` | Liberation Serif Bold Italic | `I2` |
| 埋め込まない `Arial,Bold` | Liberation Sans Bold | `I2` |
| 名前の知らない埋め込まないフォント、`FixedPitch` | Liberation Mono | `I2` |
| `Widths` を持つ代替 | 送りは `Widths` | `I3` |
| 可変フォントの既定のインスタンス | 静的な版と同じ | `I4` |
| 二つのフォントの TTC、`BaseFont` が二つめ | 二つめを使う | `I5` |
| `SCALED_COMPONENT_OFFSET` の部品 | 位置にも変換を掛ける | `I6` |
| 埋め込まない `Symbol` | `font program not embedded` | `I7` |
| `MMType1` の埋め込んだもの | 同じプログラムの `Type1` と同じ画素 | `I8` |
| 埋め込まない `Ryumin-Light`、`90ms-RKSJ-H`、「あ」 | `NotoSerifCJKjp-Regular` の「あ」 | `I9`, `I11` |
| 埋め込まない `GothicBBB-Medium`、`UniJIS-UCS2-H` | `NotoSansCJKjp-Regular` | `I11` |
| 埋め込まない `MS-Gothic,Bold` | `NotoSansCJKjp-Bold` | `I11` |
| 埋め込まない和文、`Identity-V`、CID 634（横の「、」） | U+3001 のグリフに `vert` を当てた縦の「、」 | `I10` |
| 埋め込まない和文、`Identity-V`、CID 7887（縦の「、」） | U+FE11 のグリフに `vert` を当てたもの | `I10` |
| 埋め込まない和文、CID 1200（「一」） | U+4E00 のグリフ（U+2F00 ではない） | `I9` |
| 名前が `HeiseiKakuGo-W5` | Regular | `I11` |
| 名前が `HeiseiKakuGo-W6` | Bold | `I11` |
| `FontWeight` 599 と 600 | Regular と Bold | `I11` |
| 名前が Shift_JIS の「ＭＳ 明朝」 | Serif | `I11` |
| 埋め込まない Japan1 の CID で、`UniJIS-UTF16-H` に無いもの | 送りだけ | `I9` |
| 埋め込まない `STSong-Light`、`UniGB-UCS2-H` | `NotoSerifCJKsc-Regular` | `I9`, `I11` |
| 埋め込まない `MSung-Light`、`UniCNS-UCS2-H` | `NotoSerifCJKtc-Regular` | `I11` |
| 埋め込まない `MSung-Light`、`HKscs-B5-H` | `NotoSerifCJKhk-Regular` | `I11` |
| 埋め込まない `HYGoThic-Medium`、`UniKS-UCS2-H` | `NotoSansCJKkr-Regular` | `I11` |
| 埋め込まない `HYSMyeongJo-Medium`、`UniKS-UCS2-H` | `NotoSerifCJKkr-Regular` | `I11` |
| 埋め込まない `KozGoPr6N-Regular`、`FixedPitch` | `NotoSansMonoCJKjp-Regular` | `I11` |
| 埋め込まない `Ryumin-Light`、`FixedPitch` | `NotoSerifCJKjp-Regular`（Serif の語が先） | `I11` |
| 埋め込まない `SourceHanMono-Bold`、Japan1 | `NotoSansMonoCJKjp-Bold` | `I11` |

## 受けいれ条件

- `A1`: 境界の表の行の PDF をテストの中で作って描く。
- `A2`: 同梱したフォントのライセンスの文がリポジトリと README にあることを、テストで確かめる。
- `A3`: リリースビルドのバイナリと `shem.wasm` の大きさの増分を計って、PR に書く（手で確かめる）。

## テスト設計

テストの名前は `adr0067_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 既存のゴールデンを通す。
- `I2`: 名前と `Flags` の組の表で、選ぶ代替を確かめる。
- `I3`: 代替で描いた文字の位置を、`Widths` から求めた位置と比べる。
- `I4`: テストの中で作る小さな可変の TrueType と、その静的な版を描き比べる。
- `I5`: テストの中で二つの TrueType を TTC にまとめて描き比べる。
- `I6`、`I7`、`I8`: 境界の表の行の PDF で確かめる。
- `I9`、`I10`: 境界の表の行の PDF の画素を、代替のフォントのグリフを直に描いた画素と比べる。
- `I11`: 名前と `Flags` と `FontWeight` の組の表で、選ぶ字体を確かめる。
- `A3`: main とブランチのリリースビルドの大きさを `ls -l` で比べる。

## 前の ADR の変更と仕様書の更新

- 埋め込まないフォントをエラーにする決まりと、TrueType と CFF の形式の制限（[ADR 0047](0047-render-embedded-simple-truetype-fonts.md)、[0050](0050-render-embedded-type1c-fonts.md)、[0055](0055-render-embedded-opentype-fonts.md)）を、この ADR で置き換える。
  採択の後に、それぞれのステータスに記録する。
- 仕様書の「文字」の節と、README の依存とライセンスの記述を書き直す。

## トレードオフ

- 同梱する 16 のファイルで、バイナリと `shem.wasm` が大きくなる。CJK の 4 つの OTC だけで 93,343,956 バイトある。増分は `A3` で計る。
  地域ごとのサブセットを別々に入れるより小さい（日本語、簡体字、繁体字のサブセットの Sans と Serif の Regular と Bold だけで 90,186,528 バイトあり、等幅と韓国語を含まない）。
- 代替は元のフォントと字形が違う。送りは `Widths` に合わせるので、行の長さと改行の位置は変わらない。
- Symbol と ZapfDingbats を埋め込まない PDF は、今と同じく描けない。

## 参考文献

- [ADR 0047](0047-render-embedded-simple-truetype-fonts.md)
- [ADR 0050](0050-render-embedded-type1c-fonts.md)
- [ADR 0051](0051-render-embedded-type1-fontfiles.md)
- [ADR 0055](0055-render-embedded-opentype-fonts.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0004](0004-glyph-outlines-cid-mapping-and-vertical-writing.md)
- [ADR 0044](0044-read-embedded-cid-cmaps.md)
- [ADR 0046](0046-load-predefined-cjk-cmaps.md)
- [ADR 0062](0062-reconstruct-broken-cross-reference-tables.md)
- [ADR 0075](0075-type3-fonts.md)
- [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)
- ISO 32000-2:2020 9.6.2.2（標準の 14 のフォント）、9.8（フォントの記述子）
- GUST Font License（2009-06-22）
- Adobe Glyph List
- SIL Open Font License 1.1（Liberation、Noto CJK）
- [notofonts/noto-cjk](https://github.com/notofonts/noto-cjk)
- Adobe の CMap（[src/font/cmap/adobe/README.md](../../src/font/cmap/adobe/README.md)）
- OpenType 1.9 `GSUB`（`vert`）、OpenType Collection
- OpenType 1.9（`fvar`、`CFF2`、`glyf`）
