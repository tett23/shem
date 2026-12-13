# shem の分版と網点をどこまで検査できるか

## 概要

商業印刷の RIP（Raster Image Processor）を検査するには、入力の適合性、版別の濃度、網点、出力ファイル、印刷機での再現を別々に判定する必要がある。
実際に Ghent PDF Output Suite 5.0 の個別ファイル 51 件を shem 0.1.0-rc12 に渡すと、32 件で RGB 画像を作成でき、19 件で描画が止まった [P1, P2]。
この 32 件の分版と印刷結果は未検証である。

とくに PDF/X-4 で許される網点辞書は Type 1 と 5 に限られ、受け手は HT を無視できる [P3]。
印刷所と取り決めたスクリーンを受け手の RIP で生成する場合、網点の検査にはジョブ設定と出力ビット列が要る。
Acrobat の出力プレビューだけで網点や解像度を承認することはできない [P4]。

公開プレビューから、総インキ量の推奨と上限を区別した境界試験を設計できる。
TIFF/IT-SD の必須タグと実機の許容差については、二次情報と完全版での確認事項を分けた。

## 範囲と方法

2026 年 12 月 13 日に shem の `11e00fd455a1f2ee310dfc1a674fb1e62484d639` と、手元の rc11 バイナリを調べた。
[ADR 0086](../adr/0086-webgl2-separation-preview-and-soft-proof.md) と [ADR 0087](../adr/0087-planar-rip-and-tiff.md) は未実装の提案として扱った。
網点の候補は CMYK の印刷条件、特色と加工版を組み合わせたジョブに絞った。
追加調査では、ISO 12647-2:2013 の公開プレビュー、米国議会図書館の TIFF/IT 解説、ICC の許容差の要約と Fogra の特性データを突き合わせた。
検索語は TIFF/IT-SD、ColorSequence、Process Tolerances、Tonwertzunahme、FOGRA51、FOGRA52 と white backing である。
実機の試し刷り、商用 RIP の認証、印刷所固有の受け入れ基準と全規格の網羅性は確認していない。

発行元のサイトで Overprint Control、HalftoneType、Supercells、Screened data image、mediaWhitePointTag、JapanColor2011Coated、SeparationSpec、Ghent PDF Output Suite と Processing Steps を検索した。
公開 PDF と提供された資料を照合し、PDF の節と表、配布 ZIP 内の手引き、固定したコミットのソースを読んだ。
提供された PDF 1.7、PLRM、ICC.1、TIFF 6.0 の四冊は取得した公開版と SHA-256 が一致した。
規格本文と外部のテストファイルはリポジトリに収録しない。

## 詳細

### 現行の描画経路で観測したこと

| 個別配布の分類 | 入力 | rc11 完了 | rc12 完了 | rc12 停止 |
| --- | ---: | ---: | ---: | ---: |
| CMYK | 27 | 0 | 17 | 10 |
| SPOT | 8 | 0 | 2 | 6 |
| ICC-CMS | 16 | 0 | 13 | 3 |
| 合計 | 51 | 0 | 32 | 19 |

[rc11 の実行記録](../audits/2026-12-13-rip/rc11.log.txt) と [rc12 の実行記録](../audits/2026-12-13-rip/rc12.log.txt) は入力ごとの終了区分の直後に標準エラー出力をそのまま収めた。
rc11 の先頭の診断は未対応の gs が 40 件、SCN が 10 件、scn の引数が 1 件だった。
rc12 では EMC と Q の入れ子の検査で計 13 件が停止した。
残りは Separation での sc が 1 件、CFF FontMatrix が 1 件、FlateDecode の DecodeParms が 1 件、Intent が 2 件、ImageName が 1 件だった。
詳細は [ファイル別記録](../audits/2026-12-13-rip/patches.tsv) に入力名、rc11 の診断、rc12 の終了区分、rc12 の先頭の診断または PPM の SHA-256 の順で記した。

