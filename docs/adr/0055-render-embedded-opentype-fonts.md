# ADR 0055: PDF に埋め込まれた OpenType フォントを描く

Status: superseded [{"part":"CFF2、フォントコレクション、fvar の可変フォント、FontFile2 の OTTO のエラー","by":["docs/adr/0067-substitute-fonts-and-remaining-font-programs.md"],"kind":"replace"}]

## 文脈

[ADR 0034](0034-sequence-static-pdf-rendering.md#依存関係と実装順) の 2c では、埋め込まれたフォントの輪郭を既存の文字配置に接続する。
[ADR 0047](0047-render-embedded-simple-truetype-fonts.md) と [ADR 0050](0050-render-embedded-type1c-fonts.md) は、単純フォントの TrueType と CFF をそれぞれ扱う。
同じ種類の輪郭を OpenType に収めた PDF でも、フォントの辞書に従ってグリフを選び、ページと Form XObject で描画する。

## 調査した事項

ISO 32000-1 の表 126 は、PDF 1.6 からフォント記述子の `FontFile3` に `/Subtype /OpenType` を認める。
表 126 は、`TrueType` と `CIDFontType2` に TrueType の `glyf` テーブル、`Type1` と `CIDFontType0` に CFF 1 の `CFF ` テーブルを組み合わせる。
`CIDFontType0` には、CID でグリフを識別する CFF と、グリフ名で識別する CFF の両方を認める。
同規格の 9.9 は、辞書ごとに既存の TrueType または CFF のグリフ選択規則を参照する。
同規格の 9.8.1 は、一つのフォント記述子に埋め込みフォントのキーを高々一つ認める。

OpenType のテーブルディレクトリは、テーブル名を表す 4 バイトのタグごとに、ファイル先頭からのオフセットとバイト長を記録する。
`sfntVersion` は TrueType の輪郭に `0x00010000`、CFF の輪郭に `OTTO` を使う。
現行の shem は `FontFile` を Type 1、`FontFile2` を TrueType として読む。
`FontFile3` は `Type1C` または `CIDFontType0C` の CFF データとして読む。
CFF の既存の CID 検索は、CID で識別するフォントでは charset を引き、グリフ名で識別するフォントでは CID をグリフ ID として扱う。

## 実装すること

フォント記述子の `FontFile3` が `/Subtype /OpenType` のときは、[ADR 0039](0039-render-page-boxes-and-resolve-form-resources.md#pdf-の版と-form) が定める有効な PDF の版が 1.6 以上であれば、[ADR 0035](0035-decode-pdf-filter-chains.md) のストリーム復号を通して OpenType を読む。
フォントの復号には、既存の埋め込みフォントと同じ出力上限を適用する。
埋め込みフォントのキーが複数ある PDF でも従来の結果を保つため、`Type1` では `FontFile`、`TrueType` と `CIDFontType2` では `FontFile2` の解決結果が `null` 以外であれば、そのキーだけを使う。
解決時のエラーや、選んだ値の型またはデータのエラーは、そのまま返す。

OpenType のテーブルディレクトリは既存の TrueType 用の読み取り処理を共用する。
ディレクトリ全体が復号済みストリームに収まること、タグが重複しないこと、および各テーブルの範囲がストリームに収まることを検査する。
タグ `CFF ` の末尾は ASCII の空白一つである。
対応する輪郭形式と必須テーブルは次のとおりとする。

| PDF のフォント辞書 | `sfntVersion` | 必須テーブル | グリフの選び方 |
| --- | --- | --- | --- |
| `TrueType` | `0x00010000` | `head`、`hhea`、`hmtx`、`maxp`、`loca`、`glyf`、`cmap` | 既存の `cmap` とエンコーディングの規則を使う |
| `CIDFontType2` | `0x00010000` | `head`、`hhea`、`hmtx`、`maxp`、`loca`、`glyf` | 既存の `CIDToGIDMap` の規則を使う |
| `Type1` | `OTTO` | `CFF `、`cmap` | グリフ名で識別する CFF を読み、単純 Type 1 のエンコーディングを適用する |
| `CIDFontType0` | `OTTO` | `CFF `、`cmap` | CFF が CID でグリフを識別する場合は charset を引く。グリフ名で識別する場合は CID をグリフ ID として使う |

TrueType の輪郭は既存の TrueType の読み取り処理に渡す。
CFF 1 の輪郭は、`CFF ` テーブルで指定されたバイト範囲だけを、既存の CFF の読み取り処理に渡す。
`hhea` と `hmtx`、CFF 1 に伴う `cmap` は、表に従って存在と範囲を検査する。
これらのテーブルの内容は描画に使わない。
単純 TrueType で使う `cmap` の内容は既存のグリフ選択の処理で検査する。
字送りと縦書きの位置は、既存のフォントと同じく PDF の幅と縦書き用メトリクスで決める。
ヒント命令に付随する `cvt `、`fpgm`、`prep` は、テーブルディレクトリでの範囲検査だけを行う。
カラーやビットマップのテーブルがあっても、表の条件を満たすフォントはモノクロの輪郭を描く。

テーブルが不足している場合や、版、フォント辞書の型、輪郭形式の組み合わせが範囲外の場合は、事前検査でフォントのエラーを返す。
`fvar` がある可変フォントも対象外とする。
フォントのエラーでは、[ADR 0053](0053-mark-unrenderable-static-content.md) に従い `--on-unsupported mark` でも画像を出力しない。

## 実装しないこと

CFF2、OpenType Collection、可変フォント、カラーグリフ、ビットマップグリフ、OpenType のレイアウト機能は後続の実装単位で扱う。
テーブルのチェックサム検査と、TrueType や CFF のヒントの実行はこの変更の範囲外とする。

## 不変条件

- `I1`: 同じ輪郭とグリフ選択を持つフォントを従来の埋め込みキーと `FontFile3 /OpenType` で表したとき、画素と字送りが一致する。
- `I2`: テーブルディレクトリの切断、復号済みストリームの外を指すテーブル、重複するタグ、必須テーブルの欠落、および CFF のテーブル外を指す参照は、描画前にエラーになる。
- `I3`: 描画に使う OpenType が有効な PDF の版、フォント辞書と輪郭形式の組み合わせ、または対応するフォント形式の条件を満たさなければ、選択した全ページの画像が出力されない。
- `I4`: 同じ記述子に従来の埋め込みキーと `FontFile3` の `/Subtype /OpenType` があり、従来のキーの解決結果が `null` 以外であれば、従来のキーだけでフォントの選択とエラーが決まる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 同じ CFF 1 データを `Type1C` と OpenType で埋め込み、単純 Type 1 の `Differences` でグリフを選ぶ | 同じグリフを同じ字送りで描く | I1 |
| 最後のテーブルの終端がストリームの終端と一致する場合と、1 バイト越える場合 | 前者は範囲検査に通り、後者は出力前にエラーにする | I2 |
| `CFF ` タグが二つある OpenType、または `cmap` がない単純 TrueType の OpenType | 出力前にエラーにする | I2 |
| ヘッダーが PDF 1.5 でカタログの `Version` がない PDF と、同じヘッダーでカタログが `/1.6` を指定する PDF | 前者では OpenType を拒み、後者では描画する | I3, A1 |
| 最終ページで `CIDFontType2` が `OTTO` のフォントを使う | どのページも出力しない | I3 |
| 正しい `FontFile2` と不正な OpenType、または不正な `FontFile2` と正しい OpenType を同じ記述子で参照する PDF | 前者は TrueType を描画し、後者は事前検査でエラーを返す | I4 |

## 受けいれ条件

- `A1`: 対応する各フォント辞書と輪郭の組み合わせを、ページと Form XObject で描画できる。
- `A2`: 対応済みのフォントを使う PDF は実装前後で画像が一致し、新たに描画できる OpenType の PDF はネイティブ版と Wasm 版で画素が一致する。

## テスト設計

- `I1`、`A1`: 各組み合わせをページと Form で描画し、同じ輪郭データを従来の埋め込み形式で表した PDF と画素を比較する。単純 TrueType は `Differences` とシンボル用 `cmap`、単純 Type 1 は `Differences`、`CIDFontType2` は CID とグリフ ID が異なる `CIDToGIDMap` を使う。`CIDFontType0` は CID とグリフ ID が異なる CFF と、グリフ名で識別する CFF を使う。フォント内のメトリクスとは異なる PDF の幅を指定して文字を二つ続け、横書きの字送りを比較する。縦書きの CIDFont では `W2` を指定して、二つのグリフの位置を比較する。カラーまたはビットマップのテーブルを足したフォントでは、同じモノクロの画素を確かめる。
- `I2`: 復号済みストリームで、ディレクトリの切断、重複タグ、テーブルの終端が範囲と一致する場合と 1 バイト越える場合、必須テーブルの欠落を確かめる。CFF 内の参照がテーブルの外を指す場合も確かめる。
- `I3`: PDF 1.5 とカタログで PDF 1.6 に上げた入力、辞書と輪郭の不一致、CFF2、OpenType Collection、`fvar` のある入力を確かめる。不対応のフォントを最終ページだけで使う PDF は、既定と `mark` の両方で出力が 0 枚になることを確かめる。
- `I4`: 従来のキーと OpenType を同時に持つ記述子を用意し、従来のキーが正しい場合、値の型が違う場合、データが壊れている場合、解決すると `null` になる場合を確かめる。
- `A2`: 既存のフォントと Golem の描画 fixture を実装前後で比較する。TrueType の輪郭を含む OpenType と CFF 1 の輪郭を含む OpenType の PDF を、同じ解像度でネイティブ版と Wasm 版から描画して画素を比較する。

## トレードオフ

既存の輪郭の読み取り処理を共用すると、OpenType の対応範囲は TrueType と CFF の対応済みのアウトラインに限られる。
グリフ選択と文字配置を同じ経路で処理できるため、埋め込み形式を変えたときに、どこで画素や字送りの差が生じたかを絞り込める。

## 参考文献

- [ISO 32000-1:2008](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=298) の 9.7.4.2、9.9 および表 126。
- [OpenType 仕様のテーブルディレクトリ](https://learn.microsoft.com/en-us/typography/opentype/spec/otff#table-directory)。
