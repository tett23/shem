# Acrobat Pro での PDF/X-4 の重ね刷り・透明グループ・ICC 照合

## 概要

Acrobat Pro の PDF/X-4 プリフライトで、四色 ICCBased の線と塗り、透明グループ、Catalog の OutputIntent を切り分けた自作 PDF 5件を照合した。
各ファイルを閉じて開き直す二回目の解析でも同じ結果になった。
shem の `rip-check` は対象規則について、OPM 1 の線と塗り、出力と同一の ICC、OutputIntent の欠落とプロファイルの不正なクラスを Acrobat と同じ箇所で検出した。
明示のブレンド空間を持つ Form の隔離を外した対照では、shem が違反を報告し、Acrobat は対象の指摘を出さなかった。
Acrobat の分版プレビュー上の版値は未確認である。

## 範囲と方法

2026-12-13 に macOS 27.0（26A428）、Acrobat Pro 26.003.22110（日本語 UI）を使った。
プリフライトの「PDF 規格」ライブラリで「PDF/X-4 への準拠を確認」を選び、全ページに「解析」を実行した。
フィックスアップを実行せず、結果ツリーで検査名、重大度、ページを読んだ [P2]。
プロファイルを書き出したファイルのハッシュと変更日は今回取得していない。

[試料の SHA-256 一覧](fixtures/2026-12-13-preflight-graphics/SHA256SUMS) にある5件は、同じ PDF 1.6 宣言、XMP の PDF/X-4 宣言、文書識別情報を持つ。
Catalog の基準試料は `/S /GTS_PDFX` の OutputIntent が一つあり、`OutputConditionIdentifier` と埋め込み CMYK プロファイルを持つ。
欠落試料は Catalog の `OutputIntents` を省き、不正クラスの試料は基準の出力プロファイルのクラスを `prtr` から `mntr` に変えた。
対象以外の版、絵柄と判定条件は共通で、各ファイルのトレーラー ID は試料名から作った。

埋め込んだ出力プロファイルは Golem が構造検査用に自作した ICC v2.1 の合成 CMYK プロファイルであり、印刷機を表すプロファイルではない [P3]。
原本の SHA-256 は `8776f9b40c18292c2f33673a5c7d327f240301b6ed1e42ef4fd03a288ac39708` である。
異なるソースプロファイルの試料では、同じプロファイルの `desc` タグにある説明の先頭1バイトを変えた。
試料に含む元プロファイルとその派生は Golem と同一の [MIT ライセンス](../../LICENSE) を適用する。

## プリフライト結果

描画は全て CMYK の下地を持つ。
OP は線のオーバープリント、op は塗りのオーバープリントを表す。
6〜9ページには ICCBased 描画を置いていない。
追加の非隔離試料は11ページ試料の8ページの Form オブジェクト22で `I` だけを `true` から `false` に変えた。
`K=false` と明示された `CS=DeviceCMYK` を維持し、PDF のバイト長とオブジェクトのオフセットも同じである。

| 11ページ試料の位置 | 対照条件 | Acrobat 1回目 | Acrobat 2回目 | shem の対象規則と判定 |
| --- | --- | --- | --- | --- |
| 1 | DeviceCMYK の基準 | 指摘なし | 指摘なし | ページのブレンド空間は Catalog の CMYK |
| 2、3 | 四色 ICCBased の線。OP=true、op=false。OPM は順に0、1 | 2はなし、3は OPM のエラー | 同じ | `icc-overprint-mode` は2が成立、3が違反 |
| 4、5 | 四色 ICCBased の塗り。OP=false、op=true。OPM は順に0、1 | 4はなし、5は OPM のエラー | 同じ | `icc-overprint-mode` は4が成立、5が違反 |
| 6、7 | ページ Group の CS を省略、明示 DeviceCMYK | 指摘なし | 指摘なし | `transparency-group-color-space` は両方成立 |
| 8、9 | Form の DeviceCMYK、I=true、K を false、true | 指摘なし | 指摘なし | `transparency-group-color-space` は両 Form とも成立 |
| 10、11 | 別の四色 ICC と、Catalog の出力と同じ ICC オブジェクト | 10はなし、11は同一プロファイルのエラー | 同じ | `iccbased-output-profile-identity` は同一の11だけ違反 |
| 非隔離側の8 | Form の I=false、K=false、明示 CS | 8に追加指摘なし | 同じ | `transparency-group-color-space` が Form オブジェクト22で違反 |

