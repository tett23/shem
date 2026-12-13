# 原稿のプリフライトと PDF の分版表示で、どの印刷条件を見分けられるか

## 概要

2026-12-13 に、同じ PDF を Illustrator で開き、InDesign に配置し、Acrobat Pro で直接表示した。
白をシアンの上に重ねると、Acrobat と InDesign はオーバープリントモード（OPM）0 と 1 を区別した。
Illustrator ではどちらのモードでもシアンに見えた。
この差は、色の変換や読み込みの警告が出ないプロセス色だけの試料でも再現した。
印刷用 PDF の判定には、編集用に開き直した表示だけでなく、元の PDF の描画命令と分版結果を残す必要がある。

InDesign ではインキ制限を 320% にした 4 回とも、入力の合計が 319.9% の領域まで赤くなった。
同じ文書で PDF を配置した直後の［基本］のプリフライトは「エラーなし」だった。
同じ PDF を shem で分版し、プロセス 4 版の合計を 320% と比較すると、320.1% と 321% の 2 箇所だけが上限を超えた。
Acrobat の PDF/X-4 検査では、DeviceN の 2 特色のうち一方しか色材を定義しないと指摘が残り、両方を定義するとその指摘だけが消えた。
この修正前後で shem の全 48 ページの版名と各版の全画素は一致した。

## 範囲と方法

macOS 27.0（26A428）の日本語 UI で Illustrator 31.0.1、InDesign 22.0.0.104、Acrobat Pro 26.003.22110 を使った。
InDesign のライブプリフライト [P1]、Acrobat の出力プレビュー [P2] と規格検査 [P3]、Illustrator の分版と重ね刷りの表示 [P4, P5] を調べた。
検査プロファイルの指摘、読み込み時の警告、プレビューで見える変化を別々に記録した。
印刷条件を変えるテストには、値の境界を挟む組、要因を一つずつ加えた対照、ページ順を変えた対照を使った。
下表の 48 条件を基に、色材の定義やページ構成を変えた計 13 ファイルを使った。
試料は通常の PDF 1.6 で、MediaBox と TrimBox がともに 504 × 648 pt、出力インテントと ICC プロファイルがない。
PDF/X-4 準拠を宣言していない。
DNP の実機 RIP、網点、物理的な加工、インキの測色値は検証していない。

[一覧版](fixtures/2026-12-13-preflight/grid.pdf) は左上から右へ 6 列、上から下へ 8 行に並べた。
[条件表](fixtures/2026-12-13-preflight/cases.tsv) で ID と行列、[順序版](fixtures/2026-12-13-preflight/pages.pdf) と [並べ替え版](fixtures/2026-12-13-preflight/shuffle.pdf) のページ番号を対応させた。
後者の順序は Python の `random.Random(20261213).shuffle` で固定した。

| ID | 変えた要因 | 比較条件 |
| --- | --- | --- |
| 01–06 | プロセス総インキ量 | CMY を各 100% とし、K を 0、19、19.9、20、20.1、21% にした |
| 07–12 | プロセス白と K 100% | C 100% の上で Off、On0、On1 の順に重ねた |
| 13–24 | Varnish、Foil、Emboss、White_Ink | 各版で Off 100%、On1 100%、On1 50% を比較した |
| 25–28 | DIC 1、PANTONE 185 C、PANTONE 185 U、PANTONE 185 c | 版名だけを変えた |
| 29–30 | DeviceN | Varnish 100% と Foil 50% の組を On0 と On1 で重ねた |
| 31–39 | DeviceRGB 画像 | 一辺 1 インチで 72、149、150、151、299、300、301、600、1200 ppi とした |
| 40–42 | ベクトルの塗り | DeviceRGB、DeviceGray、DeviceCMYK を使った |
| 43–48 | K 100% の線幅 | 0、0.1、0.24、0.25、0.26、0.5 pt とした |

Off は `/OP false /op false /OPM 1`、On0 と On1 は `/OP true /op true` で OPM をそれぞれ 0 と 1 にした。
重ねた前景は塗りなので、線の OP を独立に確かめた結果には使えない。
すべての Separation に同じ代替色 M 100% を与え、DeviceN の代替色は 2 成分を a、b として M を a + b − ab とした。
版名の `#20` は空白を表す。
DIC と PANTONE の公式色見本も、白インクの不透明度モデルも使っていない。

## 詳細

### シアンの上に置いた白と黒

