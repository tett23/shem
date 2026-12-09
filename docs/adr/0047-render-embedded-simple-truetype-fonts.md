# ADR 0047: 名前付き Encoding の単純 TrueType フォントを描く

Status: superseded [{"by":["docs/adr/0048-render-symbolic-simple-truetype-fonts.md"],"part":"Symbolic と Encoding 省略時のグリフ選択"},{"by":["docs/adr/0049-read-simple-truetype-encoding-dictionaries.md"],"part":"エンコーディング辞書と MacExpertEncoding"},{"part":"フォントの辞書と字送り","by":["docs/adr/0075-type3-fonts.md"],"kind":"supplement"},{"part":"埋め込まないフォントのエラーと、複合グリフの SCALED_COMPONENT_OFFSET のエラー","by":["docs/adr/0067-substitute-fonts-and-remaining-font-programs.md"],"kind":"replace"}]

## 文脈

[ADR 0034](0034-sequence-static-pdf-rendering.md) の 2c では単純フォントも扱う。埋め込み TrueType の輪郭は Type 0 フォントの CIDFont として読めるが、単純フォントでは一つのバイトからグリフを選ぶ。まず、埋め込み TrueType と名前付きの Latin エンコーディングを扱う。

## 調査した事項

現在の `src/font/truetype.rs` は `head`、`maxp`、`loca`、`glyf` で輪郭を読み、`cmap` と `post` を使わない。文字描画は、元のコードが一バイトの 32 であるかをフォントから受け取り、`Tw` を適用する（[ADR 0044](0044-read-embedded-cid-cmaps.md)）。

ISO 32000-1 の 9.6.3 は、TrueType の単純フォントが同規格の表 111 の項目を使うと定める。9.6.6.4 は、名前付き `WinAnsiEncoding` と `MacRomanEncoding` で最初に Annex D のグリフ名を引き、フォント内の `cmap` でグリフを選ぶと定める。Microsoft Unicode の `(3, 1)` があれば Adobe Glyph List の Unicode 値を、Macintosh Roman の `(1, 0)` だけがあれば表 115 を反映した Mac OS Roman のコードを使う。該当するグリフを得られなければ `post` を調べる。

OpenType の `post` バージョン 1 は標準 Macintosh グリフ名の順を使う。バージョン 2 はその標準名とフォント固有の名前をインデックスで参照する。バージョン 3 はグリフ名を持たない。Adobe Glyph List の `glyphlist.txt` にはグリフ名と Unicode の対応があり、Adobe のライセンスは条件を満たした再配布を認める。

## 実装すること

### フォントの辞書と字送り

`/Subtype /TrueType` の単純フォントで、`FontDescriptor` の `FontFile2` に埋め込まれた TrueType と、`/WinAnsiEncoding` または `/MacRomanEncoding` を扱う。フォント記述子の `Symbolic` フラグが立つ入力は後続の実装単位で扱う。

文字列は一文字につき 1 バイトとして読み、横書きで描く。`FirstChar` と `LastChar` は 0〜255 の整数とし、`Widths` には `FirstChar` から `LastChar` までの各コードの幅を順に求める。この範囲の外は `MissingWidth` を使い、省略時は 0 とする。幅を 1,000 で割ってテキスト空間の単位に換算し、字送りは変換前のコードから選ぶ。同じグリフを共有するコードでも幅はそれぞれの値を使う。`Tw` はコード `0x20` に適用する。

### グリフの選択

PDF の文字コードから Annex D のグリフ名を引く。注記が定める別名と WinAnsi の未使用コードの対応も含める。フォントの `cmap` に `(3, 1)` があれば、それを選び、グリフ名から Adobe Glyph List で一つの Unicode 値を求める。`(3, 1)` がない場合は `(1, 0)` を選び、グリフ名を表 115 を反映した Mac OS Roman のコードに変換する。同じ名前に複数のコードがある場合は最小のコードを使う。いずれもない場合はこの実装単位の範囲外としてエラーにする。

`cmap` の形式 0、4、6 を扱う。選んだサブテーブルの形式が範囲外か、選んだサブテーブルが壊れていればエラーにする。対応が欠けるか `cmap` がグリフ ID 0 を返した場合、またはグリフ名を一つのコードに変換できなかった場合は、`post` のバージョン 1 または 2 からグリフ名を調べる。そこでもグリフを選べなければグリフ ID 0 を使う。`post` がない場合とバージョン 3 はグリフ名の対応を持たない。参照する `post` の形式が範囲外か、必要なテーブルのオフセットや対応先のグリフ ID が範囲外なら、描画前の検査でエラーにする。

