# ADR 0046: 定義済みの CJK CMap を同梱する

Status: accepted-pending

## 文脈

[ADR 0045](0045-inherit-cid-cmaps.md) で、Type 0 フォントの埋め込み CMap は別の埋め込み CMap や Identity を継承できる。PDF は CMap を埋め込まずに標準の名前で指定することもできる。これらの PDF を表示するため、[ADR 0034](0034-sequence-static-pdf-rendering.md) の 2c のうち、定義済み CMap を扱う。

## 調査した事項

ISO 32000-1 の表 118 は、`Identity-H` と `Identity-V` に加えて、Adobe-GB1、Adobe-CNS1、Adobe-Japan1、Adobe-Korea1 の定義済み CMap を挙げる。たとえば `GBK2K-H` は 1、2、4 バイトのコードを使う。表 119 では、`GBK2K-H` と `GBK2K-V` は PDF 1.4 から定義済みとされている。同規格の 9.7.5.2 は、同じ文字コレクションの上位の `Supplement` が下位の CID を含むと定める。9.7.5.3 の表 120 は `UseCMap` に定義済み CMap の名前を指定できると定めている。

Adobe の公開リポジトリのコミット `f5cf3bca7fdfeaceb77aa82847e974f2306c20b4` に、表 118 のうち Identity を除く 59 ファイルがある。内訳は Adobe-GB1 が 14、Adobe-CNS1 が 14、Adobe-Japan1 が 20、Adobe-Korea1 が 11 で、合計は 2,262,220 バイトである。

59 ファイルの `usecmap` の参照先はこの集合に収まり、最長の継承鎖は 3 段である。たとえば `UniJIS-UTF16-V` は `UniJIS-UTF16-H` を参照する。`cidrange` と `notdefrange` では、[ADR 0044](0044-read-embedded-cid-cmaps.md) の制約どおり、各範囲の上下限で最終バイトより前が一致する。

Adobe のライセンスは、著作権表示・条件・免責条項を添えたソースとバイナリの再配布を認める。現在の `.github/workflows/release.yml` は、ネイティブ版アーカイブに `LICENSE` と README を入れ、Wasm を単独のファイルとして配布する。

## 実装すること

### 同梱する資源

表 118 の Identity を除く 59 ファイルを、調査したコミットから原文のまま取り込み、ネイティブ版と Wasm に同梱する。出典のコミットと名前の一覧を記録し、名前からバイト列を引けるようにする。PDF のバージョンにかかわらず、同じ名前は同じ同梱資源を指す。読み込み時にホストのファイルやネットワークを参照しない。

取り込んだファイルの著作権表示を保持する。配布物には Adobe の著作権表示、ライセンスの条件、免責条項を収めた文書を添える。ネイティブ版ではアーカイブに入れ、Wasm では同じリリースの配布ファイルとして添える。

### 描画での利用

Type 0 の `Encoding` と、埋め込み CMap の `UseCMap` で 59 の名前を解決する。同梱資源は既存の CMap の構文解析を使い、本文の `CMapName` を登録名と照合する。同梱資源では本文の `usecmap` で基底の同梱資源を指定する。埋め込み CMap の本文に書く `usecmap` は、PDF の辞書の指定と照合する。登録されていない名前を指定した場合は、描画前にエラーにする。

参照する CMap と CIDFont の `Registry` と `Ordering` を照合する。`Supplement` の差だけで読み込みを拒まず、選択された CID に対応するグリフが得られない場合には [ADR 0044](0044-read-embedded-cid-cmaps.md) の代替規則を使う。`Encoding` が直接指定した CMap の `WMode` で横書きか縦書きかを選び、継承鎖全体に [ADR 0045](0045-inherit-cid-cmaps.md) の深さの上限を適用する。

## 実装しないこと

表 118 の外の CMap、外部フォント、`ToUnicode`、単純フォントは後続の実装単位で扱う。

## 不変条件

- `I1` 表 118 の Identity 以外の名前は、ネイティブ版と Wasm で同じ同梱資源を指す。
- `I2` コードの区切りと CID の対応は、同梱されたコードスペースと対応表を [ADR 0045](0045-inherit-cid-cmaps.md) の優先順位で読んだ結果に一致する。
- `I3` 書字方向は、`Encoding` が直接参照する CMap の `WMode` で決まる。
- `I4` 未登録名、異なる文字コレクション、上限を超える継承鎖は描画前にエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 表 118 の 59 の名前 | 資源を読み、参照先まで解決する | I1 |
| PDF 1.3 と PDF 1.4 が同じ `GBK2K-H` を指定 | 同じ同梱資源を解決する | I1 |
| `GBK2K-H` の 1、2、4 バイトの混在 | それぞれのコードを区切り、対応する CID を得る | I2 |
| 横書き版を継承する `UniJIS-UTF16-V` | 基底から対応を継承し、縦書きのメトリクスを使う | I2, I3 |
| 埋め込み CMap から同梱 CMap を継承し、全体が 5 段または 6 段になる | 5 段は描画でき、6 段は事前検査でエラーになる | I2, I4 |
| 登録名に似た未登録名、または異なる `Ordering` の CIDFont | 出力前にエラーになる | I4 |

## 受けいれ条件

- `A1` 横書きと縦書きで、同梱 CMap を使う PDF の画素が、同じ対応を埋め込んだ PDF の画素と一致する。ネイティブ版と Wasm の両方で一致する。
- `A2` ネイティブ版と Wasm の配布ファイルに、同梱データのライセンス文書が付く。
- `A3` 既存の Golem fixture は [ADR 0045](0045-inherit-cid-cmaps.md) の実装と画素単位で一致する。

## テスト設計

- `I1` 表 118 を基にした期待名の一覧と登録名を比較し、全資源を解析して基底を解決する。ヘッダーで宣言する PDF の版だけを変え、同じ名前で同じ対応を得ることを確かめる。
- `I2`、`I3`、`A1` 1、2、4 バイトの混在、縦書き用の上書きと基底から継承したコード、埋め込み CMap から同梱 CMap への参照を確かめる。各文字の期待 CID を元資源から確認し、同じ対応を埋め込んだ PDF の描画結果と比較する。
- `I4` `Encoding` と `UseCMap` の未登録名、文字コレクションの不一致、同梱 CMap の段も含めた深さの境界を確かめる。`Supplement` だけが異なる互換の入力も確かめる。
- `A2` 配布の組み立てを動かし、ネイティブ版のアーカイブと Wasm の配布ファイルの一覧を調べる。
- `A3` 既存の Golem fixture を変更前後で描き、出力を比較する。

## トレードオフ

原文を同梱するとネイティブ実行ファイルと Wasm のサイズが増える。原文をそのまま既存のパーサーで読めば、データの更新は参照元とファイルの差分を確認する作業で済む。変換用の形式と生成手順を保守する費用を避けられる。

## 参考文献

- [ISO 32000-1:2008 の表 118 と 9.7.5.2](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf#page=281)、[表 119](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=284)、[表 120](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=285)。
- [Adobe CMap Resources の固定コミット](https://github.com/adobe-type-tools/cmap-resources/tree/f5cf3bca7fdfeaceb77aa82847e974f2306c20b4) と [ライセンス](https://github.com/adobe-type-tools/cmap-resources/blob/f5cf3bca7fdfeaceb77aa82847e974f2306c20b4/LICENSE.md)。
