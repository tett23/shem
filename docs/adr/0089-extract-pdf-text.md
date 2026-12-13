# ADR 0089: PDF の文字列をローカルで抽出する

Status: accepted-pending

## 文脈

校閲と検索のために PDF 全ページを画像にして AI へ渡すと、既に PDF に入っている文字にもトークンを使う。

## 調査した事項

[ADR 0040](0040-position-text-and-render-its-outlines.md) はテキストの位置を扱う。
[仕様書](../specifications.md) は描画時に ToUnicode を使う経路を持つ。

## 実装すること

`shem text INPUT.pdf` は標準出力へ UTF-8 の文字列を出し、`--pages 2-4` で 1 始まりの閉区間を選べるようにする。
`--format json` はページ、出現順、文字列、矩形、復号元と診断を返す。
`--literal TEXT` はリテラルを含む行だけをページ番号とともに返す。
CLI と Rust API は同じ抽出器を使う。

### アルゴリズム（復号と順序）

ページの内容と Form XObject を呼び出し順に解釈し、文字表示命令と行列を収集する。
最外の有効な ActualText があれば区間を一度だけその文字列で置き換える。
それ以外はコードから ToUnicode で Unicode 列を得る。

対応がなければ単純フォントの既知の Encoding と字形名の一意な対応を使う。
CID と字形 ID をそのまま Unicode と解釈しない。
復号不能なコードには U+FFFD とページ、オブジェクト、位置の診断を返す。
文字の正規化を行わず、合字の複数字と結合文字を保つ。

既定は内容ストリームの順とする。
行送り命令または基線に垂直な方向に直前の文字サイズの半分以上動いた箇所で行を区切る。
縦組みは書字方向を基準に判定する。
字間から空白を推測せず、改行は LF、ページ間は U+000C とする。
空のページも JSON に残し、画像だけなら `no_text` を報告する。
破損、未対応の暗号化と既存の解釈上限の超過では失敗を返す。

## 実装しないこと

OCR、LLM、外部通信、全文の要約を使わない。
任意の PDF で内容順と意味上の読み順の一致を保証しない。

## 型とデータ構造

抽出順はページごとに管理する。
疑似コードの `?` は省略可能な値を表す。

```text
Run = {order: Nat, text: Text, rect: [Rational; 4], source: Text}
Issue = {page: Nat, object: Nat?, offset: Nat?, reason: Text}
Page = {page: Nat, runs: List<Run>, diagnostics: List<Issue>}
```

## CLI の呼び出しとヘルプ

次の例で実行し、最後の行でヘルプを表示する。

```sh
shem text book.pdf --pages 2-4 --literal 図版
shem text book.pdf --format json
shem text --help
```

ヘルプの文面を示す。

```text
使い方: shem text INPUT.pdf [--pages FIRST-LAST] [--format text|json] [--literal TEXT]

  INPUT.pdf           読み取る PDF
  --pages FIRST-LAST  1 始まりの閉区間（既定は全ページ）
  --format text|json  標準出力の形式（既定は text）
  --literal TEXT      指定した文字列を含む行だけを抽出する
  -h, --help  このヘルプを表示する
```

## 不変条件

- I1: 同じ入力と選択で出力バイト列が一致する。
- I2: ActualText とその区間の代替元の字形列を重複して出力しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 画像だけ | 空の本文と診断 | I1 |
| 合字一つ | ToUnicode の複数字 | I1 |
| ActualText 内に二命令 | 一回だけ出力 | I2 |
| 対応が欠けた一字 | U+FFFD と位置 | I1 |

## 受けいれ条件

- A1: Golem の縦横の PDF から必要なページと語だけを通信なしで取得できる。

## テスト設計

`adr0089_a1_help` は上の実行例とヘルプを検査し、引数の不足と未知のオプションを拒むことを確かめる。

`adr0089_i1_extract` は空ページ、IPA、縦組み、ネストした Form と範囲指定の出力を比較する。
`adr0089_i2_actual` は代替文字列の入れ子と合字を検査する。
`adr0089_a1_search` は通信を切ってページ限定検索を行い、全文から選んだ行と照合する。

## トレードオフ

描画や推論なしに文字を検索できるが、輪郭しか残っていない文字は復元できない。

## 参考文献

[ISO 32000-2](https://www.iso.org/standard/75839.html) の文字抽出と代替テキスト
