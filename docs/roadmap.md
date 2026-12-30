# shem ロードマップ

この文書は、shem の版ごとの計画と、まだ決めていないことを置く。
今の振る舞いは [specifications.md](specifications.md) に書き、この文書には書かない。
各項目の仕様は、実装の前に ADR で決める。

## v0.1：今の Golem の出力に合わせる

v0.1 は、今の Golem の Writer が書く PDF の部分集合に合っていればよい。
目的は、Golem の rc4 の見た目の回帰テストに間に合わせることである。
部分集合は、Golem の origin/main の 1254092a（https://github.com/tett23/golem/tree/1254092a2ed5a7fd29bb6f1affb53806cf76c694 ）の出力を調べて決める。

- ファイルの構造：古典的な xref の表、`FlateDecode` のストリーム、ページの木
- ページの内容の演算子：`BT ET Tf Tz Tm Tj Tr w re f m c h q Q cm Do k K cs scn BDC EMC` と、角丸の囲みの枠の `l S J d`（[ADR 0025](adr/0025-strokes-of-paths-with-round-caps-and-dashes.md)）
- 文字：CFF（`CIDFontType0C`）と TrueType（`FontFile2`）の CIDFont、`Identity-H` と `Identity-V`、縦組みの位置ベクトル、合成の斜体と太字
- 色：DeviceGray、DeviceCMYK、トンボの Separation
- 画像と図版（Form XObject）：当初は中身を描かず、バツ印の付いた灰色の箱で描く（[ADR 0006](adr/0006-placeholder-boxes-for-images-and-forms.md)）。その後、中身を描くように改めた（[ADR 0027](adr/0027-images-and-figures.md)）
- 出力：PNG と PPM、解像度の指定
- 配布：Linux の x86-64 と aarch64（musl）、macOS の aarch64

範囲の外の入力は、エラーで止める。
ほかの生成系が書く PDF は、多くの場合エラーになる。

## v0.x：Golem に追従し、v1 に向けて広げる

