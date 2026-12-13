# shem の PDF/X-4 入力検査と RIP の判定方針

## 概要

Golem の `golem-pdf ADR 0024` は、適用範囲と規範参照で結論が決まれば規格を使い、条項の矛盾または記述なしを確定した場合に限って Acrobat Pro の実測を使うと決めた。
shem の既存実装は、PDF/X-4 の部分検査、分版の可否、発注条件を同じ入力処理で調べる。
呼び出し側は同じエラー経路から三者を区別できず、成功からファイル全体の適合も判断できない。

規格による結論が確認できた主な条件は、DeviceN の特色の Colorants、同名 Separation の定義、四色 ICCBased の OPM とプロファイル同一性、Catalog の OutputIntent、ページの透明グループの既定色空間である。
Acrobat の既存試料は Colorants の対照と DeviceCMYK の塗りの OPM の回帰に使える。
既存試料だけで独立した線の OP、透明グループ、ICC、実機の加工を判定する根拠は揃っていない。

## 範囲と方法

shem の [ADR 0092](../adr/0092-verify-rip-output.md) とソースを `a9b37bea55f544c9e5b1f895e5f9385ae1917bbb` で確認した。
バイナリ試験には同じソース内容の PR #124 の先端 `6076576bf7df3f9c400f8cf88db4e0274e70f934` を使った。
Golem は参照用 worktree の `609dec44f9fcc928a44722af43372abcc02a1525` に固定した。
同コミットの `docs/golem-pdf/adr/0024-prioritize-pdf-x-4-requirements-before-acrobat.md` は `accepted-pending` で、ここでは判定方針を参照した [P1]。
2026-12-13 の照会では Golem の GitHub リポジトリから当該コミットを取得できなかった。確認に使ったローカルのリビジョンとリポジトリ内のパスを記録する。

ISO の本文は保有している ISO 15930-7:2010 第2版を PDFKit で抽出し、6.1.1、6.1.3、6.4.2、6.4.3、6.13、6.20 を読んだ [P2]。
規範参照の Adobe PDF Reference 第5版（PDF 1.6）では ExtGState、Separation、DeviceN、Overprint Control と CompatibleOverprint を照合した [P3]。
検査範囲は PDF/X-4 と shem の CMYK 製版に限った。
別規格、全条項の適合、加工の物理的な結果は今回の照合範囲外である。

Acrobat の観測は `docs/research/2026-12-13-adobe-preflight.md` を参照した [M1]。
macOS 27.0（26A428）、Acrobat Pro 26.003.22110、日本語 UI で、組み込み「PDF/X-4 への準拠を確認」を「解析」のみで使った記録である。
同じ PDF の開き直しを伴う二回分の項目別結果、検査プロファイルの書き出しやハッシュはこの記録から確認できない。
元の調査文書と試料は shem のローカル作業ツリーにあり、基準コミットには含まれない。
この調査で Acrobat を新たに実行していない。

## 詳細