各セルには左から Off、On0、On1 の順に前景の中心の見え方を記した [M1]。

| 経路 | 白（07–09） | 黒（10–12） |
| --- | --- | --- |
| Illustrator の通常表示 | 白、白、白 | 黒、黒、黒 |
| Illustrator の CPU オーバープリントプレビュー | 白、シアン、シアン | 墨色、濃紺、濃紺 |
| InDesign の GPU プレビュー | 白、白、白 | 黒、黒、黒 |
| InDesign のオーバープリントプレビュー | 白、白、シアン | 黒、黒、黒 |
| Acrobat の通常表示 | 白、白、白 | 墨色、墨色、墨色 |
| Acrobat の出力プレビュー | 白、白、シアン | 墨色、墨色、濃紺 |

Acrobat では「出力プレビュー」の起動後、ツールパネルを閉じてページの表示幅を広げても、先頭 30 個の中心値が同じだった。
InDesign の黒 3 個は画面の RGB だけでは下地の有無を判定できない。
一方、13–30 の重ね刷り表示では 3 製品の中心値が 18 個とも一致した。
通常表示の 29–30 は InDesign だけが他の特色より暗く見えた。

### Illustrator で開いたときの警告と版名

一覧版を開くと、PDF オブジェクトの再解釈と「不明なイメージング要素が見つかりました。」の警告が出た。
続く混在カラーモードの選択では初期の RGB から CMYK に切り替えた。
「プリント」の「出力」で CMYK 4 版と上記の特色 8 版が別々に並び、末尾の C と c も別の行だった。
印刷をキャンセルし、読み込み後の文書を保存しなかった。

同じ先頭 12 個から試料を段階的に増やし、開いた直後のダイアログを比較した。
表の「なし」はその列のダイアログが出なかったことを示す。
混在色だけを比較した 2 ファイルでは、変換の選択画面でキャンセルした。

| 試料 | 一覧版から取り出した ID と変更点 | 再解釈 | カラーモード変換 |
| --- | --- | --- | --- |
| [process](fixtures/2026-12-13-preflight/process.pdf) | 01–12 | なし | なし |
| [single](fixtures/2026-12-13-preflight/single.pdf) | 01–28 | なし | なし |
| [mixed](fixtures/2026-12-13-preflight/mixed.pdf) | 01–28 と 40（RGB の塗り） | なし | あり |
| [rgb-image](fixtures/2026-12-13-preflight/rgb-image.pdf) | 01–28 と 31（RGB 画像） | なし | あり |
| [pair](fixtures/2026-12-13-preflight/pair.pdf) | 01–30、Type 4、色材辞書なし | あり | なし |
| [pair-full](fixtures/2026-12-13-preflight/pair-full.pdf) | 01–30、Type 4、両色材あり | あり | なし |
| [sampled-bare](fixtures/2026-12-13-preflight/sampled-bare.pdf) | 01–30、Type 0、色材辞書なし | あり | なし |
| [sampled](fixtures/2026-12-13-preflight/sampled.pdf) | 01–30、Type 0、両色材あり | あり | なし |
| grid | 01–48 | あり | あり |

process でも白の On0 と On1 はともにシアン、黒の On0 と On1 はともに濃紺だった。
この表示差を再解釈の警告や混在色の変換だけでは説明できない。
また、2 色の DeviceN を足した 4 試料では、色材辞書の有無と濃度変換の形式を変えても再解釈の警告が出た。
警告には対象のオブジェクト番号がなく、すべての DeviceN で同じ警告が出るかは分からない。

Type 4 は前述の式を計算し、Type 0 は同じ式の四隅を 8 bit の 2 × 2 標本表にして 1 次補間した。
4 試料の 29、30 の重ね刷り表示はどれも中心が `400e49` だった。
独立の照合として Poppler 26.11.0 の `pdftoppm -r 72 -singlefile 入力.pdf 出力名` で得た 4 枚の PPM は、SHA-256 がすべて `9f88ecbd322de41408da7c9535d15401a1424d75d5d9131f943be8b78a0e544d` だった。
この照合は合成画像だけを比較しており、各版のインキ量の一致を保証しない。

### InDesign の配置と基本プロファイル

A4 縦 1 ページの新規ドキュメントに一覧版を原寸でリンク配置した。
空の状態、配置後の検査が終わった状態、オーバープリントプレビューに切り替えた状態のいずれも、［基本］（作業用）は「エラーなし」と表示した。
この結果だけでは配置 PDF 内の各画像、線幅、総インキ量が入稿条件を満たすとはいえない。

