# ADR 0048: 単純 TrueType のシンボル用の文字コードを読む

Status: accepted-pending

## 文脈

[ADR 0047](0047-render-embedded-simple-truetype-fonts.md) は Latin の名前付きエンコーディングから単純 TrueType のグリフを選ぶ。記号を描くフォントでは、PDF のコードがフォント内の `cmap` に直接対応する場合がある。[ADR 0034](0034-sequence-static-pdf-rendering.md) の 2c のうち、この対応を実装する。

## 調査した事項

ISO 32000-1 の 9.6.6.4 は、`Symbolic` が設定されている場合に PDF の `Encoding` を無視し、`Encoding` が省略された場合にもフォント内の対応を使う経路を定める。この経路では、Windows Symbol の `(3, 0)` があれば、1 バイトの文字コードを `0x00`、`0xF0`、`0xF1`、`0xF2` のいずれかを上位バイトとする範囲に対応させる。`(3, 0)` がなければ、Macintosh の `(1, 0)` を元の 1 バイトで引く。

同規格の表 123 は、フォント記述子で `Symbolic` と `Nonsymbolic` のいずれか一方を設定するよう求める。

OpenType の `cmap` の仕様は Windows Symbol をプラットフォーム ID 3、エンコーディング ID 0 とする。Windows 向けの従来のシンボルフォントでは、`0xF020` からの範囲にグリフを割り当てる例がある。

## 実装すること

### シンボル用の対応を選ぶ

`Symbolic` または `Nonsymbolic` の一方だけが設定された埋め込み単純 TrueType を扱う。`Symbolic` が設定されていれば `Encoding` を解決せず、フォント内の対応を使う。`Nonsymbolic` が設定されて `Encoding` が省略された場合も、フォント内の対応を使う。

`(3, 0)` を優先し、なければ `(1, 0)` を選ぶ。どちらもない場合は描画前にエラーにする。サブテーブルの形式 0、4、6 の読み込みと構造の検査は [ADR 0047](0047-render-embedded-simple-truetype-fonts.md) の実装を使う。

### コードからグリフを選ぶ

`(3, 0)` では、グリフ ID 0 以外を指すコードの上位バイトが、一つの許可された値 `0x00`、`0xF0`、`0xF1`、`0xF2` にそろっているかを調べる。その上位バイトを元の 1 バイトの前に付けてから、選んだサブテーブルを引く。対応が複数の範囲にまたがる場合や、許可されたどの範囲にも入らない場合は描画前にエラーにする。グリフ ID 0 以外を指すコードがなければ、すべての文字コードをグリフ ID 0 に対応させる。

`(1, 0)` では元の 1 バイトを直接使う。シンボル用の経路では、対応のないコードにグリフ ID 0 を使う。描画に使うグリフ ID の範囲、文字の幅、`Tw`、描画モードの規則は [ADR 0047](0047-render-embedded-simple-truetype-fonts.md) と同じとする。

## 実装しないこと

エンコーディング辞書と `Differences`、範囲が混在した Windows Symbol の診断からの復旧、フォントの代替は後続の実装単位で扱う。

## 不変条件

- `I1` シンボル用の経路は `(3, 0)` がある場合にその一つの範囲を使い、`(3, 0)` がなければ `(1, 0)` を元の 1 バイトで引く。
- `I2` 輪郭を選ぶコードが 2 バイトになっても、字送りと `Tw` の適用は PDF の元の 1 バイトで決まる。
- `I3` 相反するフラグ、曖昧な範囲、破損したテーブル、使用する範囲外のグリフ ID は、出力前にエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `(3, 0)` に `0xF120` の対応があり、`(1, 0)` の `0x20` が別のグリフを指す | `0xF120` の輪郭を使い、元の `0x20` に単語間を加える | I1, I2 |
| `(3, 0)` がなく `(1, 0)` の `0xFF` に対応がある | `0xFF` の輪郭を使う | I1 |
| `(3, 0)` にグリフ ID 0 だけの対応がある | すべてのコードにグリフ ID 0 を使う | I1 |
| `0xF020` と `0xF120` がどちらもグリフ ID 0 以外を指す | 描画前にエラーになる | I3 |

## 受けいれ条件

- `A1` Windows Symbol と Macintosh の直接対応を使う文字の輪郭と配置が、同じ輪郭を明示的な位置に置いた期待画像と一致する。
- `A2` 名前付きのエンコーディングを使う単純 TrueType と既存 Golem fixture の出力が、[ADR 0047](0047-render-embedded-simple-truetype-fonts.md) の実装と一致する。

## テスト設計

- `I1`、`I2`、`A1` Windows Symbol の四つの範囲の先頭と末尾、Windows と Macintosh の両方がある場合の優先順位、`(1, 0)` だけの場合を確かめる。`Symbolic` に競合する名前付き `Encoding` がある入力と、`Nonsymbolic` で `Encoding` が省略された入力も描く。グリフのないコード、コード `0x20` の単語間、幅の異なる二つのコードを含める。
- `I3` 許可範囲外、二つの範囲、フラグが両方設定された場合と両方クリアされた場合、切れたサブテーブル、範囲外のグリフ ID を確かめる。後ろのページで不正を見つけた場合に CLI が出力を作らないことを確かめる。
- `A2` [ADR 0047](0047-render-embedded-simple-truetype-fonts.md) の画像テストを通し、既存 Golem fixture を変更前後で比較する。

## トレードオフ

Windows Symbol の範囲をフォントごとに一つに決めると、コードごとに別の範囲を探す処理が不要になる。複数の範囲にグリフを持つフォントを扱うには、優先順位を別途決める必要がある。

## 参考文献

- [ISO 32000-1:2008 の 9.6.6.4](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=275) と [表 123](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=291)。
- [OpenType の cmap、Windows platform](https://learn.microsoft.com/en-us/typography/opentype/spec/cmap#windows-platform-platform-id--3)。
