# shem

[![CI](https://github.com/tett23/shem/actions/workflows/ci.yml/badge.svg)](https://github.com/tett23/shem/actions/workflows/ci.yml)

shem は、開発中の PDF のラスタライザである。
PDF のページを PNG の画像に描き、システムフォントを使わない入力では、どの機械でも同じバイト列を出すことを目指す。

[English README](README.md)

この文書は [README.md](README.md)（英語）の機械翻訳である。
英語版を正とし、内容が食い違うときは英語版に従う。

## 概要

shem は、PDF の出力の見た目の回帰テストのためのラスタライザとして始まる。
PDF の各ページを画像に描き、テストが二つのコミットの画像を比べて見た目の変化を見つけられるようにする予定である。
最初の利用者は、組版システムの [Golem](https://github.com/tett23/golem) である。

目標は次のとおりである。

- **決定性**：入力がシステムフォントを使わない限り、同じ入力から、x86-64 でも aarch64 でも、Linux でも macOS でも、バイト単位で同じ PNG を出す。描画には整数の演算だけを使う。
- **既定では厳格**：未対応のコンテンツや壊れた描画データに出会うと、エラーで止まる。
- **少ない依存**：必要な部品（Flate、CFF と TrueType のフォントのアウトライン、Devanagari、Bengali、Arabic の OpenType の整形、PNG、JPEG、CCITT のファクス、JPEG 2000、JBIG2）は、このリポジトリの中で書く。

shem は変化を見つけるものであり、描いた結果が正しいことを示すものではない。
同じ書き手が作ったプログラムとテスト用のラスタライザは、仕様の同じ読み違いを共有しうる。
正しさは、pdftoppm や PDFium など、独立したビューアーで確かめる。

## 版ごとの範囲

- **v0.1**：今の Golem が書く PDF の部分集合だけを読む。画像（Flate の標本と JPEG、SMask つき）と図版（Form XObject）を描く。v0.1.0-rc10 からは、Golem の線形と同心円のグラデーションも描く。ほかの PDF は、多くの場合エラーで拒む。
- **v0.x**：Golem が書くものに追従し、v1 に向けて範囲を少しずつ広げる。現在のソースでは、xref ストリーム、オブジェクトストリーム、増分更新、予測子つきのフィルタの連鎖、CCITT のファクスの画像（`CCITTFaxDecode`）、およびパスや色、内容ストリームの追加の演算子（グラフィックス状態の辞書の `gs` を含む）にも対応する。対応する埋め込みフォントでは、ページと Form XObject で文字の位置調整、8 種類の描画モード、文字の輪郭によるクリップを扱う。JPEG 2000 の画像（`JPXDecode`）と JBIG2 の画像（`JBIG2Decode`）は整数の演算で復号し、算術符号の JPEG、ハフマン符号または算術符号の可逆 JPEG、DNL の印で高さを決める JPEG も復号する。順次ハフマンの基準フレームと SOF5 の差分フレームを持つ、8 ビットのグレースケール階層 JPEG にも対応する。インライン画像、塗りの色で描くステンシルマスク、色キーと明示のマスク、`Matte` つきのソフトマスクを描く。
- **v1**：汎用の PDF のラスタライザを目指す。ほかの生成系が書く PDF も対象にする。

現在のソースでは、動画や 3D などの表示対象の注釈に、薄い灰色の矩形と細いバツを描く。矩形の範囲には注釈のページ座標を使う。ページの内容の上には、スタンプ、コメント、記入済みのフォームのフィールドなど、ほかの注釈の保存済みの通常の外観も、ページの注釈の配列の順に描く。外観を持たない注釈の外観は作らない。

現在のソースでは、CalGray、CalRGB、Lab、Indexed、Separation、DeviceN の色空間と既定の色空間も、内容ストリームと画像で読む。Separation と DeviceN の濃度の変換には、型 0、2、3、4 の PDF の関数を使える。ICCBased の色空間は、ICC のプロファイル（版 2 と 4 の行列と TRC、灰色の TRC、A2B のルックアップテーブル）で、レンダリングインテントと黒点の補正に従って sRGB に変換する。読めないプロファイルは、警告を出して代替の色空間で描く。デバイス色は、引き続き ICC のプロファイルを使わない変換で描く。メッシュを含む七つの型のシェーディングと、シェーディングとタイルのパターンも描く。RGB 出力では透明も合成する。定数の不透明度、16 種類のブレンドモード、isolated と knockout の透明グループ、不透明度と輝度のソフトマスクを、いつも RGB で合成する。どれも固定小数点の演算で行う。

埋め込み TrueType の CIDFont は、`CIDToGIDMap` ストリームで指定したグリフ ID でも描ける。
Type 0 フォントは、埋め込み CMap と ISO 32000-1 の表 118 にある定義済み CMap を使い、横書きと縦書きで 1〜4 バイトの文字コードを読める。埋め込み CMap は `UseCMap` で、別の埋め込み CMap や対応する定義済み CMap を継承できる。
TrueType を埋め込んだ単純フォントは、`WinAnsiEncoding`、`MacRomanEncoding`、`MacExpertEncoding` またはエンコーディング辞書を使って横書きの文字を描ける。シンボルフォントや `Encoding` を省略したフォントは、フォント内の Windows Symbol または Macintosh の文字コード表を使う。
Type1C または `FontFile` のフォントプログラムを埋め込んだ単純 Type 1 フォントは、フォント内蔵のエンコーディング、PDF の名前付きエンコーディング、エンコーディング辞書を使って文字を描ける。`FontFile` では基本的な輪郭、局所サブルーチン、`seac` による合成グリフ、Flex の曲線、ヒント置換を扱う。
PDF 1.6 以降では、`FontFile3` に埋め込んだ OpenType フォントから TrueType と CFF 1 の輪郭を読む。
グリフは PDF のフォントの規則に従って選び、配置する。
また、`MMType1` のフォントを Type 1 として読み、`FontFile2` の CFF の輪郭、TrueType Collection、二つ以上のフォントを持つ CFF を読み、可変フォントと CFF2 のフォントを既定のインスタンスで描く。
PDF が埋め込まないフォントは、同梱の代替で描く。単純フォントには Liberation Serif、Sans、Mono を、Adobe の Japan1、GB1、CNS1、Korea1 の文字集合の CIDFont には Noto Sans CJK と Noto Serif CJK を使う。これらの規則で描けないコードと、Type 0 のフォントが `ToUnicode` の CMap を持つほかの CIDFont のすべてのコードは、グリフの名前か `ToUnicode` から得た Unicode の文字列で描く。文字列の文字体系で Noto Sans Devanagari、Noto Sans Bengali、Noto Naskh Arabic、Noto CJK、Liberation のどれかを選び、Devanagari、Bengali、Arabic は、隣りのグリフとあわせて shem 自身の OpenType のレイアウトの器械で整形する。CLI は、使った代替ごとに警告を書く。`shem rip` は、空白でも、代替を使わずにエラーで止まる。同梱の代替で描けないもの（`Symbol`、`ZapfDingbats`、そのほかの記号のフォントと、Tamil や Thai などの文字体系）は、[システムフォント](#システムフォント)で述べるとおり、システムフォントで描く。描けるシステムフォントが無ければ、今までどおり、フォントはエラーにし、文字は描かない。`ToUnicode` を持たない、埋め込まないほかの CIDFont は、今までどおりエラーにする。
Type3 フォントは、各グリフを `CharProcs` の内容ストリームの手続きで、フォントの `FontMatrix` のもとに描く。`d1` で始まるグリフは、今の文字の色で塗る。

オプショナルコンテンツ（レイヤー）は、文書の既定の設定に従う。隠れたマーク付き区間、Form XObject、画像は塗らないが、その内容は検査する。
実効バージョンが PDF 1.6 または PDF 1.7 の文書では、マーク付き区間とグラフィックス状態の保存・復元の区間が交差しても読み込める。

計画は [docs/roadmap.md](docs/roadmap.md) にある。

## 状態

v0.1 の範囲を実装した。
リリース候補は [Releases](https://github.com/tett23/shem/releases) に置いている。
設計は [docs/adr/](docs/adr/) の ADR（Architecture Decision Record）で決めている。
仕様は [docs/specifications.md](docs/specifications.md) にある。

校正と製版のソフトウェア検査と、実機や発注先の受領書の確認は別々に記録する。
メンテナーが確かめる対象は[校正と製版の実機照合](docs/roadmap.md#校正と製版の実機照合)にある。

## インストール

[Releases](https://github.com/tett23/shem/releases) から、環境に合うアーカイブと `SHA256SUMS` を取得し、検証してから `shem` を `PATH` にあるディレクトリに置く。

| アーカイブ | 環境 |
|---|---|
| `shem-<タグ>-x86_64-unknown-linux-musl.tar.gz` | Linux の x86-64（静的にリンク） |
| `shem-<タグ>-aarch64-unknown-linux-musl.tar.gz` | Linux の aarch64（静的にリンク） |
| `shem-<タグ>-aarch64-apple-darwin.tar.gz` | Apple Silicon の macOS |
| `shem.wasm` | WebAssembly。ブラウザと Deno 用（どのリリースでも同じ名前） |
| `shem-licenses.tar.gz` | ライセンス文書。`shem.wasm` と一緒に使う |

```sh
tag=v0.1.0-rc15
target=x86_64-unknown-linux-musl
curl -fsSLO "https://github.com/tett23/shem/releases/download/$tag/shem-$tag-$target.tar.gz"
curl -fsSLO "https://github.com/tett23/shem/releases/download/$tag/SHA256SUMS"
grep -F " shem-$tag-$target.tar.gz" SHA256SUMS > check && sha256sum -c check
tar -xzf "shem-$tag-$target.tar.gz"
```

macOS では、`sha256sum -c check` の代わりに `shasum -a 256 -c check` を使う。
`SHA256SUMS` はアーカイブと同じリリースに置いているので、取得の破損は見つけられるが、ファイルを差し替えられたリリースは見つけられない。

v0.1.0-rc7 以降のリリースには、ビルドの出自の attestation が付いている。
[GitHub CLI](https://cli.github.com/) で、ファイルがこのリポジトリのリリースのワークフローでビルドされたことを確かめる。

```sh
gh attestation verify "shem-$tag-$target.tar.gz" -R tett23/shem
```

これらのリリースは immutable で、公開した後は、ファイルもタグも変えられない。
macOS のバイナリは署名と公証をしていない。`curl` や `gh` で取得したアーカイブには検疫の属性が付かない。

ソースからビルドする場合は、Cargo を使う。

```sh
cargo build --release
```

## 使い方

PDF のすべてのページを、ディレクトリの PNG のファイルに描く。

```sh
shem render --dpi 150 input.pdf out
```

これは `out/page-0001.png`、`out/page-0002.png` などを書く。
`--format ppm` を付けると、PNG の代わりに PPM のファイルを書く。PPM のバイト列は画素だけで決まる。
`--pages 2-5` を付けると、一部のページだけを描く。
現在のソースからビルドした版では、`--box crop` で表示用の範囲を描く。既定の `--box media` は用紙全体を描く。ページの回転と倍率には PDF の指定を使う。
ページは、すべてのコアで並列に描く。`--jobs <N>` で同時に描く数を決められる。出力はこの値によらない。
既定では、選択したページに未対応の内容があればファイルを一つも書かず、その場所を標準エラーに書き、終了コード 1 で終わる。
現在のソースでは、`--on-unsupported mark` を受け付けるが、何も示さない。壊れた描画データに出会った場合は、ファイルを書く前にエラーで止まる。
暗号化した PDF は、`--password <パスワード>` に利用者か所有者のパスワードを渡すか、環境変数 `SHEM_PASSWORD` に置いて開く。環境変数なら、パスワードがプロセスの一覧に出ない。パスワードを渡さなければ、空の利用者のパスワードを試すので、印刷や編集だけを制限した PDF はそのまま描ける。shem は RC4 と AES の標準のセキュリティハンドラー（リビジョン 2〜6）を読み、権限は使わない。
現在のソースでは、PDF の相互参照の表が欠けているか誤った位置を指している場合、shem はファイルを走査して表を作りなおす。そのとき標準エラーに `warning: rebuilt the cross-reference table` を書く。作りなおした PDF は、壊れていない PDF と同じ画像に描かれる。
すべてのコマンドとオプション、終了コードは `shem --help`、引数なしの `shem`、または `shem help [<SUBCOMMAND>...]` で読める。AI 向けの構造化 JSON ヘルプは `shem help [<SUBCOMMAND>...] --ai` で出力できる。

PDF ビューアーでページの枠を先に置くには、`shem page-info --dpi 150 --box trim input.pdf` を使う。
画像を描かずに、総ページ数と、各ページを描くときのピクセル寸法を JSON で出力する。

二つの描画の違う場所を見るには、画像を比べる。

```sh
shem diff before/page-0003.png after/page-0003.png diff.png
shem diff before after diffs
```

一つ目は二つのファイルを比べる。二つ目は、二つのディレクトリの画像を名前で対応させて比べ、違う組ごとに差分の画像を書き、違うページ、増えたページ、減ったページを一覧する。
差分の画像では、後の画像のほうが暗い画素が赤、明るい画素が青、片方にしかない画素が緑になり、違う場所を橙の枠が囲む。
終了コードは、違いがなければ 0、違いがあれば 1、エラーなら 2 である。

クレートのライブラリ（`shem::render::Session`、`shem::parallel::run`）は、shem が v0.x の間、版を上げずに変わりうる。

Rust ライブラリの `Session::render_geometry_v1` は、ページ画像とその配置を一度の呼び出しで返す。
返り値には初期変換行列があり、`PageGeometry::pixel_to_pdf` で画像の位置を PDF の座標に戻せる。

Rust ライブラリの `Session::render_separations(page, profile)` は、プロセス色と特色の版を 16 ビットの平面配列で返す。
CMYK の ICC 出力プロファイルをバイト列で渡す。PDF/X の出力インテントを使う場合は `None` を渡す。
返り値にはページの幾何情報も含む。分版経路ではパス、文字の輪郭、ステンシルマスク、プロセス色の標本画像、DeviceCMYK、Separation、DeviceN の軸方向と放射状のシェーディング（型 2 と 3）と、分離もノックアウトもしない不透明な CMYK 透明グループを描く。
DeviceCMYK を明示した隔離 Form も、プロセス4版で Normal 合成する。適用にはノックアウト、ソフトマスク、オーバープリントが無効であることを求める。
特色の標本画像、JPEG 2000 の標本変換、Matte 付きの画像マスク、パターン、そのほかのシェーディングと、そのほかの別個の合成を要する透明ではエラーを返す。

ソフトプルーフに使う場合は、`Session::render_proof_page` で分版結果を保持し、複数の設定で使い回す。
`image` で表示する版、紙白と黒インキのシミュレーション、および表示色空間を選ぶ。返り値の `ProofImage::png()` で sRGB または Display P3 の PNG を書き出す。

ブラウザでは [wasm/proof.ts](wasm/proof.ts) の `preparePaperProofCanvas` で用紙の出力 ICC と紙白を選べる。
正規化した CIE XYZ（D50）で指定した用紙色は、近似として画面とソフトプルーフの PNG に反映する。
用紙設定は3D プレビュー用に紙1枚の厚みと、その値の由来も返す。

Rust ライブラリの `rip_preview::PreviewSource` は、分版済みの画素から総インキ量の警告とタイルごとの高さメッシュを作る。
Rust ライブラリの `rip::TiffJob` は、分版済みの版を網点化し、非圧縮の Classic TIFF に書き出す。

Rust ライブラリの `shem::offset` は、総インキ量、周期網点の線数と、測色条件が一致した記録を、指定されたオフセット印刷条件と照合する。

### テキストの抽出

現在のソースからビルドした版では、`shem text` で PDF のテキストをローカルに抽出する。
`--pages` は 1 始まりの閉区間を選び、`--literal` は指定した文字列を含む行を出す。
`--format json` は文字列の位置と復号の診断を出す。
出力は内容ストリームに従うため、人が読む順と異なることがある。

```sh
shem text book.pdf --pages 2-4 --literal 図版
shem text book.pdf --format json
```

### 表紙とブックカバーのプレビュー

Golem が出力した一ページの PDF と対応する `finishing.json` を指定すると、断裁とパネルの折り線を確認できます。
仕上がりには `--box trim`、塗り足しまで含めるには `--box bleed` を使います。

```sh
shem cover-preview --finishing finishing.json --box bleed --guides --pp jacket.pdf preview.png
```

`--pp` は指定されたグロスまたはマットの PP をプレビュー PNG で概算します。
`--guides` は断裁線、背、袖の境界を重ねます。
分版と製版には既存の RIP コマンドを使います。

`finishing.json` に型（角丸、変形の輪郭、窓）の指示があれば、仕上がりのプレビューは、型で抜いた後の表紙を示します。
`--die-background D0D0D0` は抜いた所の色を指定し（既定は白）、`--die off` は矩形のまま表示します。
`--guides` を付けると、`--box bleed` でも輪郭と窓の線を描きます。

### RIP の入力検査

Rust の `shem::rip_input` は PDF を既存の描画経路で処理し、停止した工程と位置を返す。
オフラインの GWG では、渡された配布 ZIP と PDF のハッシュを確認してから結果を分類する。
PDF/X-4 の宣言と文書メタデータ、出力インテント、色材、装置の色空間、注釈、レイヤー、グラフィックス状態、網点を含む対応範囲の入力規則も調べる。

`rip::TiffJob::render_pdf` は、PDF を分版して網点や加工用の TIFF に変換し、文書全体の TIFF を返す。特色があれば、対応する Golem の `plates.json` を渡す。

Rust の `shem::rip_input::tiff` は非圧縮の版 TIFF を読み、復号した標本を承認済みの見本と比較する。
版はページ番号と PDF の版名を復号したバイト列で対応付ける。

Rust の `shem::delivery_evidence` は、渡された実機記録と受領書を案件の検査計画や入力と照合する。
報告には案件、証跡と必須検査の結果を記す。

`shem rip-check` は対応する製版ジョブを再計算し、既存の版 TIFF を読み取り専用で検査する。
PDF/X-4 の計画では、規格検査、RIP の処理可否と入稿条件を JSON の別項目で報告する。
検査範囲は [ADR 0101](docs/adr/0101-align-pdf-x4-decisions-with-golem.md) に記す。

```sh
shem rip-check book.pdf --plates plates.json --job job.json --plan plan.json --output plates > report.json
```

検査計画では、ページ番号と版名を指定して幅、高さ、解像度、標本のビット数、極性を照合できる。
JSON 報告には入力のハッシュと検査ごとの判定を記す。
不一致、未対応、未確認の検査があれば終了コードは 1 になる。
DNP 向けの検査計画では `delivery.policy` に `dnp` を指定し、すべての必須 ID に検査範囲を記す。報告には案件の判定と、ページ・版ごとの除外を記す。

### 製版 TIFF の出力

```sh
shem rip book.pdf --plates plates.json --job job.json --output plates
```

PDF の CMYK 出力インテントを使う。全ページ分の版 TIFF がそろったときに、新しい出力ディレクトリにページ別の TIFF を公開する。埋め込まれていないフォントで空白を含む文字を示す PDF と、埋め込んだフォントの `.notdef`（フォントに無い文字のためのグリフ）を使う PDF では、エラーで止まり、TIFF を公開しない。空の四角（豆腐）を意図して印刷するには、□（U+25A1）などのフォントが持つ文字を使うか、四角をパスで描く。

次のどれかの PDF/X-4 の規則に反する PDF でも、エラーで止まり、TIFF を公開しない。

- 出力インテントと合わない装置の色空間で描いている。CMYK の出力インテントで DeviceRGB を使うものが代表である。色を CMYK に変換するか、ICC プロファイルを付ける。
- 注釈が、裁ち落としまでのページの範囲に重なっている。見えないリンクも含む。印刷用のマークの注釈（`PrinterMark`）は、仕上がりの範囲に重なると止まる。注釈を消すか、範囲の外へ移す。
- レイヤーの構成に、自動の切り替え（`AS`）があるか、`Name` が無い。レイヤーなしで PDF を書き出すか、構成を直す。
- DeviceN の色空間に、同じ色材の名前が二つ以上ある。

`shem rip-check` は、PDF/X-4 の計画で、同じ規則の判定を `inputConformance` に書く。正確な条件は [ADR 0150](docs/adr/0150-stop-rip-on-four-more-pdf-x4-violations.md) に記す。

この版では、図形の縁の画素は塗るか塗らないかのどちらかになり、1 画素より細い線は、途切れずに 1 画素の幅で残る。`shem render` と `shem separate` は縁の画素を薄くするので、縁と細い線はこの版と違う。

### 版の書き出し

現在のソースからビルドした版では、`shem separate` で、選んだページのプロセス版と特色の版を一つずつグレースケールの PNG に書く。`plates.json` とジョブのファイルは要らない。

```sh
shem separate --dpi 300 --output-icc JapanColor2011Coated.icc book.pdf plates
```

これは `plates/page-0001/process-cyan.png` と残りの三つのプロセス版、およびページに描かれた特色ごとに一つの `spot-<名前>.png` を書く。特色の名前では、`a`〜`z`、`0`〜`9`、`_`、`-` 以外のバイトを `%XX` と書くので、`DIC 156` は `spot-%44%49%43%20156.png` になる。
画素は、インキが濃いほど暗い。`--depth 16` を付けると、8 ビットの代わりに 16 ビットの標本を書く。
`--output-icc` には CMYK の ICC 出力プロファイルを渡す。省略すると PDF の PDF/X の出力インテントを使い、それもなければエラーで止まる。
出力のディレクトリは、まだ存在しないものを指定する。すべてのページが成功したときにだけ現れる。パターン、メッシュのシェーディング、DeviceCMYK、Separation、DeviceN 以外の色空間のシェーディングなど、分版経路が対応しない内容はエラーになる。
このコマンドはシステムフォントを使わない。同梱の代替で描いたフォントと、埋め込まれておらず、同梱のどのフォントにもグリフが無いために抜けた文字のあるフォントを、標準エラーで警告する。

### システムフォント



CLI は、同梱の代替で描けないものを、機械に入っているフォント（システムフォント）で描く。埋め込まない `Symbol`、`ZapfDingbats` とそのほかの記号のフォント、Tamil や Thai などの同梱のフォントに無い文字である。
同梱の代替で描けるものにはシステムフォントを使わないので、同梱のフォントで描ける PDF は、どの機械でも同じバイト列に描く。
macOS では `/System/Library/Fonts`、`/System/Library/Fonts/Supplemental`、`/Library/Fonts`、`~/Library/Fonts` を、Linux では `$XDG_DATA_HOME/fonts`、`~/.fonts` と、`$XDG_DATA_DIRS` の各ディレクトリの `fonts` を探す。
環境変数 `SHEM_SYSTEM_FONT_DIRS` は、これらを、`:` で区切ったそのディレクトリで置き換える。空の値ならシステムフォントを使わず、出力は機械によらない。
システムフォントは機械ごとに違うので、それで描いた画像も違いうる。
そのため shem は、使ったシステムフォントごとに `substituted system font <パス>#<番号> for <フォント>` を、文書ごとに一度 `output depends on the system fonts of this machine` を警告する。
ライブラリは、ディレクトリを渡されたとき（`Session::with_system_font_dirs`）だけシステムフォントを使い、ブラウザのモジュールは使わない。

### ブラウザで使う

`shem.wasm` は、ブラウザ（Web Worker）か Deno の中で、ページを RGBA に描く。
import は、引数がなく整数を返す関数 `shem.stop` の一つである。
モジュールは、校正の計算の間、`shem.stop` を 1 秒に何度も呼び、0 でない数が返ると計算をやめる。
そのとき、走っていた関数は 0 を返し、メッセージは `stopped by the host` になる。文書と、最後に分版したページは、そのまま使える。
計算を止めないホストは、下の例のように `{ shem: { stop: () => 0 } }` を渡す。
関数は 32 ビットの整数（メモリの中のポインタ、長さ、番号）を受け取って返す。

[Canvas アダプター](wasm/proof.ts) に wasm のエクスポート、HTML Canvas、開いた文書の番号、0 始まりのページと、必要なら CMYK の ICC プロファイルをバイト列で渡す。
`prepareProofCanvas` はすべての版を sRGB で表示する。`view.draw(settings)` で版の表示、シミュレーションと表示色空間を変更できる。`view.png()` で現在の確定画像を保存する。
操作中は `view.preview(settings)` で WebGL2 の概算を表示できる。`view.confirm(generation)` は、同じ世代を Rust が確定した RGBA に切り替える。選んだ描画バッファの色空間に対応するブラウザが要る。

| 関数 | 引数 | 戻り値 |
|---|---|---|
| `shem_alloc` | `len` | PDF を書き込む、0 で埋めた `len` バイトへのポインタ、または 0 |
| `shem_free` | `ptr` | なし。`shem_alloc` で得たものを解放する |
| `shem_open` | `ptr`、`len`、`dpi` | 文書の番号（1 から）、または 0 |
| `shem_open_with_password` | `ptr`、`len`、`dpi`、`password_ptr`、`password_len` | `shem_open` と同じ。UTF-8 のパスワードを別の入力に置いて、暗号化した PDF を開く |
| `shem_page_count` | `doc` | ページの数。その文書がなければ 0 |
| `shem_render` | `doc`、`page` | 1 または 0。文書のページ `page`（0 から）を描く |
| `shem_image_ptr`、`shem_image_width`、`shem_image_height` | `doc` | 最後に描いたページの RGBA と、その大きさ |
| `shem_close` | `doc` | なし。文書とその画像を解放する |
| `shem_error_ptr`、`shem_error_len` | なし | 最後のエラーの UTF-8 の文 |

```js
const { exports: shem } = await WebAssembly.instantiate(module, { shem: { stop: () => 0 } });
const ptr = shem.shem_alloc(pdf.length);
new Uint8Array(shem.memory.buffer, ptr, pdf.length).set(pdf);
const doc = shem.shem_open(ptr, pdf.length, 144);
shem.shem_free(ptr);
if (doc === 0) throw new Error(message(shem));
for (let page = 0; page < shem.shem_page_count(doc); page++) {
  if (shem.shem_render(doc, page) === 0) throw new Error(message(shem));
  const width = shem.shem_image_width(doc), height = shem.shem_image_height(doc);
  const rgba = new Uint8ClampedArray(shem.memory.buffer, shem.shem_image_ptr(doc), width * height * 4);
  show(new ImageData(rgba.slice(), width, height));
}
shem.shem_close(doc);
```

ここで `message` は、`shem_error_ptr()` から `shem_error_len()` バイトを読む。
`shem_alloc` は、そのバイト数を確保できなければ 0 を返す。そのときの文は `cannot allocate <len> bytes` である。
`shem_render` は描くページだけを検査するので、ほかのページを読む前に 1 枚目を表示できる。
エラーの文は、`shem render` が書く文と同じである。
画像は、その文書の次の `shem_render` か `shem_close` まで有効である。
パニックはトラップ（`WebAssembly.RuntimeError`）になる。そのときは新しいインスタンスを読み込む。

[高さ面アダプター](wasm/relief.ts) は、準備済みの分版に高さ版が指定されたときに、別の Canvas に立体を描く。
`readProofRelief` は高さ版と、指定があればニス版を写す。`prepareReliefCanvas` ではドラッグで回転、ホイールで拡大し、正面と斜視を切り替えられる。
状態の通知から高さの強調倍率と WebGL2 の利用可否を表示できる。
高さ面の陰影とニスの光沢は [ADR 0097](docs/adr/0097-share-relief-lighting-rules-with-aleph.md) の照明式で求める。


### 製本をプレビューする

[製本用の PDF アダプター](wasm/book-pdf.ts) で本文と任意の展開表紙を仕上がり範囲で開く。ページ、綴じ方向、用紙の設定を [製本ビュー](wasm/book-view.ts) に渡す。
閉じた本を回して背を確認する。開いた本と平面の見開きを切り替えると、ノド側のガイドと絵柄を照合できる。紙厚の由来と、入力した表紙と予定寸法の差も表示する。

## 開発

[adr-guard](https://github.com/tett23/adr-guard) の v0.14.0 以降をインストールし、クローンごとに git の hook を有効にする。

```sh
cargo install --git https://github.com/tett23/adr-guard --tag v0.14.0
git config core.hooksPath .githooks
```

テストは `cargo test` で実行する。

macOS の CI では、テスト用ビルドのデバッグ情報を省き、デバッグアサーションと整数オーバーフローチェックを有効にする（[ADR 0100](docs/adr/0100-reduce-macos-ci-test-build-time.md)）。
文書だけのプルリクエストでは、文書検査用のワークフローを使い、ビルドやテストを起動しない。
[CI の時間予算](docs/budgets.md) にはランナー待ちを含める。

`shem.wasm` を確かめるには、`rust-toolchain.toml` の版の Rust でビルドして、Deno のテストを実行する。

```sh
rustup toolchain install
rustup target add wasm32-unknown-unknown
sh scripts/ci/build-wasm.sh target/shem.wasm
SHEM_WASM=target/shem.wasm deno test --allow-read --allow-env wasm/test.ts
```

変更の進め方は [CONTRIBUTING.ja.md](CONTRIBUTING.ja.md) を参照。

## ライセンス

[MIT](LICENSE)。
JPEG の復号器は、Independent JPEG Group の libjpeg の整数の式を書き直して計算する。[NOTICE](NOTICE) を参照。
同梱の CJK CMap は、[Adobe CMap Resources のライセンス](LICENSE-Adobe-CMaps.md)に従って配布する。
同梱のグリフ名の対応表は、[Adobe Glyph List のライセンス](LICENSE-Adobe-AGL.md)に従って配布する。
同梱の Liberation フォント（Copyright (c) 2012 Red Hat, Inc.; digitized data copyright (c) 2010 Google Corporation）は、SIL Open Font License 1.1（[fonts/liberation/LICENSE](fonts/liberation/LICENSE)）に従って配布する。
同梱の Noto Sans CJK（Copyright 2014-2021 Adobe）と Noto Serif CJK（Copyright 2017-2024 Adobe）のフォントは、SIL Open Font License 1.1（[fonts/noto-cjk/LICENSE](fonts/noto-cjk/LICENSE)）に従って配布する。
同梱の Noto Sans Devanagari、Noto Sans Bengali（Copyright 2022、2025 The Noto Project Authors）、Noto Naskh Arabic（Copyright 2022 The Noto Project Authors）のフォントは、SIL Open Font License 1.1（[fonts/noto/LICENSE](fonts/noto/LICENSE)）に従って配布する。
フォントは、バイナリと `shem.wasm` をおよそ 100 MB 大きくする。そのうち Devanagari、Bengali、Arabic のフォントは 0.89 MB である。