| 項目 | 規格で確認したこと | shem の現状と差異 | 既存の Acrobat 記録が支える範囲 |
| --- | --- | --- | --- |
| Separation、DeviceN、Colorants | 6.4.3.4 は、DeviceN 内に含む特色ごとの Colorants と、文書内の同名 Separation の `alternateSpace` と `tintTransform` の一致を要求する。比較では圧縮と直接・間接参照の違いを無視する。DeviceN の変換との整合には勧告の記述がある [P2, P3]。 | 資源を走査し Colorants の欠落・不整合を検出する処理は `pdf` と `pdfx4` の両方で有効。分版用の名前除外、ColorSpace の解析結果と `Tint::same_plate_definition` の比較を利用する。ファイル全体の規格上の比較、特定の PDF 演算でどこまで調べられたか、比較できなかった場合の区別が報告に現れない [S1]。 | `colorants.pdf` では、両定義がない1–2ページ、片方だけの3–6ページに計6箇所の対象の指摘があり、両方を定義した7–10ページには対象の指摘がない。キー順を逆にしても同じ。出力インテント等の別項目の指摘は残る [M1]。 |
| OP、op、OPM | PDF 1.6 表4.8 は OP の線への適用、op の線以外への適用、op 省略時の OP を定める。PDF/X-4 の CMYK 条件で実効 OP または op が true の四色 ICCBased の線・塗り・文字・画像マスクは OPM 0 が必須。DeviceGray と DeviceCMYK、画像とシェーディングは区別する [P2 6.4.2.4, 6.4.3.3、P3]。 | 分版の ExtGState は OP を線と塗りに設定し、その後 op が塗りを上書きする。直接 DeviceCMYK のゼロ成分を OPM 1 で残し、標本画像にはこの処理を適用しない。PDF/X-4 の四色 ICCBased について、塗りなどの実効状態と OPM の組を入力規則として判定する経路は見当たらない [S2]。 | パッチ07–12は OP と op を同時に変えた DeviceCMYK の塗りである。Acrobat の出力プレビューで On1 のときだけシアンの下地が残り、shem の記録と整合する。独立した OP の線、四色 ICCBased、規格検査の合否を表す対照は含まれない [M1]。 |
| 透明グループとオーバープリント | 6.20 は透明を許す。ページの Group がない場合、またはページの Group に CS がない場合は出力インテントの色空間をページの合成に使う。明示 CS は6.4.3に従い、BM は PDF Reference に定義された値を使う。PDF 1.6 §7.6.3 は CompatibleOverprint を規定する [P2, P3]。 | ページ分版は CS なしまたは DeviceCMYK を扱い、ページのノックアウトを未対応とする。Form の分版は、直接合成できる非隔離・非ノックアウトの CMYK グループに限定する。ほかの妥当な色空間やグループでもこの経路が止まり得るため、分版能力の診断として扱う必要がある [S2]。 | 現行の Acrobat 対照は Group の CS・I・K とオーバープリントの組を変えていない。OPM の平面試験からグループの挙動は決まらない [M1]。 |
| ICC、OutputIntent | 6.4.2.1 は Catalog に `S=GTS_PDFX` がちょうど一件あること、出力条件識別子と埋め込みの出力機器プロファイルを要求し、`DestOutputProfileRef` を禁止する。他の S の出力インテントは共存できる。条件は Gray、RGB、CMYK の場合がある。6.4.3.3 は ICCBased の Alternate を使用せず、出力インテントと同一の四色 ICCBased を禁止する。同一性を参照または Profile ID・規定 MD5 で判定する [P2]。 | 分版用プロファイルは、明示バイト、ページのインテント、Catalog の順を選ぶ。CMYK 出力プロファイルの選択・読取はあるが、選択結果は Catalog の規格要件の合否を表さない。最小の CMYK 試料は出力条件識別子と PDF/X 宣言を欠いていても RIP に成功した。プロファイルの class を `prtr` から `mntr` に変えると RIP は失敗したが、エラーは LUT 読取の汎用診断だった。規定 MD5 による ICCBased 同一性の入力判定も確認できない [S2, M2]。 | 全13ファイルが ICC と OutputIntent を持たず、PDF/X-4 宣言もない。出力インテント欠落の指摘を確認でき、クラス・版・同一性・ページ／Catalog の優先順位の比較には使えない [M1]。 |
| 特色、白インク、ニス、箔、エンボス | 6.4.3.4 は Separation／DeviceN でプロセス色、特色、加工の情報を表せるとする。代替色が等しいことから別名の色材の同一性や用途を決めない [P2]。 | `plates.json` が PDF の SHA-256、版名、代替 CMYK、用途を指定する。高さの `maxUm` や版の TIFF 仕様は発注条件。これらの不一致、欠落、CMYK 専用の分版能力はファイルの適合と区別する [S3]。 | 13–24の White_Ink、Varnish、Foil、Emboss は同じ代替色でも別版として扱われた。画面における見え方から、白の不透明度、箔や型押しの物理的な再現、一般の入稿可否は決まらない [M1]。 |
| PDF/X-4 と RIP の入稿条件 | 6.1.3 は検査対象が印刷要素かを判断する条件を定める。6.13 は ExtGState の各制約を定め、受信側による HT の無視を許す。発注先の画質、DNP の受領、加工機の網点要求は案件の条件である [P2, P1]。 | `shem rip` は `RipMode::PdfX4` で走るが、規格の部分検査、版指示、レンダリング、TIFF の失敗を同じ `Error` で返す。`rip_input::observe` の Rendered は RGB 描画の結果。CMYK の TAC、必要版、対応する網点と証跡は独立した入稿の判定として残す [S3, M1]。 | InDesign のインキ制限表示は、同じ CMYK 上限でも数値と一致しない条件があった。Acrobat の規格検査が解像度や線幅を指摘しなかったことは、入稿先の許容値の根拠にならない [M1]。 |

## 再現と残る問い

試料の `SHA256SUMS` を `shasum -a 256 -c SHA256SUMS` で確認し、全13ファイルが一致した。
一覧ファイル自身の SHA-256 は `f88be06234737e89809f74483e3c09c966f6b29ba3288a42b7a957c7f6d46a2d`、条件表 `cases.tsv` は `2cfd2d521e6918bbbea0ae1fe91d746797a2e0d97f7ccde4f7c5ccc79138c36d`、画面標本 `acrobat.tsv` は `4630fd338f531213c1dea40ad768ab041df9bde54d8c0283819bdc4467a0f113` だった。
正順の `pages.pdf`、並べ替え版の `shuffle.pdf`、明示的な Colorants の対照 `colorants.pdf` と `complete.pdf` を、既存の対照記録と組にして使える。
再配布できる試料をソフトウェア回帰に採り入れる場合は、PDF のバイト列と条件表の識別子を固定する。
Acrobat の結果を判定規則に採り入れる場合は、規格の矛盾または記述なしの記録と、同じ試料の再解析を追加で要する。

PR #124 時点の `shem rip` に、既存試料とその SHA-256 を持つ空の版指示を渡した。
`colorants.pdf` は第1ページで Varnish の Colorants 欠落、`complete.pdf` は版指示との版名不一致、`process.pdf` は出力インテント欠落になり、いずれも終了1だった。
元の `rip_input::observe` の記録では `colorants.pdf` も10ページを描画できていた。
この組は、エラーの有無よりも判定の工程を別々に回帰試験するために使える [M1, M2]。