[content.rs](../../src/content.rs) の 1063–1065 行と 1086–1089 行は区間の種類を共通のスタックで照合する。
PDF 1.7 の 14.6.1 はマーク付き区間とテキストの交差を例示し、PDF 2.0 の正誤表 7.8.2 は q/Q と BX/EX も列挙する [P5, P6]。
13 件の診断だけからファイルの違反や実装の誤りは断定できない。
まず GWG010 と GWG030 で対象のストリーム、宣言版、対応する開始と終了の演算子を抽出し、[ADR 0037](../adr/0037-read-marked-content-and-compatibility-sections.md) の制約と比較する必要がある。

GWG の手引きは十字の出現や参照画像との差で評価し、複数パッチの組み合わせも試すよう案内している [P2]。
配布ページの 48 件は六枚の組み合わせページに載せた数であり、今回数えた個別ファイルとは母数が違う。
GWG161 は異なるカテゴリに同じ番号があるため、分類とファイル名を保持する。
加工工程用の別配布では手引き 2 節が 39 件と記す一方、ZIP の Patches 直下に PDF が 40 件ある [P7]。
GOOD、ERROR、WARNING は加工指示の適合性に関する期待であり、版の光沢や高さの測定値には使えない。

### 組み合わせ PDF の区間交差を通過した後の診断

2026 年 12 月 13 日に、[ADR 0095](../adr/0095-read-legacy-crossed-marked-content.md) の実装 `859d6cdf65443ef6d65ac26bb97cb5295b915385` と手元の変更前のバイナリを、macOS 27.0 上で比較した。
対象は [P2] の Test Pages ZIP にある `Ghent_PDF-Output-Test-V50_ALL_X4.pdf` 一件である。
ZIP の SHA-256 は `52d271ddd97dcb5778d1da2bdb3b86a66b96083b7f57ee3fd8ed2b5e5a5d7d29`、PDF の SHA-256 は `6d9686303ea9049350bc1b3253c22a3cc8578bd7dfcc6afeaef89cbbe37d4cbe` だった。

試験した操作は `shem render --dpi 72 --format ppm "$gwg_pdf" "$output_dir"` である。
`gwg_pdf` に展開した PDF を、`output_dir` に実行ごとの空の出力先を指定した。

| バイナリ | 終了コード | 最初の診断 |
| --- | ---: | --- |
| 変更前 | 1 | ページ 1、オフセット 7768 の `EMC crosses another section` |
| 変更後 | 1 | ページ 1、オブジェクト 1542、オフセット 9652 の `unsupported CFF FontMatrix other than [0.001 0 0 0.001 0 0]` |

変更後の実行は従来の区間交差を通過し、CFF フォントの検査で停止した。
この試験で確認した範囲は解析の最初の停止位置までであり、全ページの描画と PDF/X-4 の適合性は未確認である。

### 入力の適合性と描画

| 検査対象 | 本文で確認したこと | 検査への影響 |
| --- | --- | --- |
| 対象版 | PDF/X-4 は PDF 1.6 を基にする [P3] | 1.7 の一般規則や 2.0 の正誤表を無条件に適用しない |
| 線と塗り | 同じ辞書に op がなければ OP が両方に効く [P5] | 省略、別指定、q/Q の復元を別に試す |
| OPM 1 | CMYK 出力への直接指定の DeviceCMYK では重ね刷り時のゼロ成分を保持する [P5] | 画像、シェーディング、色変換の結果に一律に広げない |
| グレー | CMYK 条件の DeviceGray は K に相当する色でも他のプロセス版を抜く [P3] | DeviceCMYK の K 単色と同じ見た目でも下の C 版を比較する |
| ICCBased | CMYK 条件で四色 ICCBased の線、塗り、文字、画像マスクを重ね刷りするとき OPM は 0 が必要である [P3] | 出力インテントと同一の四色プロファイルの禁止も独立して検査する |
| 特色 | DeviceN の各特色に Colorants の項目が要り、同名の Separation は alternateSpace と tintTransform が一致する必要がある [P3] | 圧縮と直接・間接参照の違いを除いて比較し、代表色一点の一致では通さない |
| 透明 | ページグループの CS がなければ出力インテントから合成空間を得る [P3] | 不透明な描画と透明グループで期待値を分ける [P5] |
| 網点辞書 | 一般の PDF には Type 1、5、6、10、16 がある [P5] | PDF/X-4 では 6、10、16 と HalftoneName を拒み、ExtGState の TR、HTP と Default 以外の TR2 を検出する [P3] |

