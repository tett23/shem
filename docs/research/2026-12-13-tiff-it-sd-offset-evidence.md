# TIFF/IT-SD のタグとオフセット印刷工程の証跡

2026-12-13

## 要約

ISO 12639:2004/Amd.1:2007 の表 1 の修正は、BP と SD の圧縮値に JBIG2 の `34715` を追加する。修正票の参考附属書 L.1 はこの方式をフル TIFF/IT-BP と TIFF/IT-SD に限定し、SD/P2 を適用外に挙げている。本体の SD 要件を定める 7.9 節と既知の適合試料は入手できず、SD と SD/P2 のタグ一覧や適合判定は保留する。[P1, P2]

ISO 12647-2:2013 の公開範囲から、枚葉オフセットの印刷条件 PC1、FOGRA51 の測色参照、実機で記録する項目までを対応付けた。測定手順と許容差の表は未確認で、実機の測定も行っていない。shem のファイル検査、発注先との取り決め、印刷工程の測定は、それぞれの根拠と結び付ける。[P3, P4, P5, P6]

## 調査範囲と取得条件

[shem ADR 0107](../adr/0107-scope-tiff-it-and-offset-conformance.md) のテスト設計に沿って、[shem ADR 0092](../adr/0092-verify-rip-output.md)、[shem ADR 0093](../adr/0093-offset-print-conditions.md) と [既存の RIP 調査](2026-12-13-rip-verification.md) を起点に照合した。検索語は `ISO 12639 7.9 Table 14`、`ISO 12639 Amendment 34715`、`TIFF/IT-SD sample`、`ISO 12647-2 2013 Table 7 Table 11` とした。依頼に挙がった PDF の配布先は `curl -L` で最終応答と MIME タイプを確かめた。所蔵検索と公開プレビューで両規格の完全版を確認できず、購入は行っていない。

| 文書 | 版と確認できた範囲 | 未確認 |
| --- | --- | --- |
| ISO 12639:2004 | 第2版。公開プレビューに 2.2〜2.6、5.1、6.4.5、7.1 と、7.9 の目次 [P1] | 7.9 の本文と表 14 を含む SD のタグ要件 |
| ISO 12639:2004/Amd.1:2007 | 修正票の p.1、L.1、L.2.1、L.2.3、L.2.4 の本文 [P2] | 本体 7.9 と重ねた全タグの制約 |
| ISO 12647-2:2013 | ISO 公式情報は第3版。iTeh のプレビューで 4.2、4.3.1、表 1 を確認。ANSI のプレビューでは 5.1、5.2 は目次に収録 [P3, P4] | 5.1、5.2 の測定条件の全文、表 7、表 11 の条件・許容差 |
| 調査指定の ISO 12647-2 PDF URL | HTTP 200、`Content-Type: text/html; charset=UTF-8`。規格名を表示する商品ページに転送 [S1] | PDF の実体と版。ISO の第3版本文との同一性 |

## A1 TIFF/IT-SD の規則と試料

SD は網点化した分版を扱う。ISO 12639:2004 の 6.4.5 では、版ごとに 1 ビットを使い、0 が背景、1 が着色で、バイトの上位ビットが左の画素に対応する。7.1 の TIFF 構造には、II/MM のヘッダー、識別値 42、IFD 内のタグ順序とデータへの参照がある。フル SD と SD/P2 は別のプロファイルとして扱う。P1 には SD がない。[P1, S2]

修正票 p.1 は本体 7.2.6 と表 1 を変更する。表 1 で BP/SD の圧縮値 `1, 4, 8` に `34715` を加える。参考（informative）附属書 L.1 は、その方式の対象をフル BP/SD とし、P1/P2 を適用範囲から明示的に外す。L.2.1 は `Compression`（タグ 259）の型を SHORT、値を `34715` とする。フル SD のこの方式について L.2.3 は `SamplesPerPixel` を 4、`StripOffsets` と `StripByteCounts` の要素数をそれぞれ 4 とし、ストリップごとに 1 分版のコードストリームを置く。L.2.4 はコードストリームのプロファイルを `0x00000008` とする。これらの値はフル SD の JBIG2 用で、他の圧縮方式における成分数やストリップ構造は 7.9 と関連表の照合を待つ。[P2]

