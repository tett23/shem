# ADR 0049: 単純 TrueType のエンコーディング辞書を読む

Status: accepted-pending

## 文脈

[ADR 0047](0047-render-embedded-simple-truetype-fonts.md) は名前付きの Latin エンコーディングからグリフ名を得る。[ADR 0048](0048-render-symbolic-simple-truetype-fonts.md) はシンボル用のフォント内の対応を扱う。埋め込みフォントで PDF の文字コードとグリフ名を個別に対応させるため、[ADR 0034](0034-sequence-static-pdf-rendering.md) の 2c のうち、単純 TrueType のエンコーディング辞書を扱う。

## 調査した事項

ISO 32000-1 の表 114 は、エンコーディング辞書の任意の `BaseEncoding` に `WinAnsiEncoding`、`MacRomanEncoding`、`MacExpertEncoding` のいずれかを指定できると定める。`Differences` には、開始コードと、それに続く一つ以上のグリフ名を並べる。開始コードの並び順は自由だが、更新する範囲は重複できない。Annex D は `StandardEncoding` と `MacExpertEncoding` の対応を記載する。

表 114 は、埋め込みフォントで `BaseEncoding` を省略した場合にフォント内蔵のエンコーディングを基底とする。単純 TrueType を扱う 9.6.6.4 は、`BaseEncoding` の対応に `Differences` を適用し、未定義のコードを `StandardEncoding` で埋めると定める。PDFium の `LoadPDFEncoding` は、TrueType の辞書で基底が内蔵エンコーディングのままなら `StandardEncoding` を使う。

## 実装すること

### グリフ名を決める

`Nonsymbolic` が設定された埋め込み単純 TrueType で、`Encoding` に辞書を渡せるようにする。辞書に `Type` があれば `/Encoding` とする。`BaseEncoding` に対応する名前付きエンコーディングから初期値を得る。`BaseEncoding` を省略した場合は、初期値を空にして `Differences` と後段の補完を適用する。この省略時の選択は、`StandardEncoding` を使う PDFium の TrueType 描画と同じにする。

`Differences` は配列の順に読む。0〜255 の整数に続く一つ以上の名前を、整数から始まる連続したコードに割り当てる。次の整数が来たら、そのコードから新しい範囲を始める。重複、範囲外、整数より先の名前、名前を伴わない開始コード、整数と名前以外の要素はエラーにする。配列の省略と空の配列は、差分の指定がない場合として扱う。

差分の適用後、グリフ名がまだ決まっていないコードだけを `StandardEncoding` で補う。`/.notdef` はグリフ ID 0 の明示的な指定として扱う。得られたグリフ名は、[ADR 0047](0047-render-embedded-simple-truetype-fonts.md) の `cmap` と `post` の順で解決する。補完後もグリフ名が未定義のコードと、グリフ名に対応するグリフを得られないコードには、グリフ ID 0 を使う。字送りと `Tw` は PDF の元の 1 バイトで決める。

辞書の基底と名前付きの `Encoding` に `MacExpertEncoding` を追加する。名前付きのエンコーディングでは、辞書用の `StandardEncoding` による補完を行わない。`Symbolic` が設定されたフォントでは、[ADR 0048](0048-render-symbolic-simple-truetype-fonts.md) のとおり `Encoding` を解決せず、フォント内の対応を使う。

## 実装しないこと

単純 Type 1、外部フォント、フォント内蔵のグリフ名への暗黙の逆引きは後続の実装単位で扱う。

## 不変条件

- `I1` 辞書を使う単純 TrueType のグリフ名は、基底、重複しない差分、未定義コードの補完の順に決まる。
- `I2` 輪郭の対応を差分で変更しても、幅と `Tw` の適用は元のコードで決まる。
- `I3` 辞書の型、基底名、差分の構文やコードの範囲が不正であれば描画前にエラーになる。
- `I4` `Symbolic` が設定されたフォントは、エンコーディング辞書の内容にかかわらず同じ輪郭と配置を使う。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `/BaseEncoding /WinAnsiEncoding /Differences [65 /B /A]` | コード 65 で B、66 で A の輪郭を選び、幅はそれぞれ 65 と 66 の値を使う | I1, I2 |
| 基底なしで `/Differences [65 /.notdef]` | 65 はグリフ ID 0、66 は `StandardEncoding` の B を使う | I1 |
| `[255 /A 0 /B]` | 二つの範囲を順不同で適用する | I1 |
| `[255 /A /B]` または `[65 /A 65 /B]` | 範囲外または重複として描画前にエラーにする | I3 |
| `Symbolic` と不正な `Differences` | フォント内の対応に従って描画する | I4 |

## 受けいれ条件

- `A1` 差分を持つ単純 TrueType をページと Form で描き、明示した輪郭と配置の画素に一致させる。
- `A2` [ADR 0047](0047-render-embedded-simple-truetype-fonts.md) の名前付きエンコーディング、[ADR 0048](0048-render-symbolic-simple-truetype-fonts.md) のシンボル用のフォントと既存 Golem fixture の出力が、変更前と一致する。

## テスト設計

- `I1` 基底を省略した辞書、三つの名前付きの基底、未定義コードの補完、空と順不同の差分、`/.notdef`、名前付き `MacExpertEncoding` を確かめる。名前付きエンコーディングと辞書で補完が異なるコードを一つ使う。
- `I2`、`A1` 差分で同じ輪郭を指す二つのコードに異なる幅を設定し、`0x20` に差分があっても `Tw` が適用されることを画素で確かめる。ページと Form のフォント資源から同じ辞書を参照する。
- `I3` 未対応の基底名と不正な型、範囲 255 の末尾と超過、重複、整数と名前の並びの不正を確かめる。後ろのページの検査で異常を検出し、先のページも出力しないことを CLI で確かめる。
- `I4`、`A2` シンボル用のフォントに差分を付けて画素を比較する。名前付きエンコーディングと Golem fixture の回帰テストも行う。

## トレードオフ

グリフ名の対応を辞書から一度組み立てると、描画のたびに差分をたどる処理が不要になる。`BaseEncoding` のない辞書でフォント内蔵のコードと異なる名前が選ばれる場合は、差分による指定と `StandardEncoding` の補完が描画を決める。

## 参考文献

- [ISO 32000-1:2008 の表 114 と Differences の構文](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=271)、[9.6.6.4](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=274)、[Annex D.4](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=673)。
- [PDFium の LoadPDFEncoding](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/core/fpdfapi/font/cpdf_simplefont.cpp#71)（調査時の blob `bb3d077c8c0bb8a3ab47e681d21c17e65edf3962`）。
