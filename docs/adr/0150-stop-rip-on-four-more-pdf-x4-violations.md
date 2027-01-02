# ADR 0150: `shem rip` は、印刷条件と合わない装置の色、紙面にかかる注釈、レイヤーの `AS`、DeviceN の重複した色材名で止まる

Status: accepted-pending

## 文脈

`shem rip` は PDF/X-4 の PDF だけを受けるが、次の四つの違反を何も知らせずに通す。

1. 印刷条件と合わない装置の色空間で描く PDF。CMYK の印刷条件で DeviceRGB を使うものが代表である。
2. 注釈の矩形が裁ち落としの内側に入る PDF。
3. レイヤー（オプショナルコンテンツ）の構成に、用途ごとの自動の切り替え `AS` を書いた PDF。
4. DeviceN の色材名が重複する PDF。

どれも、作った人が気づかないまま版が変わりうる。
たとえば DeviceRGB の黒い文字は、K だけの黒ではなく四色の掛け合わせになる。

[ADR 0140](0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md) は、製版では規格に反する入力をエラーにするという指示者の方針を記録し、フォントの規定に当てはめた。
本 ADR は、同じ方針を上の四つに当てはめる。

本 ADR では、次の二つの語を使う。

- **印刷条件**：PDF/X の出力インテントの ICC プロファイルが表す色空間。CMYK、RGB、グレーのどれかである。
- **紙面の枠**：ページの BleedBox。無ければ TrimBox、それも無ければ ArtBox とする。
  PDF/X-4 は TrimBox か ArtBox を求めるが、どれも無いページでは、PDF の既定値に従って CropBox、それも無ければ MediaBox を使う。

## 調査した事項

本節の実行の結果は、0.1.0-rc14 の shem に、合成した PDF/X-4 の PDF を渡して得た。
タグ `v0.1.0-rc14` と、main のコミット f37c758 とで、`src/`、`Cargo.toml`、`Cargo.lock` に差はない。

### 今の振る舞い

次の入力は、どれも終了コード 0 で、標準エラーに何も書かずに版を公開した。

| 入力 | 版 |
| --- | --- |
| CMYK の印刷条件で、DeviceRGB の黒の塗り、画像、DeviceRGB を基底にした Indexed | 合成した ICC プロファイルで、CMYK が各 100% |
| 上の塗りを、非表示のレイヤーに入れたもの | 何も描かない |
| 印刷のフラグが無い `Stamp` の注釈（枠の内側） | 外観を描く |
| 印刷のフラグと `NoView` のある `Stamp` の注釈（枠の内側） | 描かない |
| 外観の無い `Link` の注釈（枠の内側） | 何も描かない |
| `AS` で、画面では隠し、印刷では見せるレイヤー | 描かない |
| `AS` で、画面では見せ、印刷では隠すレイヤー | 描く |
| `Configs` の構成に空の `AS` | 何も変わらない |
| DeviceN の `[/Foil /Foil]`、濃度 0.3 と 1、`Colorants` に Foil あり | Foil が 30% |

次の入力も終了コード 0 だったが、違反ではない。

| 入力 | 違反でない理由 |
| --- | --- |
| DeviceRGB の黒の塗り。リソースの `DefaultRGB` が RGB の ICCBased | 6.4.3.1 により、ICCBased の色とみなす |
| RGB の ICCBased の黒の塗り | 6.4.3.3 が許す |
| DeviceRGB を選び、描く前に DeviceCMYK に選び直したもの | DeviceRGB で描く要素が無い |
| 枠の外側に接する `Stamp` の注釈 | 6.17 は、辺が接するだけなら外とみなす |

RGB の印刷条件の PDF は、色を調べる前に `cannot read the CMYK output ICC profile` で止まった。
今の製版は、CMYK の印刷条件だけを扱う。

### 規格の規定

