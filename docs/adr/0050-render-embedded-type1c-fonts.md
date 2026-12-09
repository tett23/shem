# ADR 0050: 単純 Type 1 の埋め込み Type1C を描く

Status: superseded [{"part":"埋め込まないフォントのエラー、二つ以上のフォントの CFF と Top DICT の PostScript のエラー","by":["docs/adr/0067-substitute-fonts-and-remaining-font-programs.md"],"kind":"replace"}]

## 文脈

[ADR 0034](0034-sequence-static-pdf-rendering.md) の 2c は、単純 Type 1 の描画を含む。単純フォントは文字コードをグリフ名に対応させる。まず、既存の CFF の輪郭処理を使える `FontFile3 /Subtype /Type1C` を扱い、PDF のエンコーディングとフォント内蔵のエンコーディングをグリフの選択に使う。

## 調査した事項

ISO 32000-1 の表 126 は、単純 Type 1 に埋め込む CFF を `FontFile3` の `/Subtype /Type1C` で表す。9.6.6.2 は、Type 1 のグリフを名前で選び、PDF の `Encoding` でフォント内蔵の対応を書き換えられると定める。表 114 は、埋め込みフォントのエンコーディング辞書で `BaseEncoding` が省略されたとき、フォント内蔵の対応を基底にする。

Adobe Technical Note #5176 の第 10、12、13 節は、名前付きの CFF でグリフの名前を識別する番号を SID とし、`charset` がグリフ ID 順の SID を持つと定める。SID は定義済みの文字列、またはフォントの `String INDEX` を指す。CFF の `Encoding` には Standard、Expert、およびフォント固有の対応を指定できる。

現在の `src/font/cff.rs` は CID-keyed の CFF で `charset` 形式 0、1、2 を読み、名前付きの CFF の `String INDEX` をグリフの選択に使わない。[ADR 0049](0049-read-simple-truetype-encoding-dictionaries.md) の差分の構文は、単純 Type 1 の `Encoding` でも使える。

## 実装すること

### CFF のフォントを読む

`/Subtype /Type1` のフォント辞書で、`FontDescriptor` の `FontFile3 /Subtype /Type1C` を読む。CFF 1 の名前付きフォントを一つ含むストリームを扱う。グリフ ID 0 を `.notdef` とする。輪郭に使う Type 2 charstring と `FontMatrix` の対応範囲は、既存の CFF と同じにする。

`charset` からグリフ ID 順の SID を得る。定義済みの ISOAdobe、Expert、ExpertSubset と、フォント固有の形式 0、1、2 を扱う。各 SID は定義済みの文字列か `String INDEX` の要素に解決する。グリフ数を超える範囲、欠けた文字列、重複したグリフ名は、フォント読み込み時にエラーにする。

フォント内蔵の `Encoding` は、CFF の Standard、Expert、形式 0、1、および補足エントリを扱う。CFF の `Encoding` が省略された場合は、CFF の Standard を使う。定義済みの対応では、フォントにあるグリフ名を引く。フォント固有の対応では、形式 0、1 のコードにグリフ ID 1 から順に割り当てる。補足エントリでは、主表でコードを割り当てたグリフを SID で参照する。存在しないグリフや主表にない補足の参照先、同じコードの重複はエラーにする。

### PDF の文字コードからグリフを選ぶ

PDF の `Encoding` が省略された場合は、CFF の内蔵エンコーディングを使う。名前付きエンコーディングは `WinAnsiEncoding`、`MacRomanEncoding`、`MacExpertEncoding` を扱う。辞書に `BaseEncoding` があればその名前付きの対応を使い、省略された場合は CFF の内蔵エンコーディングを使う。その上に `Differences` を適用する。

差分の構文と検査は [ADR 0049](0049-read-simple-truetype-encoding-dictionaries.md) と同じにする。差分を適用した後も、未定義のコードは未定義のまま扱う。グリフ名をフォントの名前と直接照合し、名前が欠けるか、対応するグリフがなければ `.notdef` を使う。

`FirstChar` から `LastChar` までは、文字コードから `Widths` を引く。その範囲外では `MissingWidth` を使い、省略時は 0 とする。`0x20` に `Tw` を適用し、輪郭はグリフ ID で共有する。ページと Form のどちらも既存の文字の配置、描画モード、クリップを使う（[ADR 0047](0047-render-embedded-simple-truetype-fonts.md)）。

## 実装しないこと

`FontFile` に埋め込む生の Type 1、`MMType1`、外部フォントと標準 14 フォントの代替、OpenType を入れた `FontFile3` は後続の実装単位で扱う。CFF の Top DICT に埋め込まれた PostScript は実行せず、該当するフォントは描画前にエラーにする。

## 不変条件

- `I1` CFF のグリフ名は `charset` の SID と文字列から決まり、PDF のコードはその名前に従って輪郭を選ぶ。
- `I2` 内蔵エンコーディングか指定された基底に差分を適用し、対応がないコードは `.notdef` を選ぶ。
- `I3` 字送りと `Tw` は元の文字コードで決まる。
- `I4` 不正な `charset`、エンコーディング、参照先は、出力前に検出する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| フォント固有の SID を `Differences` の名前で参照 | `String INDEX` で得た名前に対応する輪郭を選ぶ | I1, I2 |
| 内蔵の形式 1 と補足の別コードが同じグリフを指す | 同じ輪郭を選び、幅をコードごとに読む | I2, I3 |
| `BaseEncoding` を省略した辞書で一つのコードだけ変更 | そのコードを上書きし、残りは内蔵の対応を使う | I2 |
| グリフ名がフォントにない | `.notdef` を使う | I2 |
| 文字列のない SID、グリフ数を超える `charset` の範囲 | 出力前にエラーにする | I4 |

## 受けいれ条件

- `A1` Type1C の文字をページと Form で描き、期待する輪郭と配置の画素と一致する。
- `A2` 既存の Golem fixture と単純 TrueType の画像テストは [ADR 0049](0049-read-simple-truetype-encoding-dictionaries.md) の実装と同じ結果になる。

## テスト設計

- `I1` 3 種の定義済み `charset` とフォント固有の 3 形式、定義済み SID と `String INDEX` の境界を確かめる。フォント内のグリフ ID の順を文字コードの順と変える。
- `I2` CFF の Standard と Expert、内蔵の形式 0、1、補足、PDF の名前付きエンコーディング、辞書での内蔵基底と指定した基底の両方を確かめる。Type 1 の未定義コードが `StandardEncoding` で補完されず `.notdef` になることを確かめる。
- `I3`、`A1` 同じ輪郭に対応する 2 コードの幅と `Tw` を変え、ページと Form の輪郭と配置を期待画像と比較する。
- `I4` 不足や超過がある範囲、文字列のない SID、重複したグリフ名とエンコーディングのコードを確かめる。後ろのページに不正を置き、CLI が出力しないことを確かめる。
- `A2` Golem fixture の描画を変更前後で比較し、単純 TrueType の画像テストを実行する。

## トレードオフ

Type1C から始めると、輪郭の解釈を変えずに CFF の名前とコードの対応を検証できる。生の Type 1 のフォントプログラムの読み込みは、別の実装単位で検証できる。

## 参考文献

- [ISO 32000-1:2008 の表 114](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=271)、[9.6.6.2](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=272)、[9.9 と表 126](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=297)。
- [Adobe Technical Note #5176、第 10、12、13 節と付録 A〜C](https://adobe-type-tools.github.io/font-tech-notes/pdfs/5176.CFF.pdf#page=17)。
