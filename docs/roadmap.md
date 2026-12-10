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

- **CI の 300 秒予算（実装済み、受けいれの確かめ待ち）**：文書だけの変更のビルドを省き、キャッシュとバイナリを再利用してプルリクエストの必須チェックを短縮する実装は入っている。
  実装の後の試行が 20 件たまり、第 95 百分位が 300 秒以下であることの確かめを待っている（[ADR 0056](adr/0056-budget-ci-latency.md)、[ADR 0059](adr/0059-measure-the-ci-budget-after-its-implementation.md)）。
- Golem の Writer が新しい演算子や資源を書くようになったら、先に shem を直してリリースする。
- 画像の復号（JPEG、Flate の標本、`SMask`）と、図版の描画（SVG の図版の Form、取り込んだ PDF の図版の Form）は入れた（[ADR 0027](adr/0027-images-and-figures.md)）。残るのは、JPEG の算術符号の可逆（SOF11）と階層の符号化である。
- v1 に向けた範囲の拡大を、少しずつ入れる。
- **JBIG2 の遅い入力**：fuzzing が見つけた 30 から 43 バイトの JBIG2 の入力（三つ）が、復号に 10 秒を超える時間を使う（[ADR 0081](adr/0081-coverage-guided-fuzzing.md)）。
  入力は `tests/fixtures/fuzz-pending/jbig2/` にあり、`jbig2` のターゲットの形（先頭の 2 バイトが globals の長さ）で置いている。
  直すには時間か仕事の上限を置く必要があり、新しい ADR で決める。
  直すまで、定期の CI の `jbig2` のジョブは時間切れで失敗しうる。
  直したら、入力を `tests/fixtures/fuzz/jbig2/` に移す。
- JPEG 2000 の適合の試験には、クラス 0 の既知の失敗が六つある（[ADR 0082](adr/0082-download-jpeg-2000-conformance-codestreams.md)）。
  どれも、同じ符号の流れのクラス 1 の参照の画像とは一致する。
  既知の失敗は `tests/jpx_conformance.rs` の `KNOWN_FAILURES` に置いている。
  直すときは、仕様がすでに定める振る舞いの誤りなら [ADR 0082](adr/0082-download-jpeg-2000-conformance-codestreams.md) の下で直し、範囲を変えるなら新しい ADR を書く。
  通るようになった項目は、`KNOWN_FAILURES` とこの節から消す。
- **JPEG 2000 のクラス 0 の p0_03**：復号した第 0 成分は 256×256 で、参照の `c0p0_03r0.pgx` は 128×128 である。
- **JPEG 2000 のクラス 0 の p0_07**：復号した第 0 成分は 2048×2048 で、参照の `c0p0_07.pgx` は 128×128 である。
- **JPEG 2000 のクラス 0 の p0_10**：第 0 成分の大きさは参照の `c0p0_10.pgx` と合うが、PEAK が 191、MSE が 4843.176 で、許容の値（PEAK 10、MSE 2.840）を超える。
- **JPEG 2000 のクラス 0 の p0_13**：第 0 成分（1×1）は、参照の `c0p0_13.pgx` と 1 だけ違う（許容の値は PEAK 0、MSE 0）。
- **JPEG 2000 のクラス 0 の p0_15**：復号した第 0 成分は 256×256 で、参照の `c0p0_15r0.pgx` は 128×128 である。
- **JPEG 2000 のクラス 0 の p1_04**：復号した第 0 成分は 1024×1024 で、参照の `c0p1_04r0.pgx` は 128×128 である。

## v1：汎用の PDF のラスタライザ

v1 では、Golem 以外の生成系が書く PDF も描く、汎用の PDF のラスタライザを目指す。
決定性（どの機械でも同じバイト列）、依存を増やさない方針、範囲の外の入力でエラーを返す既定の動作は、v1 でも保つ。

静的な PDF の描画は [ADR 0034](adr/0034-sequence-static-pdf-rendering.md) の順に対応する。
実装単位ごとの対応範囲と、v1 のリリースに含める範囲は、個別の ADR で決める。

### 第 2 段以降

後続の実装単位とその前提は [ADR 0034 の実装順](adr/0034-sequence-static-pdf-rendering.md#依存関係と実装順) にある。

- 画像：JPEG の算術符号の可逆（SOF11）。[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md) で読むと決めたが、確かめに使える符号化器が無い（libjpeg-turbo 3.2.0 の `cjpeg -lossless -arithmetic` は `arithmetic coding is not implemented` で止まる）ため、まだ入れていない。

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

## 未決事項

- v1 のリリースに含める実装単位。
- SVG の図版と PDF の図版を区別するか。区別するなら、Golem の出力に印を足すか、別の経路で区別を渡す必要があり、Golem の側と合わせて決める。
- アウトラインの読み取りを、メンテナーが別に作る HarfBuzz と FreeType の統合ライブラリに置き換えるか。
- v1 で crates.io に公開するか。