PDF 1.7 の転送関数は 10.4、網点は 10.5、走査変換は 10.6、重ね刷りは 8.6.7 と 11.7.4 にある [P5]。
PDF/X-4 の読取側が HT を無視しても、ファイルの適合性を調べる段階では辞書の検査が残る。
未対応の合成を拒む実装では、全ブレンドモードを要求する 6.20 の読取側適合を宣言できない [P3]。

### 色、網点と出力機

| 事項 | 確認した事実 | 限界と判定方法 |
| --- | --- | --- |
| ICC | ICC.1:2022 は v4.4 で、A2B、wtpt、lut16Type、lutAToBType を定義する [P8] | PDF/X-4 が列挙する ICC の版を別に検査する [P3] |
| 総インキ量 | Japan Color 2011 の設計例は最大 K 約 80%、最大インク総量約 350% である [P9] | 印刷所共通の上限にはせず、発注条件と対象版を固定する |
| スクリーン | PLRM 7.4.8 の supercell は四つのセルをまとめる [P10] | shem の整数格子と同順位の処理は独自の選択で、他機と網点の位置が一致する根拠にはならない |
| TIFF 6.0 | 白黒の極性は PhotometricInterpretation で決まり、Group 4 は圧縮方式の選択肢である [P11] | 非圧縮の受け入れを機種別に確認し、16 ビット階調を Baseline の 4、8 ビットと区別する |
| TIFF/IT | SD は版別の 1 ビット、0 が背景、1 が着色、上位ビットが左である [P12] | 7.9 のファイル要件が未確認なので通常の TIFF を TIFF/IT 適合とは表示できない |
| JDF | FileSpec、RunList、ScreeningParams、SeparationSpec に個別の定義がある [P13] | 版の対応を交換する場合は受け手の実装範囲を確認する必要がある |
| 加工版 | PDF/X-4 はニスや型抜き等に Separation と DeviceN を使える [P3] | 白、箔、エンボス、厚盛りの用途と高さ換算は版名だけから決まらない |

ICC.1:2022 の序文は ICC.1:2010 と ISO 15076-1:2010 の技術的同一性に触れ、2022 年版の変更を列挙している [P8]。
この説明から別の版どうしの一致は推定できない。
Japan Color 2011 の配布元はライセンス条件を掲示しており、プロファイルの再配布や CI への同梱は今回確認していない [P9]。
Japan Color 2001 の配布条件、各印刷会社の TAC、CTP のビット極性と加工機の応答曲線は未確認である。

### TIFF/IT-SD の判定と一般の TIFF の読取検査

提供されたプレビューの 2.1〜2.6 と米国議会図書館の解説は、P2 で P1 に加えて網点済み画像 SD を扱う点で一致する [P12, S1]。
SD は二値の写真 BP、二値の線画 BL と区別される。
例えば SD の P2 の書き出しを調べる場合は `TIFF/IT-SD/P2 writer` が対象になる。
ファイル単体、読取器、書出器は別々に評価するため、一つのファイルを開けたことだけから他の二つの適合性は判定できない。

| 確認できた範囲 | 検査例 | 判断を保留する点 |
| --- | --- | --- |
| 7.1.2 のヘッダー | II と MM の両方で識別値 42、先頭 IFD の偶数オフセットを読む | shem の書出器は II に固定できるが、II だけで読取器の適合を示せない |
| 7.1.3〜5 の IFD | タグ番号順、12 バイトの各項目、値が 4 バイト以内なら直接格納、超えれば偶数オフセットの参照、末尾の次位置 0 を調べる | SD 固有のタグ、型、個数と必須値は 7.9 で照合する |
| 7.1.6 のストリップ | 単一と複数の両方で 273 と 279 の要素数を照合し、最終ストリップだけ行数が少ない例を試す | SD に許される圧縮と版の格納単位は未確認である |
| 6.4.5 の画素 | 左端だけ着色した幅 8 の行は 0x80、右端だけなら 0x01 となる | この二例から版名の表し方や行末の制約は決まらない |