| 1ページ試料 | Acrobat 1回目 | Acrobat 2回目 | shem の対象規則と判定 |
| --- | --- | --- | --- |
| `shem-catalog-present.pdf` | エラー・警告なし | エラー・警告なし | `output-profile-icc` は成立 |
| `shem-catalog-missing.pdf` | OutputIntent 欠落のエラー1件 | 同じ | `output-intents` が違反 |
| `shem-catalog-class.pdf` | 出力プロファイルが `prtr` でないエラー1件 | 同じ | `output-profile-icc` が違反 |

別の参考試料として、Golem の `p1-rgb-blend-forms-only.pdf` を同じ手順で再解析し、二回ともエラーと警告はなかった [P4]。
このファイルの SHA-256 は `7ee3292ccd4b5b83696b7b0521f85635a21a29c995fc5d8f254521760e7ded45`。
Golem の既存測定を照合する対象にとどめ、shem の回帰試料には含めていない。

## 規格と回帰試験

ISO 15930-7:2010 の6.4.2.1は、Catalog の PDF/X OutputIntent と埋め込み出力プロファイルの条件を定める。
6.4.3.3は、CMYK 出力条件でオーバープリントする四色 ICCBased の線や塗りについて OPM 0 を要求し、出力プロファイルと同一の四色 ICCBased を禁止する。
6.20では、ページ Group の CS を省略した場合に PDF/X 出力条件の色空間を用いる [P1]。
規範参照の PDF Reference 1.6 の7.3.4と表7.13では、普通の Form 透明グループは明示のブレンド空間を持つとき隔離を要する [P5]。
非隔離試料で Acrobat が報告したのは、元の試料にもあった3、5、11ページの3エラーだった。
shem はそれらに加えて8ページの Form を違反と判定した。
この差は明示 CS と隔離の組に限定し、shem の期待値には規格の規則を使う。

`rip-check` の回帰試験は5件の SHA-256 を検証してから CLI を動かし、対象規則の個別判定を確認する。
11ページ試料では違反ページに加えて、6〜9ページのページ Group または Form の PDF オブジェクト位置で、規則の成立を確認する。
shem の ICC 同一性検査は同じ参照を複数ページで使う場合に重複を除くため、別 ICC の成立は最初に使う2ページに現れる。
異なるページの報告件数を Acrobat の件数に揃える必要はない。
欠落試料ではページのブレンド空間が判定不能になるが、`output-intents` の独立の違反が残る。

## 再現と残る問い

次の手順で固定したバイト列と shem の報告を検査できる。
Acrobat の再計測は環境とプロファイルを記録し、各 PDF を開いて解析した後に閉じて開き直す。

```sh
(cd docs/research/fixtures/2026-12-13-preflight-graphics &&
    shasum -a 256 -c SHA256SUMS)
cargo test --locked --offline --test rip_check \
    adr0104_i1_i2_graphics_icc_contrasts -- --exact
```

Acrobat の「出力プレビュー」はツールを選択したところまで確認できた。
分版パネルのウィンドウを取得できず、ページごとの版値は未確認である。
この記録から、透明グループの描画、分版結果、入稿可否は判定できない。

## 参考文献

- [P1] ISO、[ISO 15930-7:2010](https://www.iso.org/standard/55843.html)、第2版、6.4.2.1、6.4.3.3、6.20。2026-12-13 に保有本文の抽出済み資料を参照。
- [P2] Adobe、[Acrobat Pro のプリフライト結果の表示](https://helpx.adobe.com/acrobat/desktop/print-documents/preflight-pdfs-for-print-production/viewing-preflight-results-objects-resources.html)。
- [P3] Golem、`609dec44f9fcc928a44722af43372abcc02a1525` の [合成 CMYK プロファイルの説明](https://github.com/tett23/golem/blob/609dec44f9fcc928a44722af43372abcc02a1525/scripts/ci/testdata/conformance/README.md)。
- [P4] Golem、同コミットの [Form のブレンド空間のプリフライト記録](https://github.com/tett23/golem/blob/609dec44f9fcc928a44722af43372abcc02a1525/docs/golem-pdf/research/acrobat-x4-probes/p1-rgb-blend-forms-only.acrobat.txt)。
- [P5] Adobe、[PDF Reference 1.6 第5版](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.6.pdf)、7.3.4、表7.13。
- [M1] [ADR 0104](../adr/0104-test-acrobat-graphics-and-icc-fixtures.md) の試料と [rip-check の回帰試験](../../tests/rip_check.rs)。