同じページの余白にテキストフレームを作り、「校正用の短文。」を 1 回入れると「エラーなし」、12 回分の 84 文字に置き換えると右下に赤いプラス記号が出て「1 エラー」になった。
この件数はステータスバーで読んだ。
操作中に InDesign との接続が切れたため、復元された一覧版と短文、フレーム位置、赤いプラス記号を照合してから検査を続けた。
プリフライトパネルの分類は「テキスト (1)」であり、短文 1 回に戻すとエラーが消えた。

#### 文字数とフレーム幅による再検査

復元後のプロパティで幅 50 mm、高さ 11.5 mm、基本段落を確認した。
文字パネルは小塚明朝 Pr6N R、13 Q、自動行送り 22.75 H、水平・垂直比率 100%、トラッキング 0 だった。
横組みで「校」だけを繰り返し、文字数を変えた後に幅を変えた。

| 固定条件 | 試した値（順序どおり） | ［基本］の件数 |
| --- | --- | --- |
| 幅 50 mm | 29、30、31、32 文字 | 0、0、1、1 |
| 32 文字 | 51.50 mm の次に 51.90–51.98 mm を 0.01 mm 刻みで検査 | すべて 1 |
| 32 文字 | 51.99、52.00、52.01、51.99 mm | すべて 0 |
| 32 文字 | 51.98、51.97、51.96、51.95、52.00 mm | 1、1、1、1、0 |

設定後にプロパティの幅を読み返し、指定値が反映されて検査件数が出た試行だけを表に含めた。
30 文字は 15 文字ずつ 2 行に収まり、31 文字ではフレームの右下に赤いプラス記号が出た。
51.98 mm と 51.99 mm の間で増減の両方向とも件数が切り替わった。
別のフォント、句読点を含む文、連結フレームにも同じ幅を適用できるかは未確認である。

### Acrobat の PDF/X-4 検査

「印刷工程」の「プリフライト」でライブラリ「PDF 規格」から「PDF/X-4 への準拠を確認」を選び、「解析」だけを実行した [P3]。
順序版と並べ替え版を各 48 ページまとめて解析すると、結果に同じ 5 分類が表示された。
内訳は出力インテントなし、PDF/X-4 エントリなしまたは不正、XMP なし、文書 ID なし、DeviceN の特色の色材エントリ不足だった。
最後の指摘を展開すると、順序版は 29、30 ページ、並べ替え版は 31、42 ページだった。
どちらも ID 29 と 30 の Varnish と Foil の組で、該当箇所は 2 件だった。
この 2 通りの順序では、指摘の対象は変わらなかった。

[10 ページの対照](fixtures/2026-12-13-preflight/colorants.pdf) で、DeviceN の成分順を Varnish、Foil に固定した。
奇数ページを On0、偶数ページを On1 とし、属性辞書の `/Colorants` に各特色の Separation を加えた。
「DeviceN カラーにすべての特色の色材エントリがない」を展開すると 1–6 ページの計 6 箇所が表示された。

| ページ | 色材辞書のキー（記述順） | 該当箇所 |
| --- | --- | ---: |
| 1–2 | 属性辞書なし | 2 |
| 3–4 | Varnish のみ | 2 |
| 5–6 | Foil のみ | 2 |
| 7–8 | Varnish、Foil | 0 |
| 9–10 | Foil、Varnish | 0 |

[両方を定義した順序版](fixtures/2026-12-13-preflight/complete.pdf) の全 48 ページでも色材の指摘は消え、文書に対する他の 4 分類が残った。
この試料では別ページに同じ版名の Separation があっても、DeviceN 自体に色材の定義が必要だった。
辞書のキーの記述順だけを逆にしても、指摘の有無は変わらなかった。
画像の解像度や細線について、このプロファイルで個別の指摘は表示されなかった。
この検査から 72 ppi や幅 0 の線を許容する入稿条件は導けない。

### インキ制限の境界と加工版

InDesign の「ウィンドウ」から「出力」、「分版プレビュー」を開き、表示を「インキ限定」にした [P6]。
入力欄で整数の制限値を確定し、再度開いた欄の値と照合した。
表示倍率 67.14% で 28 種類の設定を計 34 回試し、各回で 01–42 の中心を読んだ [M2]。
JPEG の赤成分が緑成分より 35 階調を超えて大きい中心を赤と数えた。
この差は画面の赤とグレーを分類するために選んだ値である。