公開タグ一覧に名前があるだけでは SD に必須とはいえない。
米国議会図書館の一覧は ColorSequence（34017）を BP、BL 用、ImageColorIndicator（34023）を MP、BP、BL 用と記載している [S2]。
JHOVE の公開文書が列挙する TIFF/IT の型にも SD は見当たらず、参照年も 2003 である [P17]。
したがって両資料は調べる候補を絞るために使い、SD での必須、任意、禁止の最終判断は 2004 年版 7.9 に残す。

### オフセット印刷の推奨条件と上限

ISO 12647-2:2013 の公開部分で、印刷条件を用紙、色材、スクリーン、インキセット、刷り順の組として伝えることを確認した [P16, 4.3.1]。
同節の標準条件の刷り順は K、C、M、Y である。
shem が画素を保持する C、M、Y、K の配列順から刷り順を導出すると取り違える。
白の下刷りや加工版を含むジョブでは、それらの工程順も発注先と別に確認する。

次の四つは 4.2.7 にある CMYK の網点面積率の合計に関する条件である [P16]。
推奨範囲を外れたことと上限を超えたことを別に記録し、印刷所の受け入れ条件も独立して判定する。

| 用紙 | 方式 | 推奨 | 超えてはならない値 |
| --- | --- | ---: | ---: |
| 塗工紙 | 枚葉 | 330% 未満 | 350% |
| 塗工紙 | ヒートセット輪転 | 300% 未満 | 300% |
| その他 | 枚葉 | 300% 未満 | 300% |
| その他 | ヒートセット輪転 | 270% 未満 | 270% |

例えば塗工紙の枚葉で合計 340% なら推奨範囲を外れるが、350% の上限は超えない。
発注先の上限が 320% なら同じジョブが発注条件に違反する。
Japan Color 2011 の最大インク総量だけからこの三つの判定は決まらない。

分版の 16 ビット整数値の和を S とし、上限 L に対する差を `100 × S − L × 65535` として求める。
この差が正なら上限超過、推奨が「未満」の場合は差が 0 でも推奨範囲外になる。
計算例は次のとおりで、表示用の百分率に丸めてから判定すると境界が失われる。

| L | S | 差 | 検査する境界 |
| ---: | ---: | ---: | --- |
| 300 | 196605 | 0 | 推奨範囲外、上限以内 |
| 300 | 196606 | 100 | 上限超過 |
| 350 | 229372 | −50 | 上限以内 |
| 350 | 229373 | 50 | 上限超過 |

### 網点と測色の比較条件

4.2.2〜6 の推奨では、周期網点の線数と角度、非周期網点の点径を別の量として扱う [P16]。
製版解像度の目安は少なくとも 150 階調段階を再現できることであり、スーパーセルを使う場合は単一セルの例の解像度をそのまま下限にできない。
主軸のない網点では C、M、K の公称角度差が 30°、主軸がある場合は 60° で、いずれも Y は他色の一つから 15° 離すことが推奨される。
各版の実効角、実効線数、周期、階調段階を記録し、網点形状が違う場合に同じ角度差を強制しない。

公開部分の表 1、ECI の対応表、bvdm の表 19C と Fogra の特性データを照合した [P16, P18〜P20, S3]。
TVI は印刷後に網点面積率がどれだけ増えたかを示す。
次の 50% 欄は bvdm が示す増加量であり、版ファイルのビット数に加算する補正量ではない。

| 印刷条件の例 | 周期網点の線数 | TVI 曲線 | 50% での TVI | 紙白の L*, a*, b* | M 100% の L*, a*, b* |
| --- | --- | --- | ---: | --- | --- |
| PC1、FOGRA51、塗工紙 | 60〜80 線/cm | A | 16 ポイント | 95.00, 1.50, −6.00 | 48.06, 75.29, −5.18 |
| PC5、FOGRA52、非塗工紙 | 52〜70 線/cm | C | 22 ポイント | 93.50, 2.50, −10.00 | 54.54, 60.07, −4.30 |