Adobe Glyph List はコミット `4036a9ca80a62f64f9de4f7321a9a045ad0ecfd6` の `glyphlist.txt` を原文のまま同梱する。配布物には、同ファイルの著作権表示、ライセンスの条件、免責条項を収めた文書を添える。

グリフを選んだ後は、現在の TrueType の輪郭、キャッシュ、文字の描画モードとクリップを使う。ページと Form の両方から、今のフォント資源の解決を通して使えるようにする。

## 実装しないこと

エンコーディング辞書と `Differences`、`Encoding` を指定しない TrueType、シンボル用の `(3, 0)`、外部フォント、Type 1、標準 14 フォントの代替、OpenType 形式の `FontFile3` は後続の実装単位で扱う。

## 不変条件

- `I1` 文字列の 1 バイトにつき一つのグリフを選び、対応は PDF のエンコーディングと指定した `cmap`、`post` の順で決まる。
- `I2` 字送りに使う幅と `Tw` の適用は、変換前の文字コードから決まる。
- `I3` 不正な辞書、テーブル、使用した範囲外のグリフ ID は、出力ファイルを書く前に検出する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `(3, 1)` と `(1, 0)` が同じグリフ名に異なる輪郭を与える | `(3, 1)` の輪郭を使う | I1 |
| `cmap` に対応がなく、`post` にグリフ名がある | `post` の輪郭を使う | I1 |
| 両方でグリフを得られない | グリフ ID 0 の輪郭を使う | I1 |
| `0x20` と `0xa0` が同じグリフを指す | 幅はコード別で、`Tw` は `0x20` だけに足す | I2 |
| `FirstChar = LastChar = 255` で幅が一つ | コード 255 はその幅を使い、他は `MissingWidth` を使う | I2, I3 |
| `Widths` の長さが範囲より一つ短いか、選んだグリフ ID がグリフ数と同じ | 描画前にエラーになる | I3 |

## 受けいれ条件

- `A1` 同じ輪郭を明示的な位置に描いた期待画像と、単純 TrueType をページと Form に置いた出力の画素が一致する。
- `A2` 既存の Type 0 の Golem fixture は [ADR 0046](0046-load-predefined-cjk-cmaps.md) の実装と画素単位で一致する。
- `A3` ネイティブ版と Wasm の配布ファイルに、Adobe Glyph List のライセンス文書が付く。

## テスト設計

- `I1` Annex D の別名と未使用コード、Mac OS Roman と PDF の MacRomanEncoding の差、`cmap` の三形式、`post` の標準名と固有名、グリフ ID 0 への代替を確かめる。同じグリフ名に異なる輪郭を割り当てたサブテーブルで優先順位を確かめる。
- `I2`、`A1` 同じ輪郭で幅が異なる二つのコード、幅の範囲外、`Tw` と `Tz` を同じ PDF で使い、輪郭と配置の画素を比較する。Form のフォントはローカル資源に置く。
- `I3` 範囲が空になる辞書、幅の過不足、切れた `cmap` や `post`、範囲外のグリフ ID を検査する。後ろのページに異常を置き、CLI が出力を一つも書かずに停止することを確かめる。
- `A2` Golem fixture を変更前後で描画し、出力を比較する。
- `A3` 配布の組み立てを実行し、ネイティブ版のアーカイブと Wasm の配布ファイルに、著作権表示、条件、免責条項を含む文書が入ることを確かめる。

## トレードオフ

名前付きの二つのエンコーディングから始めると、標準の文字コードからグリフを選ぶ処理と `Widths` による配置を先に検証できる。エンコーディング辞書とシンボル用の選択規則を持つ単純 TrueType は、この段階では描画前にエラーにする。

## 参考文献

- [ISO 32000-1:2008 の 9.6.3、9.6.6.4、表 115、Annex D](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=273)。
- OpenType の [cmap](https://learn.microsoft.com/en-us/typography/opentype/spec/cmap)、[post](https://learn.microsoft.com/en-us/typography/opentype/spec/post)、[Apple の標準 Macintosh グリフ名](https://developer.apple.com/fonts/TrueType-Reference-Manual/RM06/Chap6post.html)。
- [Adobe Glyph List の固定コミット](https://github.com/adobe-type-tools/agl-aglfn/tree/4036a9ca80a62f64f9de4f7321a9a045ad0ecfd6) と [ライセンス](https://github.com/adobe-type-tools/agl-aglfn/blob/4036a9ca80a62f64f9de4f7321a9a045ad0ecfd6/LICENSE.md)。