| パッチ | 入力から計算した合計 | 赤だった設定 | グレーだった設定 |
| --- | ---: | ---: | ---: |
| 01 | 300% | 300% | 301% |
| 02 | 319% | 319% | 320% |
| 03–05 | 319.9%、320%、320.1% | 320% | 321% |
| 06 | 321% | 322% | 323% |
| 10、11 の墨 | 100%（墨のみ） | 100% | 101% |
| 12 の墨とシアン | 200%（下地込み） | 200% | 201% |
| 14、17、20、23 の加工版とシアン | 200%（下地込み） | 200% | 201% |
| 15、18、21、24 の加工版とシアン | 150%（下地込み） | 151% | 152% |
| 29、30 の DeviceN とシアン | 250%（下地込み） | 251% | 252% |

Adobe は制限超過を赤、範囲内をグレーと説明する [P6]。
今回の入力の小数をそのまま加算して制限値との大小を比較しても、赤い領域を再現できない。
量子化の方法や内部の比較演算子は特定していない。
例えば制限値 320% で 03–05 の中心はすべて `fd8c8a`、02 は `808080` だった。
入稿判定では数値の根拠を別に持ち、プレビューで赤くなったという観測を残すのがよい。

墨の通常の重ね刷り表示で見分けられなかった 11 と 12 は、制限値 200% で 12 だけが赤くなった。
また、代替色を同じにしたニス、箔、エンボス、白インクは、いずれもシアンとの重なりで警告が変わった。
この結果から加工版を印刷所のプロセス総インキ量に加えるべきかは決まらない。
印刷所と合意した対象版の集合と、加工版にも反応する画面表示を区別する必要がある。

### shem の 16 ビット分版と突き合わせる

実測に使った shem 0.1.0-rc12 のソースをコミット `c7eaba8918b7d11bbcf5f3b902d1ab4b90cf2683` に固定した [M3]。
出力インテントがないため、テスト用の合成 CMYK プロファイルを明示して `Session::render_separations` を 72 dpi で呼び出した。
実機の出力プロファイルを使っていないので、RGB 画像の変換後の色を Adobe 製品と比較しなかった。
比較したのはプロセス色の指定、特色の残り方、ページ順と色材定義を変えたときの分版結果である。

一覧版の 01–42 の各中心 1 画素を `offset::check_ink` に渡し、印刷方式を指定せずに `CustomerLimit::Percent(320)` を適用した。
CMYK の 16 ビット値の和 S について `100 × S > 320 × 65535` のときだけ上限超過になる [P7]。

| ID | 入力の合計 | S | InDesign の 320% 表示 | shem の上限超過 |
| --- | ---: | ---: | --- | --- |
| 01 | 300% | 196605 | グレー | なし |
| 02 | 319% | 209057 | グレー | なし |
| 03 | 319.9% | 209646 | 赤 | なし |
| 04 | 320% | 209712 | 赤 | なし |
| 05 | 320.1% | 209778 | 赤 | あり |
| 06 | 321% | 210367 | 赤 | あり |

白の 07–09 と墨の 10–12 では、シアンの値が両組とも 0、0、65535 だった。
これは Acrobat の出力プレビューで On1 だけに下地が見えたことと整合する。
一方、29 と 30 ではどちらも C が 65535、Varnish が 65535、Foil が 32768 で、CMYK の和は 65535 だった。
InDesign が制限値 250% で赤くしたこの 2 箇所は、shem のプロセス 4 版の合計では 100% になる。

分版結果は 1 画素の比較に加え、画像寸法、全版の名前と順序、各版の全標本を比較した。
順序版と並べ替え版は条件表で対応させた全 48 ページ、順序版と両色材を定義した版も全 48 ページで一致した。
pair と pair-full、sampled、sampled-bare の 3 組も一致した。
この結果と Acrobat の指摘を合わせると、分版画像の比較だけでは色材辞書の欠落を検出できない。
[shem ADR 0092](../adr/0092-verify-rip-output.md) の入力検査と分版検査をそれぞれ試す対照に使える。

#### RGB 描画の事前検査を通る場合