両データの測色条件は M1、D50、2° 視野、45°/0°、偏光フィルターなし、白の裏当てである [P18, P19]。
各ファイルの SAMPLE_ID 1 が紙白、9 が M 100% に対応する。
後者の二つの基準色の ΔE*ab は `√(6.48² + 15.22² + 0.88²)` で約 16.57 になる。
これは二つの印刷条件の基準値から求めた距離であり、shem や印刷機の誤差を測った値ではない。
実機の評価では用紙、参照データの版、測定モード、裏当て、色差式のどれかが違えば、そのまま同じ許容差で判定しない [P21]。

### 二次情報で確認した許容差の候補

ICC が ISO の許諾を得て掲載した要約は、各プロセス色のベタについて、目標からの偏差に ΔE*ab 5 以下、変動に同 4 以下を挙げる [S4]。
同じ要約で 50% の TVI の偏差と変動はそれぞれ ±4 ポイントである。
例えば目標 TVI が 16 ポイントで測定値が 20 ポイントなら偏差は +4 ポイントとなる。
単一試料からは印刷中の変動を判定できない。

この要約には版と照合すべき点がある。
ICC は表 1 を参照するが、公開された 2013 年版の表 1 は標準印刷条件の表である。
さらに要約の TVI の階級は 30% で表記が重なる。
そのため上記の数値は試験例の候補にとどめ、30% の境界、偏差と変動の比較対象、標本数、合格割合、管理用カラーバーと測定方法は完全版で照合する。
ΔE*ab の数値を別の色差式や特色、白インク、ニスの判定に流用しない。

### 比較用の実装

Ghostscript は tiffsep で版ごとのグレー画像と合成画像を、tiffsep1 で版ごとの 1 ビット画像を出す [P14]。
gxht_thresh.c で確認した処理は連続階調と閾値を使う行の処理であり、shem の格子生成式を保証しない。
MuPDF は出力先にない色材をプロセス色に写す場合と、指定されない版を保護する場合を分けている [P15]。
比較時には版名、極性、合成空間、使用したプロファイルと描画設定を合わせる必要がある。
両製品はソースを読んだ範囲であり、今回の実測に両製品の出力は含めていない。

## 再現と残る問い

Darwin arm64 で rc11 と rc12 に別々の空ディレクトリを用意し、[P2] の個別 ZIP をそれぞれ `patches` として置く。
rc12 は上記コミットで rustc 1.100.0 と `CARGO_INCREMENTAL=0 cargo build --release --locked --offline` を使い、対象の shem を PATH の先頭に置いた。
rc11 はインストール済みの実行ファイルであり、対応するコミットは未確認である。
次のコマンドは各 PDF を 72 dpi で一回ずつ処理する。
終了 0 の 32 件は一件につき PPM 一枚を確認した。

```sh
shem --version
shasum -a 256 "$(command -v shem)" patches
export LC_ALL=C
unzip -Z1 patches | grep -E '^Ghent_[^/]+/Categories/[^/]+/Patches/[^/]+[.]pdf$' | sort |
while IFS= read -r entry; do
  name=${entry##*/}
  unzip -p patches "$entry" > input.pdf || exit 1
  if shem render --dpi 72 --jobs 1 --format ppm input.pdf "out/$name" 2>"$name.log"; then
    printf 'ok %s\n' "$entry"
  else
    printf 'error %s\n' "$entry"
  fi
done > results.txt
while IFS= read -r result; do
  printf '%s\\n' "$result"
  cat "${result##*/}.log"
done < results.txt > run.log
```

| 対象 | SHA-256 |
| --- | --- |
| rc11 | 5f32266da61d93615414f886e4f3fddc02dc5c3c3ea05810c33c16f7b42f0a48 |
| rc12 | a867571a16151bcfa40b2d5d17b4aa76dfdf5dd91c061b289ef72885a41d51d5 |
| 個別 ZIP | 109625cc2f77c3fec703edd19e28b3676323526517c9f65dc9e45b752fa2fb47 |
| 加工工程 ZIP | 49a2da6c37a0f433596be826d9fe9190f69033023395589de824d89b6ed7e34b |

次の検査には、手計算できる小さな分版例、GWG の組み合わせページ、印刷所で追試できる見当と濃度のパッチが必要である。
現行の RGB 出力から消えた版を復元して期待値に使うことはできない [P1]。

### 後回しにする調査

