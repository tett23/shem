# ADR 0074: オプショナルコンテンツ

Status: accepted-pending

## 文脈

オプショナルコンテンツ（レイヤー）は、ページの一部を、文書の設定で見せたり隠したりする仕組みである。
地図、図面、多言語の資料の PDF に多く出る。
shem は、マーク付きコンテンツ（`BDC`）の属性を型だけ検査して描き（[ADR 0037](0037-read-marked-content-and-compatibility-sections.md)）、フォームと画像の `OC` はエラーにする。
そのため、隠すはずのレイヤーも描くか、描けずにエラーになる。
[ADR 0034](0034-sequence-static-pdf-rendering.md) の 3d にあたる。

## 調査した事項

- `BDC` と `BMC` は、マーク付き区間の始まりとして読み、画素を変えない（[src/content.rs:369-379](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/content.rs#L369-L379)、[docs/specifications.md](../specifications.md) の「ページの内容の演算子」）。
- フォームの `OC` は `unsupported OC <値>` のエラーにする（[src/render.rs:1167](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/render.rs#L1167)）。
- 画像の `OC` は、画像の辞書の項目の表（[src/picture.rs:203-216](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/picture.rs#L203-L216)）に無いのでエラーになる。

## 実装すること

### 見えるかどうかを決める

- 文書の `OCProperties` の `D`（既定の設定）を読み、各 OCG の状態を決める。
  1. `BaseState`（既定は `ON`）を全ての OCG に当てる。
  2. `ON` の配列の OCG を見せ、`OFF` の配列の OCG を隠す。
  3. `AS` の配列のうち、`Event` が `View` の項目の `Usage` の範疇（`View` の `ViewState`）を当てる。`Print` と `Export` の項目は使わない（shem の出力は画面の表示とする）。
- `RBGroups`（ラジオボタンの組）は、`D` の状態を変えない（組の中で二つ以上が `ON` でも、そのまま使う）。
- `OCMD`（メンバーシップの辞書）は、`VE` の論理式（`And`、`Or`、`Not`。入れ子は 16 段までとし、超えれば `optional content expression nested too deeply` のエラーにする）を、無ければ `OCGs` と `P`（`AllOn`、`AnyOn`、`AnyOff`、`AllOff`、既定は `AnyOn`）を使う。
- `OCProperties` に無い OCG は、見えるものとする。
- `Intent` は読み、使わない（`View` と `Design` の区別をしない）。

### 隠す

- `BDC /OC /名前` は、資源の `Properties` から OCG か `OCMD` を引き、見えなければ、対応する `EMC` までの、画素を塗る結果だけを捨てる。
  - グラフィックス状態の演算子（`q`、`Q`、`cm`、色、`gs` など）は実行する。
  - クリップ（`W n` など）は当てる（ISO 32000-2 のオプショナルコンテンツの規定）。
  - 文字の演算子は、文字の行列と送りを更新し、グリフを塗らない。
- 隠れた区間の中の `BDC /OC` は、外の区間が隠れていれば、中の状態によらず隠す。
- フォームと画像の `OC` は、見えなければ `Do` で描かない。注釈の `OC`（[ADR 0076](0076-stored-annotation-appearances.md)）も同じに扱う。
- 隠した内容も、今と同じく検査し、壊れた内容はエラーにする（隠したかどうかでエラーの有無が変わらない）。

## 実装しないこと

- `D` のほかの設定（`Configs`）を選ぶオプション。
- `Print` と `Export` の `AS` と、`Zoom` による見える範囲の変化。

## 不変条件

- `I1`: `OCProperties` を持たない PDF の出力は、今と同じである。
- `I2`: 全ての OCG が見える PDF は、`BDC /OC` を `BMC` に変えた PDF と同じ画素になる。
- `I3`: 隠れた区間は、その区間の塗る演算子を `n`（パスを塗らずに終える）と `Tr 3` の文字に置き換えた区間と同じ画素になる。
- `I4`: 隠した内容に壊れた演算子があれば、見えるときと同じエラーになる。
- `I5`: `OCMD` の見え方は、`VE` があれば `VE` の論理式の値、無ければ `OCGs` の状態と `P` の規則の値と同じである。
- `I6`: 入れ子 17 段以上の `VE` は、決まった文のエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `OCProperties` なし | 今と同じ | `I1` |
| `BaseState ON`、`OFF [ocg1]` | `ocg1` を隠す | `I3` |
| `BaseState OFF`、`ON [ocg1]` | `ocg1` だけ見せる | `I3` |
| `AS` の `View` で `ocg1` を `OFF` | 隠す | `I3` |
| `AS` の `Print` で `ocg1` を `OFF` | 見せる | `I2` |
| `OCMD` の `P /AllOn`、片方が `OFF` | 隠す | `I5` |
| `VE [/Not ocg1]`、`ocg1` が `OFF` | 見せる | `I5` |
| 入れ子 17 段の `VE` | `optional content expression nested too deeply` | `I6` |
| 隠れた区間の中の `cm` | 後の描画に効く | `I3` |
| 隠れたフォーム | 描かない | `I3` |
| 隠れた区間の `W n` の後の見える塗り | クリップが効く | `I3` |
| 隠れた `Tj` の後の見える `Tj` | 隠れた文字の送りの後に描く | `I3` |
| 隠れた区間の中の壊れた演算子 | エラー | `I4` |

## 受けいれ条件

- `A1`: 境界の表の行の PDF をテストの中で作って描く。
- `A2`: レイヤーを持つ PDF を手で作り、PDFKit で既定の表示と並べて、見える内容が同じことを目で確かめる（手で確かめる）。

## テスト設計

テストの名前は `adr0074_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 既存のゴールデンを通す。
- `I2`、`I3`: 乱数の図形を区間に入れ、不変条件のとおりに書き換えた PDF と描き比べる。
- `I4`: 壊れた演算子を隠れた区間と見える区間に置いて、同じエラーを確かめる。
- `I5`、`I6`: 境界の表の行の PDF で確かめる。
- `A2`: 手で確かめる。

## 前の ADR の変更と仕様書の更新

- [ADR 0027](0027-images-and-figures.md) のフォームの `OC` をエラーにする決まりと、[ADR 0037](0037-read-marked-content-and-compatibility-sections.md) の「マーク付き区間は画素を変えない」決まりを、`OC` の区間について、この ADR で置き換える。
  採択の後に、それぞれのステータスに記録する。
- 仕様書の「ページの内容の演算子」と「フォーム」の節を書き直す。

## トレードオフ

- `Print` の設定を使わないので、印刷用のレイヤーを持つ PDF は、印刷ではなく画面の見え方で描く。

## 参考文献

- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0037](0037-read-marked-content-and-compatibility-sections.md)
- [ADR 0076](0076-stored-annotation-appearances.md)
- ISO 32000-2:2020 8.11（オプショナルコンテンツ）