ISO 15930-7:2010 の規定は、golem にある条項の索引で確かめた（[pdf-x-4-clause-rule-index.tsv](https://github.com/tett23/golem/blob/a2c4a519f/docs/golem-pdf/research/pdf-x-4-clause-rule-index.tsv)）。

| 条項 | 規定 |
| --- | --- |
| 6.1.3 | レイヤーの中の内容は、表示されなくても印刷要素として扱う |
| 6.2 | 印刷要素でないものの外観には、第 6 条の要件を当てはめない |
| 6.4.3.1 | 装置の色空間に `DefaultGray`、`DefaultRGB`、`DefaultCMYK` があれば、その色空間の指定とみなす。6.4.3 の要件は、Indexed と Pattern の基底の色空間にも当てる |
| 6.4.3.2 | 装置の色空間は、印刷条件と一致するときと、CMYK の印刷条件で DeviceGray を使うときだけ、印刷要素に使える |
| 6.17 | `TrapNet` と `PrinterMark` のほかの注釈の `Rect` は、紙面の枠の完全な外に置く。`PrinterMark` の `Rect` は、TrimBox か ArtBox の完全な外に置く。隠した注釈も対象である |
| 6.24 | レイヤーのどの構成にも `AS` を書かない。どの構成にも `Name` を書く |

6.4.3.2 を印刷条件ごとに書き下すと、使える装置の色空間は次のとおりになる。

| 印刷条件 | DeviceGray | DeviceRGB | DeviceCMYK |
| --- | --- | --- | --- |
| CMYK | 使える | 使えない | 使える |
| RGB | 使えない | 使える | 使えない |
| グレー | 使える | 使えない | 使えない |

DeviceN の色材名は、ISO 32000-1 の 8.6.6.5 が、`None` を除いて互いに異なるよう求める。
PDF/X-4 のもとになる PDF 1.6 にも同じ規定があり、golem の台帳は `PDF16-GP-14` の行に置いている（[Embedded.hs](https://github.com/tett23/golem/blob/a2c4a519f/modules/golem-pdf/src/Golem/Pdf/X4/Ledger/Embedded.hs)）。

ソフトマスクの画像とグループに 6.4.3.2 を当てるかは、同じ索引が「決まっていない」と記している。

### 入力規則の検査

入力規則の検査は、四つの違反を調べるのに要る情報をほとんど持っている。

- 色の検査は、塗りと線の色空間を、`Default` の置き換えを済ませた形で追っている（[color_space.rs L72-L142](https://github.com/tett23/shem/blob/f37c758cd49bd1c293ec2354328790c1e8882f42/src/rip_input/pdfx4/graphics/color_space.rs#L72-L142)）。しかし、塗りの判定では、4 色の ICCBased だけを調べる。
- 注釈の検査は、`PrinterMark` と `TrapNet` の外観だけを調べ、ほかの注釈を読み飛ばす（[graphics.rs L571-L612](https://github.com/tett23/shem/blob/f37c758cd49bd1c293ec2354328790c1e8882f42/src/rip_input/pdfx4/graphics.rs#L571-L612)）。
- レイヤーの構成を調べる規則は無い。描画は、[ADR 0074](0074-optional-content.md) のとおり、`AS` の `View` の項目を当てる（[optional.rs](https://github.com/tett23/shem/blob/f37c758cd49bd1c293ec2354328790c1e8882f42/src/optional.rs)）。

### golem の本への影響

golem の見本のうち、手元にあった PDF/X の PDF 16 個を、自作の簡易な走査で調べた。
四つの違反は一つも見つからず、レイヤーを持つ PDF も無かった。

16 個のうち 12 個は 2027-01-01 の夜から翌日の未明に組んだもの、4 個はリポジトリに入っているものである。
その後の main の変更では組み直していない。
『The Tempest』、『朝の川は二度と同じ色をしない』など、この走査のときに印刷用の PDF が手元に無かった本は調べていない。
走査は Flate で圧縮したストリームだけを読む。

golem は、印刷条件のある本ではページのリンク注釈を省く（golem の仕様書、[root ADR 0350](https://github.com/tett23/golem/blob/main/docs/adr/0350-omit-page-link-annotations-from-pdf-x-4.md)）。
RGB の画像は変換せずに書くが、走査した PDF に DeviceRGB は一つも無かった。

golem のロードマップには、RGB の画像と色を変換せずに印刷所へ渡す入稿がある。
ICC プロファイルを付ける形なので、CMYK の印刷条件でも本 ADR の規則に違反しない。
RGB の印刷条件を使う場合も、DeviceRGB は規則を満たす。

### 今あるテストへの影響

[ADR 0140](0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md) のテストが使う共通の試料は、本 ADR の規則の違反を二つ含む。

- `Stamp`、`Popup`、`PrinterMark` の注釈を、ページの全面に置く。ページの枠は MediaBox だけである（[production_text.rs L48-L60](https://github.com/tett23/shem/blob/f37c758cd49bd1c293ec2354328790c1e8882f42/tests/common/production_text.rs#L48-L60)）。
- Catalog の `OCProperties` の `D` に、`Name` が無い（[同 L441](https://github.com/tett23/shem/blob/f37c758cd49bd1c293ec2354328790c1e8882f42/tests/common/production_text.rs#L441)）。この Catalog は、レイヤーを使わない例にも入る。

どちらも、テストの入力を直す必要がある。

本 ADR の規則は、まだ試作していない。
調べたときに計算機が混んでおり、shem のビルドを見合わせたためである。

## 案の比較

四つの違反の扱いとして、警告して続ける案と、止める案を比べた。

| 案 | 利点 | 欠点 |
| --- | --- | --- |
| A. 警告して版を公開する | 今まで版を作れた PDF が、これからも通る | 終了コードだけを見る呼び出し側は気づかない。違反のある PDF の版が製版に回る |
| B. 止める | 違反のある PDF の版が公開されない | 版に影響しない違反でも止まる。枠の内側にある、見えない `Link` などが当たる |

本 ADR は案 B を採る。
条文が明確で、今ある PDF/X-4 の規則もすべて違反を停止にしているからである。
版を見るだけなら `shem separate` が使え、そちらは PDF/X-4 の規則を調べない。

版に影響する違反だけを止める案は採らない。
注釈や `AS` を描くかどうかは RIP によって違いうるので、shem の版が変わらないことは、印刷所の版が変わらないことを示さない。

## 実装すること

PDF/X-4 の入力規則に、次の六つを足す。
違反があれば、`rip` はほかの入力規則と同じ形のエラーで止まり、何も公開しない。
`rip-check` は、`inputConformance` に同じ規則の判定を書く。
今の入力規則と同じく、判定不能でも `rip` は止まる。

| 規則 ID | 条項 | 違反になる条件 |
| --- | --- | --- |
| `device-color-space` | 6.4.3.2 | 印刷要素を、印刷条件で使えない装置の色空間で描く |
| `annotation-rect` | 6.17 | `TrapNet` と `PrinterMark` のほかの注釈の `Rect` が、紙面の枠と正の面積で重なる |
| `printer-mark-rect` | 6.17 | `PrinterMark` の `Rect` が、TrimBox（無ければ ArtBox）と正の面積で重なる |
| `optional-content.AS` | 6.24 | `OCProperties` の `D` か `Configs` の構成に `AS` がある。空の配列も含む |
| `optional-content.Name` | 6.24 | 同じ構成に、`Name` の文字列が無い |
| `devicen.names` | 6.1.1 | ファイルのどれかの DeviceN の色材名に、`None` を除いて同じ名前が二つ以上ある |

### 装置の色空間の判定

`device-color-space` は、塗り、線、文字、画像マスク、画像、シェーディングのそれぞれで、描くときの色空間を調べる。

- `Default` の色空間がある装置の色空間は、置き換えた後の色空間で判定する。
- Indexed と Pattern は、基底の色空間で判定する。
- 色空間を選んだだけで描かなければ、違反にしない。
- 色を指定せずに描いた要素は、PDF の初期値の DeviceGray で判定する。`DefaultGray` があれば、ほかと同じく置き換える。
- 非表示のレイヤーの中の要素も調べる。
- `TrapNet` と `PrinterMark` のほかの注釈の外観は調べない。
- ソフトマスクの画像とグループの内容は調べない。規格の範囲が決まっていないからである。
- Type3 を除くフォントの、描画モードが 3 か 7 の文字は、色を使わないので調べない。Type3 の手続きの中は、描画モードによらず調べる。
- Type3 の `d1` の手続きの中で指定した色は、描画で無視されるので調べず、文字を描いたときの色で判定する。

印刷条件が分からなければ、判定不能とする。

### 矩形の判定

`annotation-rect` と `printer-mark-rect` では、`Rect` と枠を、左下と右上の順に直してから比べる。
交わりの面積が 0 なら、辺や角が接していても外とみなす。
`Hidden`、`NoView`、`Print` のフラグ、外観の有無、注釈の `OC` は、判定に使わない。
`Rect` か `Subtype` を読めない注釈は、判定不能とする。

### レイヤーの構成と DeviceN の判定

レイヤーの構成は、`OCProperties` の `D` と、`Configs` の配列の各要素である。
`AS` の値が null なら、PDF の規則により `AS` が無いものとする。
`Name` の空文字列は違反にしない。
`D` が無いか、構成が辞書でなければ、判定不能とする。

`devicen.names` は、今の `devicen.colorants` と同じく、使われない DeviceN も調べる。
もとの PDF の規定であり、印刷要素に限らないからである。

### エラーの文面

違反の内容は次のとおりとする。
判定不能の内容には、読めなかった項目の名前を書く。
前に付く入力のパスと場所、`PDF/X-4 input violation: <規則 ID>: ` は、今の入力規則と同じである。

| 規則 ID | 内容 |
| --- | --- |
| `device-color-space` | `DeviceRGB does not match the CMYK output condition`（色空間と印刷条件の名前は入力による） |
| `annotation-rect` | `a <Subtype> annotation overlaps the <枠の名前>` |
| `printer-mark-rect` | `a PrinterMark annotation overlaps the <枠の名前>` |
| `optional-content.AS` | `an optional content configuration has AS` |
| `optional-content.Name` | `an optional content configuration has no Name` |
| `devicen.names` | `DeviceN names <名前> more than once` |

### 前の ADR と仕様書

[ADR 0140](0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md) の判定そのものは変えない。
ただし、[ADR 0140](0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md) が注釈で確かめた入力は、注釈が枠の内側にあると、本 ADR の規則で先に止まる。
共通の試料には TrimBox を足して注釈をその外に置き、`D` に `Name` を足す。

仕様書の PDF/X-4 の規則の表に、六つの規則を足す。
README の製版の節に、`rip` が止まる条件として四つの違反を足す。

## 実装しないこと

次の三つは描画の不具合であり、入力の検査では直らない。
本 ADR とは別の ADR で扱う。

- **細い線と塗り**：1 画素に満たない線が途切れ、面積 0 の塗りが消える。ISO 32000-1 の 10.6.4 は、図形が触れた画素をすべて塗るよう求める。golem の見本『Generative Studies』には 0.001 pt から 0.01 pt の線があり、2400 dpi の版で途切れることを二つの図で確かめた。
- **注釈の印刷のフラグ**：`shem separate` は、印刷しない注釈を版に描き、画面でだけ隠す注釈を描かない。`rip` では、本 ADR の後も、枠の外の注釈と、`TrapNet`、`PrinterMark` に残る。
- **レイヤーの `View`**：`shem separate` は、画面用の `View` の指定を版にも当てる。

次の検査も足さない。

- 白のオーバープリント、DeviceGray のオーバープリントなど、規格に反しないものの警告。
- 6.4.3.4 が求める、Separation と DeviceN の代替の色空間と、`Process` の色空間の制限。製版は、特色の代替に DeviceCMYK を求める今の検査で止まる。
- 6.24 のほかの規定（`Name` の重複、`Order` の内容など）。
- `shem render` と `shem separate` での検査。どちらも PDF/X-4 に限らない PDF を受けるからである。

## 不変条件

- `I1`：印刷要素を印刷条件で使えない装置の色空間で描くとき、かつそのときに限り、`device-color-space` の違反になる。違反があれば、`rip` は終了コード 1 で何も公開しない。
- `I2`：`TrapNet` と `PrinterMark` のほかの注釈が紙面の枠と正の面積で重なるとき、かつそのときに限り、`annotation-rect` の違反になる。フラグ、外観、`OC` を変えても結果は変わらない。
- `I3`：`PrinterMark` の注釈が TrimBox（無ければ ArtBox）と正の面積で重なるとき、かつそのときに限り、`printer-mark-rect` の違反になる。
- `I4`：レイヤーのどれかの構成に `AS` があるか `Name` が無い PDF は、対応する規則の違反で終了コード 1 になる。
- `I5`：DeviceN の色材名に `None` のほかの重複があれば、`devicen.names` の違反で終了コード 1 になる。
- `I6`：六つの規則に違反も判定不能も無い PDF では、`rip` の終了コード、標準エラー、TIFF のバイト列が、本 ADR の前と同じである。
- `I7`：`rip` が六つの規則のどれかで止まる PDF では、`rip-check` の `inputConformance` に、同じ規則の同じ判定がある。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| CMYK の印刷条件で、DeviceRGB の塗り、線、文字、画像マスク、画像、シェーディング | 違反 | I1 |
| CMYK の印刷条件で、DeviceRGB を基底にした Indexed と、色なしの Pattern | 違反 | I1 |
| CMYK の印刷条件で、非表示のレイヤーの中の DeviceRGB の塗り | 違反 | I1 |
| CMYK の印刷条件で、DeviceGray と DeviceCMYK | 成功 | I6 |
| `DefaultRGB` が ICCBased の DeviceRGB と、RGB の ICCBased | 成功 | I6 |
| DeviceRGB を選んだだけで描かない | 成功 | I6 |
| RGB の印刷条件で、DeviceRGB | 規則を満たす（入力の検査だけで確かめる） | I1 |
| RGB の印刷条件で、DeviceGray、DeviceCMYK、色を指定しない塗り | 違反（入力の検査だけで確かめる） | I1 |
| グレーの印刷条件で、DeviceGray | 規則を満たす（入力の検査だけで確かめる） | I1 |
| グレーの印刷条件で、DeviceRGB、DeviceCMYK | 違反（入力の検査だけで確かめる） | I1 |
| RGB の印刷条件で、`DefaultGray` が ICCBased の、色を指定しない塗り | 規則を満たす（入力の検査だけで確かめる） | I1 |
| DeviceRGB の、描画モード 3 と 7 の文字（Type3 を除く） | 成功 | I1, I6 |
| 描画モード 3 の Type3 の、`d0` の手続きの中の DeviceRGB の塗り | 違反 | I1 |
| DeviceCMYK で描いた Type3 の、`d1` の手続きの中の DeviceRGB の指定 | 成功 | I1, I6 |
| 枠の外の `Stamp` の外観の中の DeviceRGB | 成功 | I1, I6 |
| 注釈が無い、`Annots` が空 | 成功 | I6 |
| 枠の内側の、外観の無い `Link`、隠した `Stamp`、`Popup` | 違反 | I2 |
| 枠と辺だけ、角だけで接する注釈 | 成功 | I2, I6 |
| 枠と 1 pt だけ重なる注釈 | 違反 | I2 |
| BleedBox が無く、TrimBox の外にある注釈 | 成功 | I2, I6 |
| 枠が MediaBox だけのページの、MediaBox の内側の注釈 | 違反 | I2 |
| `Rect` を読めない `Stamp` | 判定不能で止まる | I7 |
| `PrinterMark` が BleedBox と重なり、TrimBox の外にある | 成功 | I3, I6 |
| `PrinterMark` が TrimBox と重なる | 違反 | I3 |
| `D` に `AS`、`D` に空の `AS`、`Configs` の二つ目の構成に `AS` | 違反 | I4 |
| `D` に `Name` が無い | 違反 | I4 |
| `AS` が null、`Name` が空文字列 | 成功 | I4, I6 |
| `D` が無い、`D` が辞書でない | 判定不能で止まる | I7 |
| `OCProperties` が無い | 成功 | I6 |
| DeviceN の `[/Foil /Foil]`。使うもの、使わないもの | 違反 | I5 |
| DeviceN の `[/None /None /Foil]` | 成功 | I5, I6 |
| DeviceN の `[/Foil /foil]`（二つの版を宣言） | 成功 | I5, I6 |

## 受けいれ条件

- `A1`：不変条件の表のすべての行が、自動のテストで通る。
- `A2`：golem の見本のうち、印刷条件のある本をすべて実装時の main で組み、その PDF を入力の検査に通して、六つの規則の違反が 0 件である。違反があれば、マージの前に指示者に知らせる。
- `A3`：`cargo test --locked` が通る。入力を直したテストのほかに、期待を変えたテストがない。

## テスト設計

- 表の行は、`tests/rip/` の今ある PDF/X-4 の組み立てを使って書く。テストの名前は `adr0150_i1_…` の形にする。
- RGB とグレーの印刷条件は製版で扱えないので、`rip_input` の検査を直接呼んで確かめる。
- `I6` は、今ある試料の TIFF のバイト列が変わらないことで確かめる。
- `I7` は、違反の規則ごとに一つの PDF を `rip` と `rip-check` に渡して比べる。
- `A2` は手元で一度行い、調べた本の一覧と結果を PR に書く。

## トレードオフ

版が正しくできる PDF でも止まることがある。
枠の内側に見えないリンクが残った PDF や、レイヤーの構成に `Name` を書かないソフトの PDF が当たる。
利用者は、書き出しの設定を変えるか、注釈を消すことになる。
実務の PDF/X-4 にどれだけあるかは調べていない。

外部の図版を貼った PDF で、DeviceRGB が残っていると止まる。
止まらなければ意図しない四色の版ができるので、ここで止めることが本 ADR の主な目的である。

## 参考文献

- ISO、[ISO 15930-7:2010](https://www.iso.org/standard/55843.html)、6.1.1、6.1.3、6.2、6.4.3.1、6.4.3.2、6.4.3.3、6.17、6.24。条文は golem の索引で確かめた。
- Adobe、[PDF 32000-1:2008](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf)（ISO 32000-1:2008 と同じ内容）、8.6.6.5、10.6.4、12.5.3。
- [ADR 0074](0074-optional-content.md)、[ADR 0076](0076-stored-annotation-appearances.md)：レイヤーと注釈の描画。
- [ADR 0101](0101-align-pdf-x4-decisions-with-golem.md)、[ADR 0140](0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md)：PDF/X-4 の規則の根拠と、違反を止める方針。