[ロードマップ](../roadmap.md) に従い、ISO 12639:2004 と ISO 12647-2:2013 の完全版の購入は後回しにする。
前者の 7.9 に基づく TIFF/IT-SD ファイルの適合判定と、後者に基づくオフセット印刷工程の適合判定は保留する。
分版、網点、TIFF 6.0 の検査と、発注先と合意した条件での実機照合は、両規格の取得を待たずに進められる。

## 参考文献

2026 年 12 月 13 日に参照した。

### 一次資料

- [P1] shem、上記コミットの [現行仕様](../specifications.md#色)、[内容ストリーム](../../src/content.rs)、[ADR 0064](../adr/0064-graphics-state-dictionaries-and-device-parameters.md)。
- [P2] Ghent Workgroup、[Ghent PDF Output Suite 5.0](https://gwg.org/resources/ghent-pdf-output-suite/)、[個別 ZIP](https://gwg.org/wp-content/uploads/2026/05/Ghent_PDF_Output_Suite_V50_Patches-2.zip) の ReadMeFirst、Evaluation of the results と Categories。[組み合わせ ZIP](https://gwg.org/wp-content/uploads/2026/05/Ghent_PDF_Output_Suite_V50_Testpages.zip) の `Ghent_PDF-Output-Test-V50_ALL_X4.pdf`。
- [P3] ISO、[ISO 15930-7:2010](https://www.iso.org/standard/55843.html)、提供された第 2 版の 6.4.2.1、6.4.2.4、6.4.3.1〜4、6.13、6.20。
- [P4] Adobe、[Previewing output (Acrobat Pro)](https://helpx.adobe.com/acrobat/desktop/print-documents/manage-color-and-print-quality/previewing-output-acrobat-pro.html)、分版と総インキ量の説明。
- [P5] Adobe、[PDF 32000-1:2008](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf)、表 58、8.6.5.7、8.6.6、8.6.7、10.4〜10.6、表 129、11.7.4 の表 148 と 149、14.6.1。
- [P6] PDF Association、[ISO 32000-2:2020 の正誤表](https://pdf-issues.pdfa.org/32000-2-2020/clause07.html)、7.8.2。
- [P7] Ghent Workgroup、[Processing Steps Test Suite](https://gwg.org/resources/processing-steps-output-suite/)、[V1.0 配布物](https://gwg.org/wp-content/uploads/2026/09/Processing-Steps-Test-Suite-V1.0-1.zip) の手引き 2 節と Patches。
- [P8] International Color Consortium、[ICC.1:2022](https://www.color.org/specifications/ICC.1-2022-05.pdf)、序文、9.2.1〜3、9.2.36、10.10、10.12。
- [P9] 日本印刷産業機械工業会、[JC-130-1.0](https://japancolor.jp/related_files/JC_ICCprofile__Appendix.pdf) の墨版設計と [使用条件](https://japancolor.jp/icc.html)、ICC [JapanColor2011Coated](https://registry.color.org/profile-registry/JapanColor2011Coated) の Separation details。
- [P10] Adobe、[PostScript Language Reference 第 3 版](https://www.adobe.com/jp/print/postscript/pdfs/PLRM.pdf)、7.4.4、7.4.5、7.4.8。
- [P11] Aldus、[TIFF Revision 6.0](https://www.itu.int/itudoc/itu-t/com16/tiff-fx/docs/tiff6.pdf)、1992 年、3、4、11 節。
- [P12] ISO、[ISO 12639:2004](https://www.iso.org/standard/34342.html)、提供された iTeh プレビューの 6.4.5 と 7.1.6、目次の 7.9。
- [P13] CIP4、[JDF 1.8](https://www.cip4.org/print-automation/jdf?_hash=jy8ACShvAA96ryQGcMSW7F615zEXy3r_GgNxFMBL-io&ctx=a%3A1%3A%7Bs%3A2%3A%22id%22%3Bi%3A1130%3B%7D&d=attachment&f=JDF+Specification+1.8+www.pdf&file=files%2Fcip4-2022%2FDocuments%2FSpecifications%2FJDF+Specification+1.7.pdf&p=cip4%2Fdocuments%2FJDF+Specification+1.8+www.pdf)、2024 年 5 月 23 日、8.57、8.129、8.133、9.47。
- [P14] Artifex、Ghostscript `45f5dd5660d4ceabdc51171dde95daabd376e6c9`、[gdevtsep.c](https://github.com/ArtifexSoftware/ghostpdl/blob/45f5dd5660d4ceabdc51171dde95daabd376e6c9/devices/gdevtsep.c#L18-L21) の 2065、2390 行と [gxht_thresh.c](https://github.com/ArtifexSoftware/ghostpdl/blob/45f5dd5660d4ceabdc51171dde95daabd376e6c9/base/gxht_thresh.c#L77-L109)。
- [P15] Artifex、MuPDF `7f3c92087882f781e7f399e751ea44cac26704c5`、[separation.c](https://github.com/ArtifexSoftware/mupdf/blob/7f3c92087882f781e7f399e751ea44cac26704c5/source/fitz/separation.c#L230-L258) と [draw-device.c](https://github.com/ArtifexSoftware/mupdf/blob/7f3c92087882f781e7f399e751ea44cac26704c5/source/fitz/draw-device.c#L534-L730)。
- [P16] ISO、[ISO 12647-2:2013](https://www.iso.org/standard/57833.html)、公式概要と [iTeh の公開プレビュー](https://cdn.standards.iteh.ai/samples/57833/7916acb7ee6546419936f95a56cc9f36/ISO-12647-2-2013.pdf)、4.2.2〜8、4.3.1、表 1、目次 5.1〜2。
- [P17] Open Preservation Foundation、[JHOVE TIFF-hul](https://jhove.openpreservation.org/modules/tiff/)、TIFF/IT の対応型の一覧。
- [P18] Fogra、[FOGRA51](https://registry.color.org/cmyk-registry/fogra51)、2015 年 5 月、[特性データ](https://registry.color.org/cmyk-registry/chardata/FOGRA51.txt) の INSTRUMENTATION、PRINT_CONDITIONS、SAMPLE_ID 1、9。
- [P19] Fogra、[FOGRA52](https://registry.color.org/cmyk-registry/fogra52)、2015 年 5 月、[特性データ](https://registry.color.org/cmyk-registry/chardata/FOGRA52.txt) の同じ欄。
- [P20] European Color Initiative、[Offset](https://eci.org/doku.php_id%3Den_colorstandards_offset.html)、2015 年 9 月 30 日の FOGRA51、52 と印刷条件の対応。
- [P21] Fogra、[Measurement backings](https://fogra.org/en/information/work-tools/measurement-backings)、白と黒の裏当ての比較。

### 二次情報

- [S1] 米国議会図書館、[TIFF/IT for Image Technology](https://www.loc.gov/preservation/digital/formats/fdd/fdd000072.shtml)、2006 年 10 月 3 日改訂、Notes の P1 と P2 の違い。
- [S2] 米国議会図書館、[TIFF tags](https://www.loc.gov/preservation/digital/formats/content/tiff_tags.shtml)、34017、34023 の対象画像型。
- [S3] Bundesverband Druck und Medien、[MedienStandard Druck 2018](https://www.bvdm-online.de/fileadmin/user_upload/Bundesverband/Technik-Produktion/Richtlinien-Handreichungen/MedienStandard_Druck_2018.pdf#page=37)、37 ページ、表 19C。
- [S4] International Color Consortium、[Process Tolerances](https://registry.color.org/printing-conditions/process-tolerances)、Solid colours と TVI and ΔCTV Calibration の要約。

### HTTP 403 と未取得の範囲

[P3]、[P12]、[P16] の ISO 紹介ページは curl の GET で HTTP 403、ウェブ検索経由で公式概要と販売情報を確認した。
この応答は規格本文の PDF への GET の結果を示すものではない。
[P3] は提供された全 36 ページで補えた。
[P12] は提供された 15 ページが本文 9 ページの 7.1.6 で終わり、本文 42 ページからの SD ファイル要件 7.9 とその関連表は未取得である。
[P16] は公開された 12 ページで印刷条件の一部を確認したが、後半の工程管理の許容差と 5 節の測定手順は未取得である。