調査中に RIP 入力検査が追加されたため、コミット `cd07a93f3f5faea1b945726b7c4d2bb2aebe6201` でも測定した [M5, P8]。
前述の分版比較がすべて通り、414 標本の表も元の測定とバイト一致した。
`rip_input::observe` は 72 dpi で 13 ファイル、計 163 ページすべてを描画し、各ファイルのページ数を返した。
この API が返す `Rendered` は RGB 描画まで完了したという意味である。
Acrobat の PDF/X-4 検査で 6 箇所の色材不足が出た colorants でも `Rendered { pages: 10 }` だった。
したがって、入稿時には描画の可否と PDF/X-4 の検査結果を別の項目として示す必要がある。

#### インキ制限の差を対象版と比較式に分ける

InDesign の赤い表示は、対象を全版に広げ、上限ちょうどを含めても完全には再現できなかった。
重複する制限値で赤くなった ID が毎回同じであることを確かめ、各設定を 1 回だけ数えた。
色変換の影響を避けるため 01–30 に絞り、28 設定と組み合わせた 840 通りを比較した [M4]。
以下は測定済みの 16 ビット値に算術式を適用した結果であり、InDesign の内部処理を示すものではない。

| 比較する ID | 組数 | CMYK のみで上限を超える | 全版で上限を超える | 全版で上限以上 |
| --- | ---: | ---: | ---: | ---: |
| 01–06 | 168 | 5 | 5 | 3 |
| 07–12 | 168 | 4 | 4 | 0 |
| 13–30 | 504 | 112 | 18 | 6 |
| 不一致の合計 | 840 | 121 | 27 | 9 |

表の右 3 列は、それぞれの条件と赤い表示が食い違った組数である。
いずれも InDesign だけが赤くした。
全版の和で上限以上を数えても残った 9 組は、151% の 15、18、21、24、251% の 29、30、320% の 03、321% と 322% の 06 だった。
この 9 組は量子化などを別の試料で調べるときの再現点にできる。
入稿時の上限比較に画面上の差を補う許容値を加える根拠にはならない。

## 再現と残る問い

[試料のディレクトリ](fixtures/2026-12-13-preflight/) で `shasum -a 256 -c SHA256SUMS` を実行して入力を照合する。
通常表示と重ね刷り表示を同じ倍率で比較し、各パッチの縁を避けて中心を読む。
画面キャプチャの JPEG を復号した RGB の 16 進値は表示差を追うための記録であり、RIP の出力値や色差の許容値には使わない。
細線の行は中心の 1 画素で線幅を評価できないので画面の採取対象から外した。
Acrobat の検査は「PDF/X-4 への準拠を確認」に限った。
個別の解像度・線幅チェックのしきい値、Acrobat の総インキ量警告の境界、別のカラー設定や印刷所での再現性は未確認である。

### shem の測定を再現する

shem リポジトリのルートで次のコマンドを実行する。
テスト用プロファイルがライブラリ内部にあるため、指定コミットの一時コピーにだけ測定用のテストを追加する。
測定環境は rustc 1.100.0 で、テストは 2 件とも通った。
13 ファイルから取り出した 414 標本の測定表を照合する。

```sh
set -eu
fixtures=docs/research/fixtures/2026-12-13-preflight
tmp=$(mktemp -d)
git archive c7eaba8918b7d11bbcf5f3b902d1ab4b90cf2683 | tar -xf - -C "$tmp"
cp -R "$fixtures" "$tmp/fixtures"
cd "$tmp"
printf '\n' >> src/lib.rs
cat fixtures/measure.rs >> src/lib.rs
CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_OPT_LEVEL=0 cargo test --locked --offline -j 1 --lib -- \
  --exact measure_plate_equality measure_print_conditions --nocapture --test-threads=1 > run.log
sed -n 's/^.*OBS	//p' run.log > observed.tsv
tail -n +2 fixtures/shem.tsv > recorded.tsv
cmp observed.tsv recorded.tsv
```

測定表の `page` と `patch_on_page` は 1 始まりで、1 ページ 1 条件の試料では後者は常に 1 になる。
mixed と rgb-image の 29 番目はそれぞれ ID 40 と 31 に対応する。
一覧版は左上から 0 始まりの画素座標 (52, 44) を起点に縦横 80 画素間隔、1 条件のページは (252, 324) を読んだ。
1 ページ 1 条件の細線も記録には含めたが、線幅の合否には使わない。