| 候補規則 | 根拠と適用範囲 | 独立した対照で変える一要因 |
| --- | --- | --- |
| TIFF のヘッダー、IFD、タグ型と値の参照 | 7.1 の共通構造。必須タグ、型、個数、値域の全照合は 7.9 と表 14 が必要 [P1] | 同一試料の IFD オフセットをファイルの外にする。タグを試す場合は、対象タグの削除と型の変更を別々に行う |
| `BitsPerSample`（258）、極性、`FillOrder`（266） | 6.4.5 の画素の意味を確認済み。各タグの記載要否や既定値の扱いは未確認 [P1] | 非対称の画素列で `0x80` と `0x01` を区別する。別の対照で着色と背景を反転する |
| `Compression`（259）、`StripOffsets`（273）、`RowsPerStrip`（278）、`StripByteCounts`（279） | 修正票でフル SD の JBIG2 を確認。他方式のタグ値とストリップの対応は未確認 [P2] | 同じフル SD 試料で 1 分版分の長さだけを短くする。SD/P2 での 34715 は L.1 の範囲外の対照として分ける |
| `PhotometricInterpretation`（262）、`SamplesPerPixel`（277）、`PlanarConfiguration`（284）、成分順、解像度 | JHOVE の独立実装から候補を抽出。仕様上の必須・任意、値域、`ColorSequence`（34017）と `ImageColorIndicator`（34023）の SD への適用は根拠未確定 [P7, S3] | 成分を判別できる画素列で版順だけを交換する。タグ値、解像度、単位の変更は個別に試す |

JHOVE の公開モジュール資料は SD を列挙していないが、固定コミットの `TiffModule.java` は SD と SD/P2 の判定器を登録している。両者はソース上で ISO 12639:2003 と表示し、圧縮値として `1, 4, 8` だけを許す。JHOVE は旧版の範囲での独立した構造照合の候補になる。修正票に沿うフル SD の JBIG2 と、SD の画素列の復号には別の照合が要る。[P7]

適合試料には作成元、作成器と版、SD/SD-P2 の別、圧縮方式、SHA-256、画素寸法、版の識別、既知の色別画素列と、それらを独立に確認した記録が要る。作成元を追える適合試料を入手したら、表の規則を原本と一か所ずつ変更した対照で照合する。非対称の網点を別の読取器で復号し、タグの受理と画素の一致を個別に記録する。

### 通常 TIFF 対照の実測

既存の製版出力 `/tmp/shem-0101-catalog-qa.U3w1IC/plates/1/43.tiff` を使用した。`file "$sample"`、`sips -g format -g pixelWidth -g pixelHeight -g bitsPerSample -g samplesPerPixel "$sample"` と、独立したバイト列読取で、8 × 4 px、8 ビット、1 サンプルの通常の TIFF であることを確認した。バイト順は II、IFD はオフセット 8 に 1 個あり、15 個のタグを含む。圧縮値は 1、ストリップはオフセット 210 に 32 バイトあり、`PhotometricInterpretation=1` を記録した。`shasum -a 256 "$sample"` は `40335877baf0a603381d4ff2b70f30d07a6d89ca8e06508e095d44407d002810` だった。SD の 1 ビット条件に当てはまらない対照として扱う。

A1 は部分確認に留まる。修正票、共通構造と対照試料の設計は追跡できる。7.9 と表 14 の全タグの確認、既知の SD/SD-P2 試料の入手、独立した SD の復号は未完了である。

## A2 オフセット印刷条件と実機測定

ISO 12647-2:2013 は色分解、校正、版、OK シート、量産印刷を対象とする。4.3.1 は用紙、色材、スクリーン、インキセットと刷り順で印刷条件を伝えることを要求し、対象条件で ISO 2846-1 のインキセットと K、C、M、Y の刷り順を示す。4.2.2 は少なくとも 150 階調の再現を推奨し、4.2.3〜4.2.5 は周期網点の線数・角度と非周期網点の点径を扱う。4.2.7 の TAC は用紙と印刷方式を添えて適用する。4.2.1 注記 3 は特色の許容差をこの規格の対象外としている。[P3]

表 1 の PC1 では、PS1 のプレミアムコート紙、特性データ CD1、周期網点の 60〜80 線/cm と TVI 曲線 A を照合した。PC1 の参照例に FOGRA51 を選んだ。ICC の登録票は PS1、115 g/m²、中程度の蛍光と曲線 A を記し、参照データは D50、2° 視野、45/0、偏光フィルターなし、白裏当て、ISO 13655:2009 M1 を記す。`FOGRA51.txt` を取得した際の SHA-256 は `ad472a1c0bdafd558597ff93eeda5175805086565af814cb6346e910e2f25aa5` である。行 ID 1 の紙白は L*a*b* = (95.00, 1.50, −6.00)、行 ID 9 の M 100% は (48.06, 75.29, −5.18) だった。いずれも測定との比較に使う参照値である。[P3, P5, P6]