- **CI の 300 秒予算（予算超過中、対策実施待ち）**：文書だけの変更のビルドを省き、キャッシュとバイナリを再利用する実装は入っているが、最新の計測（2026-12-15）でも第 95 百分位は 1,976 秒と予算を超過している（[Issue #68](https://github.com/tett23/shem/issues/68)、[解消策の調査](research/2026-12-17-ci-budget-resolution.md)、[ADR 0056](adr/0056-budget-ci-latency.md)、[ADR 0059](adr/0059-measure-the-ci-budget-after-its-implementation.md)）。
  [ADR 0113](adr/0113-share-macos-runner-for-required-ci.md)（未実装）で macOS ランナーの共用を進め、並列数、直列段、テスト実行時間の削減を進める。
- Golem の Writer が新しい演算子や資源を書くようになったら、先に shem を直してリリースする。
- **型で抜いた表紙の共同 fixture**：`shem cover-preview` は、手で書いた版 2 の `finishing.json` で確かめている。Golem が版 2 を書くようになったら、その出力を共同の fixture にして読み書きの一致を確かめる（[ADR 0146](adr/0146-preview-die-cut-covers.md) の A4、未実装）。
- 画像の復号（JPEG、Flate の標本、`SMask`）と、図版の描画（SVG の図版の Form、取り込んだ PDF の図版の Form）は入れた（[ADR 0027](adr/0027-images-and-figures.md)）。階層 JPEG（8 ビット 1、3、4 成分の SOF0〜3、SOF5〜7、SOF9〜11、SOF13〜15）も入れた（[ADR 0106](adr/0106-decode-hierarchical-jpeg.md)、[ADR 0115](adr/0115-decode-multicomponent-hierarchical-jpeg.md)、[ADR 0129](adr/0129-decode-remaining-hierarchical-jpeg-frames.md)）。
- v1 に向けた範囲の拡大を、少しずつ入れる。

## v1：汎用の PDF のラスタライザ

v1 では、Golem 以外の生成系が書く PDF も描く、汎用の PDF のラスタライザを目指す。
決定性（どの機械でも同じバイト列）、依存を増やさない方針、範囲の外の入力でエラーを返す既定の動作は、v1 でも保つ。

静的な PDF の描画は [ADR 0034](adr/0034-sequence-static-pdf-rendering.md) の順に対応する。
実装単位ごとの対応範囲と、v1 のリリースに含める範囲は、個別の ADR で決める。

### DNP に検査を依頼する特色と加工版

- **版別の描画**：[ADR 0086](adr/0086-webgl2-separation-preview-and-soft-proof.md) の分版で、DIC・PANTONE の特色、白インク、ニス、箔、エンボスを個別に確認する。
  [Illustrator の比較試料](research/2026-12-13-illustrator-spot-names.md) で同じ代替色の版を区別し、抜きと重ね刷りを確かめる。
- **製版と出力の検査**：[ADR 0087](adr/0087-planar-rip-and-tiff.md) の連続階調、網点と版別 TIFF を [ADR 0092](adr/0092-verify-rip-output.md) で照合する。
  [ADR 0093](adr/0093-offset-print-conditions.md) に従い、総インキ量の上限は発注条件ごとに検査する。

印刷所へ試料を渡したあとの手順は[校正と製版の実機照合](#校正と製版の実機照合)に置く。

[ADR 0034](adr/0034-sequence-static-pdf-rendering.md) の実装単位 1a〜4c はすべて実装した。

## RIP の検査に向けた規格調査（時期未定）

分版、網点、TIFF 6.0 の検査と、印刷所と合意した条件での実機照合は、次の規格の購入を待たずに進める（調査手順は [ADR 0107](adr/0107-scope-tiff-it-and-offset-conformance.md)）。

- **TIFF/IT の網点済みデータ**：[ISO 12639:2004](https://www.iso.org/standard/34342.html) の完全版を購入し、プレビュー版に収録されていない 7.9 節と関連表を調べる（[ADR 0107](adr/0107-scope-tiff-it-and-offset-conformance.md)）。
  TIFF/IT-SD の必須タグと版ごとの画素の格納方法を確認し、通常の 1 ビット TIFF に加えて必要な検査を整理する。
- **オフセット印刷の工程管理**：[ISO 12647-2:2013](https://www.iso.org/standard/57833.html) を購入し、印刷条件ごとの測定方法と許容差を調べる（[ADR 0107](adr/0107-scope-tiff-it-and-offset-conformance.md)）。
  規格に基づく判定と印刷所ごとの受け入れ条件を区別し、実機で記録する測定項目を整理する。

## 目視検査の項目

自動のテストでは確かめられない項目を置く。
shem の描いた結果が正しいことは、shem 自身のテストでは示せない（Writer と shem の読み違いが一致しうる）ため、外のビューアーと目で比べる。
リリースの前に、メンテナーが次の項目を確かめる。

- **文字**：Golem の fixture（和文の縦組みと横組み、縦組みの中の欧文、合成の太字と斜体）を、shem と pdftoppm で描いて並べる。字の抜け、字の取り違え、位置のずれ、回転の向きの誤りがないこと。
- **画像と図版**：Golem の `figures`、`complex-horizontal`、`complex-vertical` の fixture で、画像の位置と向き（縦組みで回した画像を含む）、図版の線と塗りと切り抜き、透過が、pdftoppm が描くものと合うこと（[ADR 0027](adr/0027-images-and-figures.md)）。拡大した小さな画像の補間は、pdftoppm（最近傍）と shem（双線形）で違ってよい。
- **色とトンボ**：CMYK の塗りとトンボが、pdftoppm と同じ場所に出ること。色の値は CMYK から RGB への式が違うので一致しなくてよい。
- **線と破線**：Golem の `boxes` と `boxes-vertical` の fixture で、角丸の囲みの枠の角の丸み、破線の位置、点の形と間隔、`border-sides` で途切れた辺の端が、pdftoppm と合うこと（[ADR 0025](adr/0025-strokes-of-paths-with-round-caps-and-dashes.md)）。
- **差分の画像**：Golem の fixture の一字を変えた PDF を作って前と後を描き、`shem diff` のディレクトリの比較の差分の画像で、変わった字の場所がすぐにわかること（[ADR 0010](adr/0010-diff-images.md)）。
- **整形した代替の文字**：Devanagari、Bengali、Arabic の文を、フォントを埋め込まず ToUnicode を付けて書いた PDF を、shem と pdftoppm（Noto のフォントを入れた環境）で描いて並べる。半字、レフ、前に置く母音記号、Arabic の結びの形が、pdftoppm と合うこと（[ADR 0077](adr/0077-shape-complex-scripts-for-substituted-fonts.md)）。
- **JBIG2 の画像**：`jbig2enc` で一般の領域と記号の辞書に符号化した PDF を作り、shem が描いた画像が元の画像と合うこと（[ADR 0070](adr/0070-jbig2-decoder.md) の A2）。ITU-T の適合の試験のデータ（A1）は、ライセンスを確かめてから同じく比べる。
- **透明**：16 種類のブレンドモードと、isolated と knockout の 4 つの組のグループを並べた PDF を手で作り、shem と PDFKit で描いて並べる。色と重なりが PDFKit と合うこと（[ADR 0073](adr/0073-transparency-groups-soft-masks-and-blend-modes.md) の A2）。ページの直下の `Normal` でないブレンドモードと、CMYK のグループの合成は、違ってよい。
- **注釈の外観**：Preview でテキストの注釈、スタンプ、図形を付け、フォームに記入した PDF を手で作り、shem と PDFKit で描いて並べる。保存済みの外観の位置、大きさ、向き、重なりの順が PDFKit と合うこと（[ADR 0076](adr/0076-stored-annotation-appearances.md) の A2）。`NoZoom` と `NoRotate` の注釈と、外観を持たない注釈は、違ってよい。

### 校正と製版の実機照合

メンテナーは、次の項目を環境または案件ごとに確かめる。
機材、入力のハッシュ、検査の条件と範囲を結果に添える（[ADR 0096](adr/0096-separate-software-acceptance-from-device-qualification.md)）。

- **Display P3 の物理ディスプレイ**：対応するディスプレイとブラウザを用意し、sRGB と Display P3 の切り替え、および各色空間で書き出した PNG の表示を確認する（[ADR 0086](adr/0086-webgl2-separation-preview-and-soft-proof.md)）。
- **Acrobat**：製版に使う同じジョブで版を確認し、Acrobat のバージョンと確認できた範囲を記録する（[ADR 0087](adr/0087-planar-rip-and-tiff.md)、[ADR 0092](adr/0092-verify-rip-output.md)）。
- **商用 RIP**：同じジョブを対象の RIP に渡し、製品名、バージョン、確認できた版と項目を記録する（[ADR 0092](adr/0092-verify-rip-output.md)）。
- **CTP**：対象の製版機で同じ版の極性と解像度を確認し、見当を合意した許容差と照合する（[ADR 0087](adr/0087-planar-rip-and-tiff.md)、[ADR 0092](adr/0092-verify-rip-output.md)）。
- **加工機**：対象の加工機で同じ版の高さ 0、半量と全量の標本を作り、高さの測定値を合意した許容差と照合する（[ADR 0087](adr/0087-planar-rip-and-tiff.md)、[ADR 0092](adr/0092-verify-rip-output.md)）。
- **DNP の入稿案件**：受け付ける形式と版名を先に確認し、同じ試料の版数、濃度、抜き、見当、網点と極性を照合する。DNP から返った記録と受領書原本を使い、判定者と受領範囲を当該案件に結び付ける。不一致は修正後に再検査する（[ADR 0094](adr/0094-delivery-evidence.md)）。
- **GWG の参照画像**：固定した GWG Output Suite 5.0 の個別パッチと六枚の組み合わせページを分版し、手引きの十字と参照画像で各パッチを判定する。未実行と不一致を別々に記録する（[ADR 0092](adr/0092-verify-rip-output.md) の A2）。
- **Acrobat の出力プレビュー**：[グラフィックスと ICC の試料](research/2026-12-13-acrobat-pdf-x4-graphics-and-icc.md)を Acrobat の出力プレビューで開き、ページごとの版値を記録する（[ADR 0104](adr/0104-test-acrobat-graphics-and-icc-fixtures.md)）。
- **Aleph の加工面の表示部**：[Aleph ADR 0243](https://github.com/tett23/aleph/blob/4343638/docs/adr/0243-soft-proof-controls.md) の表示部が使えるようになったら、shem の照明の入力例を両方の表示部で描いて照合する。それまでは照合していない（[ADR 0097](adr/0097-share-relief-lighting-rules-with-aleph.md) の A2）。

## 未決事項

- v1 のリリースに含める実装単位。
- SVG の図版と PDF の図版を区別するか。区別するなら、Golem の出力に印を足すか、別の経路で区別を渡す必要があり、Golem の側と合わせて決める。
- アウトラインの読み取りを、メンテナーが別に作る HarfBuzz と FreeType の統合ライブラリに置き換えるか。
- v1 で crates.io に公開するか。
