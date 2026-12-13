# ADR 0095: PDF 1.6 と 1.7 でグラフィックス状態とマーク付き内容の区間の交差を読む

Status: accepted-pending

## 文脈

[ADR 0037](0037-read-marked-content-and-compatibility-sections.md) は、マーク付き内容、グラフィックス状態、テキストと互換性の区間を共通のスタックで照合する。GWG 5.0 の組み合わせ PDF は、1ページ目でマーク付き内容とグラフィックス状態の区間を交差させている。この入力は [ADR 0092](0092-verify-rip-output.md) の外部照合に先立つ事前検査で停止する。

## 調査した事項

GWG の `Ghent_PDF-Output-Test-V50_ALL_X4.pdf` の PDF ヘッダーは `%PDF-1.7` である。PDF の SHA-256 は `6d9686303ea9049350bc1b3253c22a3cc8578bd7dfcc6afeaef89cbbe37d4cbe` だった。間接参照で指定された `Contents` の配列を結合して読むと、1ページ目の復号後のオフセット 519、524、7768、7773 に順に `BDC`、`q`、`EMC`、`Q` が現れる。既存の検査は `EMC` で `EMC crosses another section` を返した。

PDF Reference 1.6 の 4.3.1 と 10.5、および ISO 32000-1:2008 の 8.4.2 と 14.6.1 を照合した。どちらもグラフィックス状態の対を均衡させ、マーク付き内容とテキストの対を互いに入れ子にする。調べた節には、グラフィックス状態とマーク付き内容の区間を相互に入れ子にする明文を確認できなかった。PDF 2.0 の正誤表はこの二つを含む演算子の対の入れ子を明記する。

## 実装すること

実効バージョンが PDF 1.6 または 1.7 である文書は、グラフィックス状態の `q/Q` とマーク付き内容の `BMC/BDC/EMC` の間の交差を互換性のために受けいれる。グラフィックス状態とマーク付き内容のそれぞれの開閉は、個別に内側から対応させる。実効バージョンには PDF ヘッダーとカタログの `Version` を使う既存の文書バージョンを用いる。

### アルゴリズム

終了演算子に対応する最後の開始演算子を、開いた区間を保持する既存のスタックから探す。間にまだ閉じていない区間がある場合は、対象の PDF バージョンで、終了する区間と間にある区間のすべての組がグラフィックス状態とマーク付き内容の組であるときだけ、該当する開始演算子をスタックから除く。既存の描画順、グラフィックス状態とマーク付き内容の効果、およびオフセットを保持する。内容ストリームが配列なら、連結後に一つの列として検査する。

## 実装しないこと

テキストや互換性の区間をまたぐ交差、閉じ忘れ、対応する開始演算子がない終了演算子の扱いは [ADR 0037](0037-read-marked-content-and-compatibility-sections.md) の規則を使う。PDF 2.0、実効バージョンが対象外の PDF、および文書のバージョンを添えずに内容ストリームだけをパーサーに渡す場合も、既存の規則を使う。GWG の試料を読み進められることは、その PDF/X-4 適合や全ページの描画成功を保証しない。

## 不変条件

- I1: PDF 1.6 または 1.7 で対応する `q/Q` と `BMC/BDC/EMC` は、この二種類の区間だけをまたぐ交差であれば元の順序で解釈する。
- I2: PDF 2.0 の同じ列と、対象の版でもテキストや互換性の区間をまたぐ列は従来の診断を返す。
- I3: 対応する開始がない終了と閉じ忘れはバージョンにかかわらずエラーとなる。

表では演算子のオペランドを省く。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| PDF 1.7 の `BMC q EMC Q` | 元の順序で読む | I1 |
| PDF 1.6 の `q BMC Q EMC` | 元の順序で読む | I1 |
| ヘッダー 1.7、カタログ `Version /2.0` の同じ列 | 交差のエラー | I2 |
| PDF 1.7 の `BMC BT EMC ET` | 交差のエラー | I2 |
| PDF 1.7 の `BMC q EMC` | `q` の閉じ忘れのエラー | I3 |

## 受けいれ条件

- A1: 手で組んだ PDF 1.6 と 1.7 で二方向の交差を読み、グラフィックス状態の復元とマーク付き内容の終了をそれぞれ確認できる。
- A2: 固定した GWG 試料の指定位置を通過し、以後に停止する場合は次の診断を記録できる。

## テスト設計

`adr0095_i1_i2_versioned_crossing` で各バージョンと両方向を確認し、同じ列を直接の `Contents` と複数ストリームの配列で試す。別の試料ではカタログの `Version` で 2.0 を指定する。`adr0095_i3_unbalanced` は片方ずつ閉じ忘れと余分な終了を確認する。`adr0095_a1_graphics_and_marks` は可視・非可視のパッチと後続のパッチを使い、終了した区間の効き方を画素で比較する。

A2 はメンテナーが公開配布物のハッシュを固定し、`rip-check` の入力分類または通常描画で診断を取得する。配布 PDF の視覚照合は [ADR 0092](0092-verify-rip-output.md) の手順に従う。

## トレードオフ

版に応じた例外を設けると、旧版向けの実在する試料を読み進められる。バージョン共通の単純な入れ子検査に比べ、各例外で描画状態とマーク付き内容の対応を確かめる必要がある。

## 参考文献

- [GWG, Ghent PDF Output Suite 5.0](https://gwg.org/resources/ghent-pdf-output-suite/) の Test Pages。
- Adobe, *PDF Reference 1.6*、[4.3.1](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.6.pdf#page=206)、[10.5](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.6.pdf#page=801)。
- ISO 32000-1:2008、[8.4.2](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=132)、[14.6.1](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=561)。
- ISO 32000-2:2020 正誤表、[7.8.2](https://pdf-issues.pdfa.org/32000-2-2020/clause07.html#782-content-streams)、[14.6.1](https://pdf-issues.pdfa.org/32000-2-2020/clause14.html#1461-general)。