| 工程 | ファイルとジョブ設定から確認できること | 外部の実機記録 |
| --- | --- | --- |
| 色分解・校正 | 条件 PC1、参照データの版とハッシュ、入力・出力の識別子、網点化前の CMYK の TAC、案件で合意した上限 | 校正紙の種類、測定器の識別子と校正記録、測定モード・裏当て、参照と同じ ID のパッチごとの測定値 |
| 製版・網点 | 版の識別・極性、出力ファイルのハッシュ、設定上の版別の線数・角度と網点方式 | 出力 RIP/CTP と設定版、版の測定位置、実測した線数・角度・点径、階調の記録 |
| OK シート | 照合予定のパッチと基準値 | シートの識別子、印刷機、用紙銘柄・ロット、インキセット、刷り順、制御ストリップ、測定器・校正、測定日時、パッチ別の紙白、ベタ、TVI。基準値に対する偏差を追えるようにする |
| 量産印刷 | 予定するサンプル点、比較対象の OK シート ID | 採取したシートの識別子と採取時点、同じ条件での測定値、OK シートに対する変動。測定方法と許容差には適用する版・節・表を付す |

[shem ADR 0093](../adr/0093-offset-print-conditions.md) では、指定された TAC と版設定、提供された測定値の照合がファイル検査の範囲である。DNP メディア・アートの 320% は該当する入稿票の案件条件として記録する。入稿先の承認、RIP・CTP の出力と試し刷りの照合は [shem ADR 0094](../adr/0094-delivery-evidence.md) の証跡に結び付ける。特色や加工版の条件は案件の指示書と別々に照合する。

A2 では、PC1 から参照測色と想定する実機証跡までを追跡できた。許容差について、ICC の公開要約は典拠を ISO の表 1 と記すが、一次資料の表 1 は印刷条件の表である。別の表への読み替えや許容差の採用は保留した。箇条 5 と許容差表の完全版、対象印刷所の実機証跡が要るため、印刷工程の適合は未確認である。[P3, P4, S4]

## 参考文献

- [P1] ISO、[ISO 12639:2004 第2版の公式情報](https://www.iso.org/standard/34342.html)、[iTeh の本文プレビュー](https://cdn.standards.iteh.ai/samples/34342/cfc806bac1004e63aa44a74b0b70eba8/ISO-12639-2004.pdf)。
- [P2] ISO、[ISO 12639:2004/Amd.1:2007 の公式情報](https://www.iso.org/standard/43356.html)、[iTeh の修正票プレビュー](https://cdn.standards.iteh.ai/samples/43356/21ee25515620488db2e5403767f53e95/ISO-12639-2004-Amd-1-2007.pdf)。
- [P3] ISO、[ISO 12647-2:2013 第3版の公式情報](https://www.iso.org/standard/57833.html)、[iTeh の本文プレビュー](https://cdn.standards.iteh.ai/samples/57833/7916acb7ee6546419936f95a56cc9f36/ISO-12647-2-2013.pdf)。
- [P4] ANSI、[ISO 12647-2:2013 の公開プレビュー](https://webstore.ansi.org/preview-pages/ISO/preview_ISO%2B12647-2-2013.pdf)。
- [P5] ICC、[FOGRA51 の登録票](https://registry.color.org/cmyk-registry/fogra51)。
- [P6] Fogra・ICC、[FOGRA51 測色参照テキスト](https://registry.color.org/cmyk-registry/chardata/FOGRA51.txt)。
- [P7] Open Preservation Foundation、[JHOVE TIFF-hul モジュール資料](https://jhove.openpreservation.org/modules/tiff/)、同リポジトリのコミット `597c414a73ddde20c9c880146d4b4dc08e42640c` にある [SD と SD/P2 の登録](https://github.com/openpreserve/jhove/blob/597c414a73ddde20c9c880146d4b4dc08e42640c/jhove-modules/tiff-hul/src/main/java/edu/harvard/hul/ois/jhove/module/TiffModule.java#L793-L794)、[SD の判定](https://github.com/openpreserve/jhove/blob/597c414a73ddde20c9c880146d4b4dc08e42640c/jhove-modules/tiff-hul/src/main/java/edu/harvard/hul/ois/jhove/module/tiff/TiffProfileClassITSD.java#L24-L80)、[SD/P2 の判定](https://github.com/openpreserve/jhove/blob/597c414a73ddde20c9c880146d4b4dc08e42640c/jhove-modules/tiff-hul/src/main/java/edu/harvard/hul/ois/jhove/module/tiff/TiffProfileClassITSDP2.java#L26-L96)。
- [S1] [調査指定の ISO 12647-2 PDF の URL](https://previewnorm.com/iso/ISO%2012647-2-2013%20PDF.pdf)。[転送先の商品ページ](https://standardsiso.com/product/iso-12647-22013-pdf/)。
- [S2] 米国議会図書館、[TIFF/IT の分類](https://www.loc.gov/preservation/digital/formats/fdd/fdd000072.shtml)。
- [S3] 米国議会図書館、[TIFF タグの一覧](https://www.loc.gov/preservation/digital/formats/content/tiff_tags.shtml)。
- [S4] ICC、[印刷工程の許容差の要約](https://registry.color.org/printing-conditions/process-tolerances)。
