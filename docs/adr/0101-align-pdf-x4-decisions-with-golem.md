# ADR 0101: PDF/X-4 と RIP の判定を分け、Golem と根拠の優先順位をそろえる

Status: accepted-pending

## 文脈

[ADR 0092](0092-verify-rip-output.md) は、PDF/X-4 の部分検査、RIP の処理能力、発注条件を確認する。
これらが同じエラー経路で返るため、出力まで進んだ入力がどの規格要件を満たしたか、止まった入力のどの条件が原因かを判別しにくい。
[調査で参照した Golem の判定方針](../research/2026-12-13-shem-pdf-x4-decision-alignment.md#範囲と方法)と、規格と実測の優先順位をそろえる。

## 調査した事項

[差異の調査](../research/2026-12-13-shem-pdf-x4-decision-alignment.md) で ISO 15930-7:2010 と PDF Reference 1.6 を照合した。
規格から判定できる条件には、DeviceN の Colorants、同名 Separation、四色 ICCBased と OPM、Catalog の出力インテント、ページの透明合成の既定色空間がある。
Acrobat Pro 26.003.22110 で既に測った `colorants.pdf` は、色材の定義が揃ったページだけで対象の指摘が消える対照になる。
現行の実測には、ICC と透明グループの対照や、Acrobat を再起動または試料を開き直した二回分の記録が揃っていない。

## 実装すること

### 根拠の選び方

チェックの適用条件と判定を規則ごとに決める。
先に ISO 15930-7:2010 の適用条項と指定された版の規範参照を読み、適用範囲、例外、条項間の優先関係を確認する。
PDF Reference 1.6 の一般則に PDF/X-4 固有の制限があるときは、その制限を適用する。
印刷要素にだけ適用される規則では、6.1.3 に従って対象を識別する。
印刷要素に該当するオプショナルコンテンツは、その場で非表示でも対象に含める。
この手順で結論が一つに決まれば規格を使う。

適用される規定が両立しない場合は両方の条項と衝突の条件を記す。
規範参照まで調べても記述がない場合は調べた範囲を記す。
この二つの場合に限って、同じ環境で対象の指摘が出る対照と出ない対照を、開き直しを含む二回の Acrobat 解析で確かめる。
両回で対象のエラーが再現すれば違反、対照が働き両回とも対象のエラーが出なければ、その条件を満たす。
警告は記録に残し、規格違反には数えない。
別項目での解析中断、項目の特定不能、再現不一致からは判定を作らない。

採用できる根拠がなければ判定不能とする。
入手していない規格資料、解析エラー、未対応の検査は、規格に記述がないことの根拠に使わない。
明示的な任意と適用範囲外はそれぞれ規格に従う。

### 実装を変える箇所

| 対象 | PDF/X-4 判定に使う条件 | RIP と入稿で扱う結果 |
| --- | --- | --- |
| Separation、DeviceN、Colorants | 6.4.3.4 の特色ごとの Colorants と、文書内の同名 Separation の定義を比較する。PDF のオブジェクトを参照解決・復号後に比較し、比較不能を理由とともに返す。DeviceN の代替変換との整合の勧告は規格違反に数えない。 | 版を選択できるか、代替 CMYK が合意した指定と一致するかを記録する。通常 PDF に PDF/X-4 の Colorants の要件を課すことをやめ、PDF 1.6 で当該形に適用される要件と、分版に必要な情報の欠落を個別に扱う。 |
| OP、op、OPM | PDF 1.6 の実効 OP／op と OPM を、参照された資源と q/Q を含めて追う。CMYK 出力条件で四色 ICCBased の線・塗り・文字・画像マスクに対応する実効 OP または op が true なら、6.4.3.3 に従い OPM 0 を要求する。下地の有無や図形の重なりは適用条件に含めない。Default 色空間による間接指定も解決する。 | 既存の DeviceCMYK、DeviceGray、画像、特色の版ごとの処理を対応する試料で検証する。 |
| 透明グループ | 6.20 と PDF 1.6 に従い、ページの Group またはその CS が省かれた場合は Catalog の PDF/X 出力インテントの色空間を使う。明示 CS の許容と BM の規定を判定する。 | 隔離、ノックアウト、非 CMYK、ブレンド、ソフトマスクを分版できない場合は RIP 未対応を返す。 |
| ICC、OutputIntent | 6.4.2.1 の Catalog の該当件数、識別子、埋め込み、`DestOutputProfileRef` の禁止、機器クラスと許容版を確認する。6.4.3.3 の ICCBased は Alternate で代用せず、出力プロファイルと同一の四色 ICCBased を違反とする。同一性は同じ間接参照または Profile ID で比較し、未設定またはゼロの ID は規定の MD5 を計算する。 | 対応する CMYK 出力変換や LUT の有無を調べる。ページのインテントや手で指定したプロファイルで、Catalog に対する規格判定を上書きしない。 |
| 特色と加工版 | 白インク、ニス、箔などを含む色材に 6.4.3.4 を適用する。版名、見た目、同じ代替色だけで別名版を統合しない。 | 発注の役割、エンボス、極性、高さ、TAC、網点、DNP の証跡を `plates.json`、`job.json` と検査計画で照合する。 |
| ExtGState、網点 | 6.13 による TR、TR2、HTP、HalftoneType、HalftoneName の違反を規格の理由として返す。 | 埋め込み網点を無視できるか、発注条件が要求する網点を処理できるかを別に返す。 |

### 判定と記録

規格検査と RIP が同じ規則の ID、適用条件、根拠、判定を使う。
入力を解析できる場合は、他の規則の違反があっても独立して判定できる規則の結果を残す。
`rip-check` の PDF/X-4 モードは、入力規格の判定と RIP・証跡の結果をそれぞれ報告する。
PDF/X-4 を要求する `shem rip` は、実装対象の必須規則の違反または判定不能が残る入力を処理済みとして公開しない。
通常 PDF の処理は、製版に必要な設定と対応範囲を確認する。

規則の結論を固定した台帳と、台帳が参照する測定記録を版管理する。
実測記録に OS、Acrobat のビルド番号、プロファイル名およびハッシュか変更日、解析設定、ファイルの SHA-256、対照との差、各回のページと位置、結果と重大度を記す。
再解析には組み込み「PDF/X-4 への準拠を確認」を使い、フィックスアップを実行しない。
初回の採用前にビルド間で結果が割れ、基準にするビルドを選べない場合は判定不能とする。
採用後に別ビルドで結果が変わった場合は別の記録とし、台帳を改訂するまで採用値を維持する。
規格から期待値を定めた試料では Acrobat は比較資料になる。

## 実装しないこと

対象は [ADR 0092](0092-verify-rip-output.md) の PDF/X-4 入力規則と対応する RIP 処理に限る。
集約結果は検査した範囲と併記し、ファイル全体の適合認証として公開する範囲は現行どおりとする。
通常のビルド、CI と実行時は、Acrobat、ネットワーク、Golem の実行環境を必要としない。
別規格や印刷所の受領の判定には、それぞれの根拠を使う。

## 型とデータ構造

```text
Source = Normative(edition, clause, exceptions)
       | Acrobat(ambiguity, scope, recordSha256)
       | Unresolved(reason)
PdfRuleResult = {id, location?, source, verdict}
Verdict = satisfied | violation | indeterminate | notApplicable
InputReport = {rules: List<PdfRuleResult>, coveredRules: List<RuleId>,
               aggregate: satisfied | violation | indeterminate}
ProductionReport = {ripCapability, deliveryChecks}
```

`aggregate` は対象の一件でも違反なら違反とし、該当する違反がなく判定不能が一件でもあれば判定不能とする。
判定不能の個別理由は、別の規則に違反があっても残す。
適用外の規則は合格として数えない。
適用対象の規則を一つも評価できない場合の集約は判定不能とする。
`satisfied` は `coveredRules` が示す適用対象についての結果である。

## CLI の呼び出しとヘルプ

呼び出しの引数は現行のまま使う。
`rip-check` の計画で `mode: pdfx4` を指定すると規格検査を行い、JSON の規格検査と製版の項目に結果を記録する。
通常 PDF の計画は `mode: pdf` を指定し、PDF/X-4 規則の結果は省く。
規格検査の違反または判定不能が必須検査に含まれるときは `rip-check` が終了 1 を返す。
発注条件も含むすべての必須検査が合格した場合は終了 0、引数・計画・必須入力の読み取りの誤りは終了 2 とする。

```sh
shem rip book.pdf --plates plates.json --job job.json --output plates
shem rip-check book.pdf --plates plates.json --job job.json --plan plan.json --output plates > report.json
shem rip --help
shem rip-check --help
```

既存のヘルプの引数一覧に、判定範囲を説明する次の文を加える。

```text
shem rip verifies the supported PDF/X-4 input rules before publishing TIFFs.
shem rip-check reports PDF/X-4 input results separately from RIP and delivery checks.
```

## 不変条件

- I1: 規格から決まる規則では Acrobat の結果を反転しても判定が変わらない。
- I2: 矛盾か記述なしで補う規則は、固定した実測の対象範囲内で判定し、根拠不足なら判定不能となる。
- I3: 同じ PDF で発注条件を変えたり RIP が未対応で停止したりしても、確認済み規格判定は変わらない。
- I4: 同じ PDF と同じ台帳で、Acrobat のインストール有無やビルドによらず同じ判定と理由を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 規格が許し Acrobat が拒否する | 当該規則を満たす | I1 |
| 規格の記述なし、対照はあるが再解析の結果が異なる | 判定不能 | I2 |
| 有効な透明グループを CMYK RIP が分版できない | 確認した入力規則の結果を保持し RIP 未対応を返す | I3 |
| Acrobat のない環境で固定試料を再検査 | 同じ結果と順序を返す | I4 |

## 受けいれ条件

- A1: 表の各項目に規則、根拠、試料および規格・RIP・入稿のどこで判定したかを追える。
- A2: `colorants.pdf` の1–6ページと7–10ページの規則結果を区別し、別項目の違反や分版の成否と混ぜない。
- A3: PDF/X-4 の入力規則を検査する CLI と RIP で、同じ違反と判定不能の理由を確認できる。

## テスト設計

`adr0101_i1_i2_rule_precedence` で明文と実測が逆の対照、矛盾と記述なしの固定結果、未入手、再現失敗と初回採用前のビルド差の保留を別々に試す。
`adr0101_i3_a2_colorants` で試料の SHA-256、対象ページ、RGB 描画と PDF/X-4 の各結果を照合する。
同名 Separation の直接／間接と圧縮の違い、別名だが代替色が同じ版も比較する。
`adr0101_a1_graphics_and_profiles` で OP／op の独立した線と塗り、q/Q、透明グループの各条件、四色 ICCBased の OPM と出力プロファイルの同一性を一要因ずつ変える。下地がない線の OP、非重複の塗りの op、同じ間接参照、非ゼロの Profile ID、未設定またはゼロの Profile ID を別の対照にする。

`adr0101_i4_a3_rip_and_check` では規格違反、根拠不足、適法でも RIP 未対応、案件だけ不適合をそれぞれ実行する。
規則の ID と理由が共通で、出力を公開しないべき経路では TIFF が存在しないことを確認する。
既存の Acrobat 試料は、調査記録に示す元のファイルと SHA-256 を照合して手元で再解析する。
CI には再配布できる最小の自作 PDF を置き、同じ Colorants 条件を固定した期待値で検査する。
メンテナーは Acrobat を根拠に採る規則について記録の試料を再解析し、採用範囲を照合する。

## トレードオフ

規格の判定と RIP の受け入れを別に返すと、ファイルが規則を満たす場合でも出力が止まる理由を追える。
根拠や実装が揃うまで判定不能を報告するため、判定できる条件を増やすには台帳と試料を改訂する必要がある。

## 参考文献

- [shem ADR 0092](0092-verify-rip-output.md)、[差異の調査と試料の根拠](../research/2026-12-13-shem-pdf-x4-decision-alignment.md)。
- [Golem の参照版とパス](../research/2026-12-13-shem-pdf-x4-decision-alignment.md#参考文献)。
- ISO、[ISO 15930-7:2010](https://www.iso.org/standard/55843.html)、6.1、6.4、6.13、6.20。
- Adobe、[PDF Reference 第5版、PDF 1.6](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.6.pdf)、表4.8、§4.5.5–6、§7.6.3。
