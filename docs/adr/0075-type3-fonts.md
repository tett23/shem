# ADR 0075: Type3 のフォント

Status: accepted-pending

## 文脈

Type3 のフォントは、各グリフを PDF の内容の流れ（グリフの手続き）で描くフォントである。
TeX の古いビットマップのフォントや、記号と図形の文字に出る。
shem は、今は `Subtype /Type3` のフォントをエラーにする。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 4a にあたる。

## 調査した事項

- フォントの `Subtype` は `Type0`、`TrueType`、`Type1` だけを読み、ほかは `unsupported font Subtype` のエラーにする（[src/font.rs:396-405](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/font.rs#L396-L405)）。
- `d0` と `d1` は知っている演算子の一覧にあり（[src/content.rs:440-441](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/content.rs#L440-L441)）、解釈する演算子の一覧には無い（[docs/specifications.md](../specifications.md) の「ページの内容の演算子」）。

## 実装すること

- `Type3` のフォントの `FontMatrix`、`FontBBox`、`CharProcs`、`Encoding`（`Differences` を必須とする）、`FirstChar`、`LastChar`、`Widths`、`Resources` を読む。`Resources` が無ければ、フォントを使うページかフォームの資源を使う。
- 文字のコードを `Encoding` でグリフの名前にし、`CharProcs` から手続きを引く。無ければ何も描かず、送りだけを進める。
- グリフを描くときは、`q` をして、CTM に `FontMatrix`、文字の位置、文字の大きさ、水平の伸縮、文字の上昇（`Ts`）を掛けた行列を掛け、手続きを実行して `Q` する。
- 手続きの最初の演算子は `d0` か `d1` である。
  - `d0 wx wy` は色を持つグリフで、手続きの中の色の演算子が効く。
  - `d1 wx wy llx lly urx ury` は色を持たないグリフで、手続きの中の色の演算子と画像の色を読み飛ばし、今の塗りの色で塗る。画像はステンシルマスク（[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)）だけを描く。
  - どちらでもなければ `Type3 glyph without d0 or d1` のエラーにする。
  - 送りは、`d0` と `d1` の `wx` ではなく、今と同じく PDF の `Widths` を `FontMatrix` で写したものを使う。
- 文字の描き方（`Tr`）は、0、1、2、4、5、6 で手続きを実行し、3 と 7 で実行しない。クリップに足す描き方（4〜7）でも、クリップには足さない。
- 手続きは、文字のオブジェクトの外（ページの直下と同じ位置）の内容として解析する。
  そのため、手続きの中ではパスの演算子と `Do` を使え、`BT` から `ET` は手続きの中の別の文字のオブジェクトになる。
  `q` と `Q` は手続きの中で釣り合わなければならず、釣り合わなければ `unbalanced q in a Type3 glyph` のエラーにする。Type3 のフォントの中で Type3 のフォントを使う入れ子は 8 段までとし、超えれば `Type3 fonts nested too deeply` のエラーにする。
- 手続きを解析した演算子は、フォントのキャッシュ（[ADR 0011](0011-speed-up-without-changing-bytes.md)）に、グリフごとに一度だけ持つ。描く画素は、グリフごとに毎回求める。

## 実装しないこと

- 文字の描き方 4〜7 で、Type3 のグリフをクリップに足すこと。
- `d1` の `llx lly urx ury` によるグリフのクリップ。

## 不変条件

- `I1`: Type3 のフォントを使わない PDF の出力は、今と同じである。
- `I2`: `d0` のグリフで手続きが `0 0 1 1 re f` なら、同じ四角を同じ CTM で直に描いたものと同じ画素になる。
- `I3`: `d1` のグリフの手続きの中の `1 0 0 rg` は効かず、塗りの色で塗る。
- `I4`: 文字の送りは、`Widths` と `FontMatrix` と文字の大きさから求めたものと同じである。
- `I5`: `Tr 3` の文字は画素を変えない。
- `I6`: 手続きが `d0` でも `d1` でも始まらないか、Type3 の入れ子が 8 段を超えれば、決まった文のエラーになる。
- `I7`: `Resources` の無い Type3 のフォントは、フォントを使う内容の資源で手続きを描く。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 既存の fixture | 今と同じ | `I1` |
| `d0`、`0 0 1 1 re f`、`FontMatrix [0.001 0 0 0.001 0 0]` | 四角と同じ | `I2` |
| `d1` と手続きの中の `1 0 0 rg`、塗りは青 | 青 | `I3` |
| `CharProcs` に無いグリフの名前 | 送りだけ | `I4` |
| `Tr 3` | 変えない | `I5` |
| `Tr 7` | 変えず、クリップも変えない | `I5` |
| 手続きが `d0` でも `d1` でも始まらない | `Type3 glyph without d0 or d1` | `I6` |
| 入れ子 9 段 | `Type3 fonts nested too deeply` | `I6` |
| `Resources` の無いフォント | ページの資源で描く | `I7` |
| 一つの文字のオブジェクトで Type3 と TrueType を混ぜ、`Tr 7` | クリップは TrueType のグリフだけ | `I5` |
| `d1` とステンシルマスクの画像 | 塗りの色で描く | `I3` |

## 受けいれ条件

- `A1`: 境界の表の行の PDF をテストの中で作って描く。
- `A2`: `dvipdfmx` か `pdftex` で、ビットマップのフォント（PK）を使った PDF を手で作り、PDFKit の描画と並べて目で確かめる（手で確かめる）。

## テスト設計

テストの名前は `adr0075_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 既存のゴールデンを通す。
- `I2`: 乱数の `FontMatrix` と CTM で、グリフと直の四角を描き比べる。
- `I3`、`I5`: 単体のテストで比べる。
- `I6`、`I7`: 境界の表の行の PDF で確かめる。
- `I4`: 送りの後の文字の位置を、`Widths` から求めた位置と比べる。
- `A2`: 手で確かめる。

## 前の ADR の変更と仕様書の更新

- フォントの `Subtype` を `Type0`、`TrueType`、`Type1` に限る決まり（[ADR 0047](0047-render-embedded-simple-truetype-fonts.md) と、それを広げた ADR）に、`Type3` を足す。
  採択の後に、[ADR 0047](0047-render-embedded-simple-truetype-fonts.md) のステータスに補足として記録する。
- 仕様書の「文字」の節と、解釈する演算子の一覧（`d0`、`d1`）を書き直す。

## トレードオフ

- クリップに足す描き方で Type3 のグリフをクリップに足さないので、Type3 だけで文字のクリップを作る内容は、今の実装と同じく、クリップが空としてクリップを掛けずに描く。
  ほかのフォントと混ぜれば、クリップはほかのフォントのグリフだけになり、Type3 の部分の下の内容は消える。PDF でまれなこの組み合わせのために、手続きの描画をクリップに変える仕組みを入れることを避ける。

## 参考文献

- [ADR 0011](0011-speed-up-without-changing-bytes.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0047](0047-render-embedded-simple-truetype-fonts.md)
- [ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)
- ISO 32000-1:2008 9.6.5（Type 3 Fonts）
- ISO 32000-2:2020 9.3.6（文字の描き方）
