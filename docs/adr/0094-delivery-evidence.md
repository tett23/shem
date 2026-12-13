# ADR 0094: 入稿案件と実機の検査記録を照合する

Status: superseded-pending [{"part":"受けいれ条件 A1 の DNP の実機証跡","by":["docs/adr/0096-separate-software-acceptance-from-device-qualification.md"],"kind":"replace"},{"part":"必須検査の区分と対象版","by":["docs/adr/0098-identify-required-delivery-check-scopes.md"],"kind":"supplement"}]

## 文脈

同じ PDF を別の用紙や加工条件で刷るとき、前回の受領記録だけで今回も合格にすると、変更した版の確認を飛ばしてしまう。
[ADR 0092](0092-verify-rip-output.md) が提案する実機検査に、案件と照合できる範囲を定める。

## 調査した事項

[DNP の入稿条件の調査](../research/2026-12-13-dnp-delivery.md) で読んだ製造仕様書は特色名を記入する形式である。
[Illustrator の比較](../research/2026-12-13-illustrator-spot-names.md) では同じ表示色の四版が別々のインキとして列挙された。
DNP 実機による試し出力と受領記録はまだ得ていない。

## 実装すること

発注先の確認を要する検査計画では、案件 ID、製版指示書の版とハッシュ、RIP の設定と承認した見本を出力前に固定する。
DNP の実機検査では版名と版数、版別濃度、見当、網点、極性の各検査と発注先の受領確認を必須にする。
網点化しない加工版など該当しない検査は、指示書で対象外とした根拠を版ごとに残す。
対象外を合格件数に足さない。

### アルゴリズム

1. [ADR 0092](0092-verify-rip-output.md) の Plan に任意の `delivery` を追加する。
   存在する場合は必須 ID が重複せず、すべて checks 内の実機検査を指すことを確認する。
   必須 ID ごとに checks の stage は press とし、受領確認は kind を visual、expected を文字列 accepted とする。
   必須区分の欠落や根拠のない除外は計画エラーとする。
2. PDF、加工指示、ジョブ、出力プロファイル、計画と版別の納品ファイルの各バイト列から SHA-256 を計算する。
   版別のキーはページ番号と PDF 名を復号したバイト列の組とする。
   ファイルの列挙順や表示用の代替色で版を対応付けない。
3. `evidence/<検査ID>.json` の対象と今回の入力を照合する。
   記録がない場合、別案件の場合、ハッシュのどれかが異なる場合はその検査を未確認とし、違う項目を示す。
   同じ案件でも承認見本や RIP 設定が変われば計画のハッシュが変わる。
4. 一致した記録について、測定値を事前指定の単位と許容差で比較する。
   値が範囲外、または発注先が拒否した場合は不一致とする。
   必要な測定条件や受領の回答が欠けていれば未確認とする。
   受領書の原本がない場合やハッシュが一致しない場合も、受領確認を未確認とする。
   全必須検査と受領確認が合格したときだけ、対象案件と条件を添えて検査済みとする。

## 実装しないこと

検査中に発注先へファイルを送信せず、受領記録を生成しない。
ハッシュの一致から判定者の身元や他案件の受け入れを保証しない。
Illustrator のスクリーンショットを実機の記録に代用しない。

## 型とデータ構造

`Digest` は [ADR 0092](0092-verify-rip-output.md) の SHA-256 とする。
次の Evidence は既存の実機記録に追加する照合欄である。

```text
DeliveryReview = {caseId: Text, revision: Text, instruction: Digest,
            ripSettings: Digest, reference: Digest, required: NonEmpty<Text>,
            exclusions: List<Exclusion>}
Exclusion = {plateHex: Text, check: Text, clause: Text}
PlateFile = {page: PositiveInt, plateHex: Text, sha256: Digest}
Evidence = {caseId: Text, checkId: Text, plan: Digest, pdf: Digest,
            plates: Digest, job: Digest, profile: Digest, files: List<PlateFile>,
            receipt: Digest?, decision: accepted | rejected | pending}
```

[ADR 0087](0087-planar-rip-and-tiff.md) の Job.delivery は版別の出力条件、Plan.delivery は案件の検査条件を表す。
`plateHex` は小文字の十六進で表し、files はページ番号、版名のバイト順に整列し、重複を拒む。
受領確認では受領書のハッシュを receipt に記録し、照合する原本を同じ記録のディレクトリの `<検査ID>.receipt` に置く。
計画には検査後に得る証跡のハッシュを入れず、報告にだけ記録する。

## 不変条件

- I1: 対象を特定する値が一つでも異なれば、その記録による合格はない。
- I2: 必須項目に未確認、不一致または未対応があれば案件は検査済みにならない。
- I3: ファイルの探索順を変えても同じ入力と証跡から作る報告はバイト一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 必須 ID が空 | 計画エラー | I2 |
| 同じ PDF で用紙を変更 | 旧ジョブの記録は未確認 | I1 |
| 同じ代替色の二版のファイルを交換 | 旧記録は未確認 | I1 |
| 一件だけ受領書が欠落 | 未確認 | I2 |
| 対象が一致し受領を拒否 | 不一致 | I2 |
| 二版の探索順を逆転 | 同じ報告 | I3 |

## 受けいれ条件

- A1: 一つの案件で、どの版と条件について誰が受領を確認したかを追跡できる。

## テスト設計

`adr0094_i1_binding` は照合欄を一つずつ変え、同じ PDF の別案件と版の交換を検出する。
`adr0094_i2_required` は全件一致から一項目ずつ欠落、拒否、未対応に変え、終了状態と理由を照合する。
`adr0094_i3_order` は二版を逆順に探索して報告をバイト比較する。
`adr0094_a1_delivery` ではメンテナーが DNP に確認を依頼した試料と返却記録を照合し、指示書、版、判定者と受領範囲をたどる。
実機記録が届くまで A1 は未確認とする。

## トレードオフ

入力が変わるたびに再照合が要る。
一方で、合成表示が同じ別版や、旧条件の受領記録を使った誤判定を防げる。

## 参考文献

- [DNP の入稿票と実機照合に必要な資料](../research/2026-12-13-dnp-delivery.md)
- [加工版と DIC・PANTONE の比較](../research/2026-12-13-illustrator-spot-names.md)