既存試料の入力経路は、元の調査を置いている shem のチェックアウトで次のように比較できる。
この空の版指示は、特色の版指示をわざと省いた対照である。

```sh
fixtures=docs/research/fixtures/2026-12-13-preflight
probe_dir=$(mktemp -d)
jq -n '{
  dpi: 288, box: "media",
  plates: (["C","M","Y","K"] | map({key: ., value: {kind: "gray", bits: 8}}) | from_entries),
  delivery: (["C","M","Y","K"] | map({
    key: ., value: {embeddedScreenRequired: false, compression: "none", acceptedBits: [8]}
  }) | from_entries)
}' > "$probe_dir/job.json"
for trial in colorants complete process; do
  pdf="$fixtures/$trial.pdf"
  digest=$(shasum -a 256 "$pdf" | cut -d ' ' -f 1)
  jq -n --arg hash "$digest" '{version: 1, pdfSha256: $hash, plates: []}' > "$probe_dir/$trial.json"
  shem rip "$pdf" --plates "$probe_dir/$trial.json" --job "$probe_dir/job.json" \
    --output "$probe_dir/$trial"
done
```

最小の CMYK 4版のプローブでは、同じ ICC の device class の4バイトだけを変え、PDF ごとに版指示の SHA-256 を更新した。
元の `prtr` は終了0（PDF SHA-256 `222d28cf982176e3e2a323dfd2e2445d144903328dc4fa62478c7e2709932737`）、`mntr` は終了1（`ed52d6e4cd8e140a514f5b9ebddfc31a874caf34717ffac7b7196d1059513b66`）だった。
このプローブに PDF/X-4 宣言と出力条件識別子がないため、class 以外を含む適合試験には使わない。
四色 ICCBased の違反・適用外を分ける対照、透明グループの明示 CS・省略・隔離・ノックアウトの対照、ICC の参照・ID・規定 MD5 の対照は、規格から期待値を求めた小さな試料を別に用意する [M2]。

## 参考文献

- [P1] Golem, Golem の `golem-pdf ADR 0024`、`609dec44f9fcc928a44722af43372abcc02a1525`、規則の読みと Acrobat の実測手順。
- [P2] ISO、[ISO 15930-7:2010](https://www.iso.org/standard/55843.html)、第2版、6.1.1、6.1.3、6.4.2.1–4、6.4.3.1–4、6.13、6.20。2026-12-13 に保有本文で照合。原本 SHA-256 `357830de1ee5320dfb0e7ca59a5ba68db003d056084c4c4ff578403693976123`。
- [P3] Adobe、[PDF Reference 第5版、PDF 1.6](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.6.pdf)、表4.8、§4.5.5–6、§7.6.3。2026-12-13 参照。
- [S1] shem、[入力の資源走査](https://github.com/tett23/shem/blob/a9b37bea55f544c9e5b1f895e5f9385ae1917bbb/src/rip_input/pdfx4.rs#L43)、[色材の検査](https://github.com/tett23/shem/blob/a9b37bea55f544c9e5b1f895e5f9385ae1917bbb/src/rip_input/pdfx4.rs#L187)、[色材定義の比較](https://github.com/tett23/shem/blob/a9b37bea55f544c9e5b1f895e5f9385ae1917bbb/src/color.rs#L240)。
- [S2] shem、[ExtGState](https://github.com/tett23/shem/blob/a9b37bea55f544c9e5b1f895e5f9385ae1917bbb/src/render.rs#L1079)、[出力プロファイルとページのグループ](https://github.com/tett23/shem/blob/a9b37bea55f544c9e5b1f895e5f9385ae1917bbb/src/render/separation.rs#L246)、[Form の合成](https://github.com/tett23/shem/blob/a9b37bea55f544c9e5b1f895e5f9385ae1917bbb/src/render/group.rs#L376)。
- [S3] shem、[RIP の処理順](https://github.com/tett23/shem/blob/a9b37bea55f544c9e5b1f895e5f9385ae1917bbb/src/rip/pdf.rs#L37)、[版指示の用途](https://github.com/tett23/shem/blob/a9b37bea55f544c9e5b1f895e5f9385ae1917bbb/src/rip/plates.rs#L9)。
- [M1] Adobe プリフライト実測 `docs/research/2026-12-13-adobe-preflight.md` と `docs/research/fixtures/2026-12-13-preflight/` の条件表、試料と標本。Acrobat の [プリフライト結果の説明](https://helpx.adobe.com/acrobat/desktop/print-documents/preflight-pdfs-for-print-production/viewing-preflight-results-objects-resources.html) と [出力プレビューの説明](https://helpx.adobe.com/acrobat/desktop/print-documents/manage-color-and-print-quality/previewing-output-acrobat-pro.html)。
- [M2] 2026-12-13、shem `6076576bf7df3f9c400f8cf88db4e0274e70f934`、既存試料と合成プローブへの `shem rip` の終了コード・診断。上記の再現手順。