追加測定では、上の `git archive` のコミットを `cd07a93f3f5faea1b945726b7c4d2bb2aebe6201` に替え、新しい一時コピーを使う。
`cat fixtures/measure.rs >> src/lib.rs` の直後に `cat fixtures/observe.rs >> src/lib.rs` を実行し、`--exact` の後のテスト名に `measure_rgb_input` を加える。
この版では 3 件が通った。
ログで `RGB` とタブに続くファイル名と戻り値を [M5] と照合する。

## 参考文献

- [M1] 2026-12-13 の実測値を [Illustrator](fixtures/2026-12-13-preflight/illustrator.tsv)、[InDesign](fixtures/2026-12-13-preflight/indesign.tsv)、[Acrobat](fixtures/2026-12-13-preflight/acrobat.tsv) に記録した。
  各行の preview は通常表示、op は重ね刷り表示で、末尾の数字は列番号を表す。
- [M2] 2026-12-13 の [InDesign のインキ制限と赤く表示された ID](fixtures/2026-12-13-preflight/indesign-ink.tsv) は試行順に並べた。
  ハイフンは両端を含む範囲を表し、none は該当なしを表す。
- [M3] 2026-12-13 の [測定用テスト](fixtures/2026-12-13-preflight/measure.rs) で得た [shem の 414 標本](fixtures/2026-12-13-preflight/shem.tsv) に、版ごとの値、CMYK の和、上限超過の有無を記録した。
- [M4] [比較結果](fixtures/2026-12-13-preflight/ink-differences.tsv) は [M2] と [M3] から、少なくとも 1 式で不一致のあった組だけを抜き出した。
  `indesign_red` は赤い表示、`cmyk_gt`、`all_gt`、`all_ge` は表の右 3 列の条件が成立すれば 1、それ以外は 0 とした。
- [M5] 2026-12-13 の [RGB 描画の検査用テスト](fixtures/2026-12-13-preflight/observe.rs) と [13 ファイルの戻り値](fixtures/2026-12-13-preflight/rgb.tsv)。
- [P1] Adobe, [Configure and use the preflight panel](https://helpx.adobe.com/indesign/desktop/print/preflight/configure-and-use-the-preflight-panel.html)、2026-06-02 更新、検査プロファイルと対象範囲の節。
- [P2] Adobe, [Preview output (Acrobat Pro)](https://helpx.adobe.com/acrobat/desktop/print-documents/manage-color-and-print-quality/previewing-output-acrobat-pro.html)、2026-02-26 更新、色警告と分版の節。
- [P3] Adobe, [Viewing preflight results, objects, and resources (Acrobat Pro)](https://helpx.adobe.com/acrobat/desktop/print-documents/preflight-pdfs-for-print-production/viewing-preflight-results-objects-resources.html)、2026-02-26 更新、解析結果とリソースの節。
- [P4] Adobe, [Preview color separations](https://helpx.adobe.com/illustrator/desktop/manage-colors/learn-color-basics/preview-color-separations.html)、2026-10-25 更新、個別の分版表示の節。
- [P5] Adobe, [Set up and manage overprinting](https://helpx.adobe.com/illustrator/desktop/manage-colors/apply-transparency-and-blending/set-up-and-manage-overprinting.html)、2026-10-25 更新、重ね刷りのシミュレーションの節。
- [P6] Adobe, [Preview color separations and ink coverage](https://helpx.adobe.com/indesign/desktop/print/color-output-and-separations/preview-color-separations-and-ink-coverage.html)、2026-06-02 更新、Check ink coverage limits。
- [P7] shem、コミット `c7eaba8918b7d11bbcf5f3b902d1ab4b90cf2683` の [分版](https://github.com/tett23/shem/blob/c7eaba8918b7d11bbcf5f3b902d1ab4b90cf2683/src/render.rs#L3138)、[総インキ量](https://github.com/tett23/shem/blob/c7eaba8918b7d11bbcf5f3b902d1ab4b90cf2683/src/offset/ink.rs#L133)、[合成プロファイル](https://github.com/tett23/shem/blob/c7eaba8918b7d11bbcf5f3b902d1ab4b90cf2683/src/color/icc/proof/tests.rs#L73)。

- [P8] shem、コミット `cd07a93f3f5faea1b945726b7c4d2bb2aebe6201` の [rip_input::observe と render](https://github.com/tett23/shem/blob/cd07a93f3f5faea1b945726b7c4d2bb2aebe6201/src/rip_input.rs#L39)。

Adobe Help で製品名と `preflight panel`、`preflight results`、`preview output`、`preview color separations`、`ink limit`、`overprinting` を照合した。
