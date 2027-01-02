# ADR 0092: RIP の入力、分版、網点、TIFF と実機の検査を分ける

Status: superseded-pending [{"part":"受けいれ条件 A3 の実機照合","by":["docs/adr/0096-separate-software-acceptance-from-device-qualification.md"],"kind":"replace"},{"part":"検査計画の tag の期待値","by":["docs/adr/0099-check-selected-plate-tiff-tags.md"],"kind":"supplement"},{"part":"PDF/X-4 入力規則の根拠と RIP・入稿条件の判定","by":["docs/adr/0101-align-pdf-x4-decisions-with-golem.md"],"kind":"replace"},{"part":"被覆率 1/2 の版を 32768 とする期待値","by":["docs/adr/0151-paint-rip-plates-by-pixel-centers-without-dropouts.md"],"kind":"replace"}]

## 文脈

製版担当者が、消えた特色、抜けなかった下色、網点の継ぎ目、反転した加工版を工程ごとに切り分けられるようにする。
画像が開けたことだけで入稿を許すと、合成後の RGB で区別できない版の欠落を見逃す。

## 調査した事項

[RIP の調査](../research/2026-12-13-rip-verification.md) で、shem rc12 が GWG の個別 PDF 51 件のうち 32 件を PPM に描画し、19 件で停止した。
[現行仕様](../specifications.md#色) の代替色による描画から、版別の濃度を取り出すことはできない。
[ADR 0086](0086-webgl2-separation-preview-and-soft-proof.md) の分版、[ADR 0087](0087-planar-rip-and-tiff.md) の製版と [ADR 0090](0090-gpu-rip-preview.md) の CLI は提案段階にある。

## 実装すること

DNP 向けの検査計画では、[入稿条件の調査](../research/2026-12-13-dnp-delivery.md) に従って、案件の指示書と実機照合を必須にする。
指示書の版とハッシュ、入力 PDF のハッシュ、RIP の製品と版、設定、見本と受領記録を対応付ける。
指定した版名、版数、極性、見当、網点と版別濃度を同じ条件で照合し、必要な許容差が不明なら未確認とする。
実機での不一致は再現試料として残し、修正後に再照合する。
合格の表示には対象案件と検査範囲を添え、別案件に引き継がない。

### 検査の単位

分版の実装前でも、現行の描画で止まる入力を分類して再実行できるようにする。
GWG の個別パッチと組み合わせページは配布物ごとに ZIP のハッシュ、相対パス、PDF のハッシュと手引きの版を固定する。
同じ番号のファイルを統合しない。
手元の資料だけを使い、欠けた資料を自動取得しない。
日常の CI は再配布できる自作の小さな入力を使い、外部資料を使う検査とは結果を分ける。

実ジョブでは PDF、plates.json、job.json、出力プロファイルと検査計画を固定する。
検査計画には納品先が指定した版の一覧、検査する箇所、総インキ量の上限と、必要な実機検査を記す。
製版前に承認した期待値を読み取り専用にし、今回の出力から期待値を更新する操作は設けない。
検査は元の PDF と納品用の版ファイルを変更しない。

### アルゴリズム（入力と版の照合）

1. PDF と版指示の対応、指定したページと領域、色材名、用途、出力条件とプロファイルを照合する。
   加工版の指示欠落、未知の版、同名異義、余分な版、maxUm の欠落を別の原因として示す。
2. PDF/X-4 の検査を要求した場合は ISO 15930-7:2010 の 6.4、6.13、6.20 のうち、以下の表に挙げた条件を調べる。
   PDF/X-1a や PDF/X-3 の GWG パッチに PDF/X-4 の条件を強制しない。
3. CPU が確定した網点化前の版を、ページ左上からの整数画素位置と版名で照合する。
   輪郭から離れた一様なパッチでは期待する 16 ビット値との完全一致を求める。
4. 網点化前の CMYK のみを合計し、上限 L パーセントに対して `100 × (C+M+Y+K) > L × 65535` を満たす画素を数える。
   表示を切った版も含め、超過画素数と最初の座標を報告する。
   発注先の上限は検査計画の tacPercent で指定し、プロファイル名から推測しない。
   オフセット印刷の条件を指定した場合は [ADR 0093](0093-offset-print-conditions.md) に従って推奨、方式別上限、発注先の上限を個別に報告する。
5. 出力先にある全 TIFF を製版側の書き出し関数と独立した読取器で復号する。
   版の欠落と余分なファイルを確認し、連続階調から求めた画素、ファイル構造と、指定されていれば承認済みハッシュを照合する。

| PDF/X-4 の対象 | 期待する条件 |
| --- | --- |
| 出力インテント | CMYK の出力条件、埋め込み出力プロファイルの機器クラスと許容版を確認する |
| ICCBased | Alternate で代用せず、四色で出力インテントと同一のプロファイルを拒む |
| 四色 ICCBased の線、塗り、文字、画像マスク | CMYK 条件で重ね刷りなら OPM は 0 とする |
| DeviceN と Separation | 特色ごとに Colorants を要求し、同名の Separation の代替空間と濃度変換を文書全体で比較する |
| ExtGState と網点 | TR、HTP、Default 以外の TR2、HalftoneName と Type 1、5 以外を拒み、Type 5 の子も調べる |
| ページグループ | CS がない場合に出力インテントの色空間を使い、未対応の合成を記録する |

ICC の同一性は同じ間接参照または同節の Profile ID の比較で判定し、ID が欠けるかゼロなら規格の計算法を使う。
成果物の固定に使う SHA-256 はこの比較と分ける。
特色の比較では参照を解決し、圧縮を解いたオブジェクトを比べる。
循環や未対応フィルタで比較できなければ未確認とする。
規格違反と、shem の出力経路が扱えない適法な入力には別の診断を返す。

### アルゴリズム（手計算できる基準）

下地を C と特色 S が全量、ほかが 0 の不透明なパッチとする。
表の 1 は 65535 を意味し、版順は C、M、Y、K、S とする。
CMYK を出力条件とし、既定色空間の置き換えを行わない。

| 上に描くもの | 設定 | 期待する版 |
| --- | --- | --- |
| DeviceCMYK の K 単色 | op false、OPM 1 | 0,0,0,1,0 |
| 同じ塗り | op true、OPM 0 | 0,0,0,1,1 |
| 同じ塗り | op true、OPM 1 | 1,0,0,1,1 |
| DeviceGray の黒または CMYK 標本画像の黒 | op true、OPM 1 | 0,0,0,1,1 |
| DeviceN で S だけを 0 に指定 | op true、OPM 1 | 1,0,0,0,0 |
| Separation None | op false | 1,0,0,0,1 |

OP だけの辞書、OP と op が逆の辞書、q/Q の前後で線と塗りを入れ替えて確かめる。
透明の検査では同じ図形を分離グループ、ノックアウトグループ、ソフトマスクに分け、合成空間と形状を固定する。
単純な通常合成では背景 0、前景 65535、被覆率 1/2 の版を最近接偶数で 32768 とする。
ほかの合成は個別に検算した期待値がない限り未確認とする。

網点では小さな格子の順位表を手で固定し、実装の順位関数を期待値の生成に使わない。
`p=2, q=1, m=1`、位相 0、y=0 の x=0〜4 は、着色する順に x=3、1、4、2、0 となる。
濃度 32768 の幅 5 の行は上位ビットから 01011 を置き、行末を埋めると 0x58 になる。
大きい格子は基本領域の着色数、濃度に対する単調性、二つの格子ベクトルによる平行移動と負の位相を調べる。
ページをまたいで位相を持ち越さない。

TIFF はバイト順、IFD の数、タグ、オフセットとストリップ長、向き、画素寸法、解像度、極性、行末の余りを検査する。
先頭の II、識別値 42、偶数位置の IFD 一つ、昇順かつ重複のないタグ、末尾の次の IFD へのオフセット 0 を照合する。
各エントリの型のバイト数と個数の積が 4 以下なら値を直接読み、超える場合は偶数位置を指すオフセットとして読む。
長さの積、終端の加算とファイル境界を参照前に調べる。
非圧縮の単一ストリップについて、StripOffsets と StripByteCounts の要素数が各一つで、長さが `ceil(幅 × ビット深度 / 8) × 高さ` バイトであることを確認する。
一般の TIFF で許される MM や複数ストリップを検出した場合は [ADR 0087](0087-planar-rip-and-tiff.md) の出力形式との不一致とする。

同じ印刷領域の全版で見当マークの座標を比べる。
高さ版は 0、中間、最大で量子化前後の値と maxUm を照合する。
復号した画素が同じでもファイルのバイト列が変わった場合は、直列化の差として区別する。

### 判定と証跡

検査項目ごとに合格、不一致、未対応、未確認を記録する。
負例では期待した拒否理由と発生箇所が一致した場合だけ合格とする。
途中で止まった場合は後続の検査を未確認にし、必要な証跡がない項目を合格に数えない。
必要な項目が空の計画、重複 ID、未知の版と範囲外の座標を受け付けない。

自動検査の報告には入力のハッシュ、検査器の版、条件、工程、ページ、版名、座標、期待値、実測値と理由を含める。
工程は入力、連続階調、網点、TIFF、外部照合、実機の順とし、その中ではページ、版順、y、x、検査 ID の順に並べる。
位置のないものを先にし、同じ項目の複数の差は件数と最初の差を残す。
UTF-8 の JSON を型の欄順に余分な空白なしで書き、末尾に LF を一つ付ける。
時刻、絶対パスと処理時間を含めない。
全版の復号画素を比較し、版の連続階調自体の正しさを検証した範囲は期待値のある座標に限る。

実機の記録には照合したジョブのハッシュ、RIP の製品と版、印刷機、用紙、インキ、測定器、単位、事前合意した許容差、測定値、判定者と日時を残す。
記録を自動検査の生成物から分け、対象ジョブと条件が一致するときだけ参照する。
必須項目がすべて合格した範囲に限って検査済みと表示する。

## 実装しないこと

ISO 12639:2004 に基づく TIFF/IT-SD ファイルの適合判定と、ISO 12647-2:2013 に基づくオフセット印刷工程の適合判定は、各規格の本文を入手してから別途扱う。
両規格の購入は本提案の受けいれ条件に含めない。
ファイル、読取器、書出器のいずれにも、通常の TIFF の構造検査から TIFF/IT-SD の適合を推定しない。

Ghostscript、MuPDF、Acrobat を通常ビルドの依存に加えない。
他製品との画面一致を合格条件にせず、GWG 認証、PDF/X-4 全体の適合、TIFF/IT 適合と印刷所一般の承認を表示しない。
検査で PDF の演算子や版の極性を自動修正しない。

## 型とデータ構造

```text
Stage = input | contone | screen | tiff | external | press
Status = pass | mismatch | unsupported | unverified
Point = {page: PositiveInt, plate: Text, x: Nat, y: Nat}
Kind = plateSet | pdfRule | tint16 | tac | dot | sample | tag | digest | visual | measure
Check = {id: Text, kind: Kind, stage: Stage, point: Point?, expected: Value}
Value = UInt | Text | Digest | Target | Observation | Reject(code: Text, location: Text)
      | Measurement(unit: Text, value: Rational, tolerance: Rational)
Plan = {version: 1, mode: pdfx4 | pdf, plates: List<Text>,
        tacPercent: UInt, offset: OffsetCondition?, delivery: DeliveryReview?, checks: NonEmpty<Check>}
Finding = {id: Text, stage: Stage, point: Point?, status: Status,
           expected: Value, actual: Value?, count: Nat, reason: Text?}
Report = {version: 1, tool: Text, inputs: SortedMap<Text, Digest>,
          plan: Plan, findings: List<Finding>, offsetResult: OffsetResult?}
```

DeliveryReview と実機記録の照合欄は [ADR 0094](0094-delivery-evidence.md) に従い、DNP 向けの実機検査には delivery を必須とする。
Target、Observation、OffsetCondition と OffsetResult は [ADR 0093](0093-offset-print-conditions.md) で定義し、offset がない計画では offsetResult を省く。
ページは 1 始まり、座標は 0 始まり、Digest は SHA-256 の小文字の十六進 64 桁とする。
上限は 0〜400 の整数とし、検査種別は kind で指定し、同じ種類の検査にも異なる ID を割り当てる。
計画に挙げた項目に加え、版の集合、入力の対応、網点化前の総インキ量と TIFF の構造は納品ジョブで常に調べる。

## CLI の呼び出しとヘルプ

```sh
shem rip-check book.pdf --plates plates.json --job job.json --plan plan.json --output plates > report.json
shem rip-check --help
```

```text
usage: shem rip-check <input.pdf> --plates <plates.json> --job <job.json>
                     --plan <plan.json> --output <existing-directory>
  --plates  Plate names, roles and PDF digest
  --job     RIP settings used to produce the plates
  --plan    Required checks and expected values
  --output  Existing TIFF directory to inspect (read only)
  Write a JSON report to stdout.
```

このコマンドは既存の出力を読み、同じ固定入力から CPU で連続階調を再計算する。
指定した外部照合と実機の証跡は計画と同じディレクトリの `evidence/<検査ID>.json` で受け取り、欠落時は未確認とする。
検査 ID は一文字以上とし、ASCII 英数字、ハイフン、下線だけを許す。
証跡はジョブと計画のハッシュで結び、報告にはそのファイルのハッシュも記す。
推奨範囲外の警告だけなら合格として扱う。
合格は終了 0、検査の不一致、未対応または未確認は終了 1、引数、計画または必須入力の読取エラーは終了 2 とし、実行できなかった理由を標準エラー出力に書く。

## 不変条件

- I1: 後続の工程に必要な入力が欠けた場合、その工程は合格にならない。
- I2: 同じ入力、計画、証跡と検査器の版では、タイルの分け方と並列度によらず報告がバイト一致する。
- I3: 一版の一画素の反転は合成画像が同じでも該当版の不一致になる。
- I4: 上限ちょうどの CMYK は超過せず、特色と加工版の表示状態は判定に影響しない。
- I5: TIFF の参照先を読み出す前に、位置と長さがファイル内に収まることを確認する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 描画が停止 | 分版以降は未確認 | I1 |
| 別ジョブの実機記録 | 実機は未確認 | I1 |
| 同じ版を一枚と複数タイルで処理 | 報告が一致 | I2 |
| 0x58 を 0x50 に変更 | x=4 の網点が不一致 | I3 |
| 幅 9、高さ 2、1 ビットで 3 バイト | 必要な 4 バイトに足りず不一致 | I5 |
| 上限 300%、CMY が全量、K が 0 と 1 | 後者だけ超過 | I4 |

## 受けいれ条件

- A1: 自作の PDF で重ね刷り、透明、網点、TIFF の異常を異なる工程として検出できる。
- A2: GWG の個別パッチと組み合わせページの結果を照合し、未実行と不一致を追跡できる。
- A3: 同一ジョブの Acrobat、商用 RIP、CTP と加工機で確認できた範囲を個別に記録できる。

## テスト設計

`adr0092_i3_spot_names` は [二つの四版試料](../research/2026-12-13-illustrator-spot-names.md) を mode = pdf、72 dpi、回転なし、左上原点で分版する。
一ページ目の x = 100、270、440、610 と y = 65、180、295 の組を全版で読む。
上、中、下の順で C は 0、65535、65535、各列に対応する特色は 65535、65535、32768 とする。
ほかの特色と M、Y、K は常に 0 とする。
列の版名は調査表から固定し、描画結果から作らない。
小文字 c の版を大文字 C に統合した出力と、白インクを紙白にした出力を不一致として検出する。
この試験は連続階調までを対象とし、PDF/X-4 適合と実機検査を未確認のまま残す。

DNP 向けの計画から受領記録を抜く場合と別の PDF の証跡を添える場合の両方で合格しないことを確かめる。

`adr0092_i1_missing` は不足した版、失効した証跡、未対応の合成、意図と異なる拒否と空計画を試す。
`adr0092_i2_order` は Linux と Windows で処理順と分割を変え、ハッシュと報告全文を比較する。
`adr0092_i3_bit` は版ごとに一画素を反転し、同じ代替色の二版の入れ替え、行末の破損と誤った IFD も試す。
`adr0092_i5_tiff` は幅 8 と 9 の二行で行末の詰め方を確かめ、奇数位置、重複タグ、切れたストリップと範囲外の参照を拒否する。
`adr0092_i4_tac` は上限の前後、非表示の K、白、ニス、箔と高さ版を組み合わせる。
`adr0092_a1_stages` は表の基準、禁止された網点辞書、同名の異なる濃度変換、8 ビットと 16 ビットの高さを試す。

A2 はメンテナーが配布物のハッシュを記録し、GWG011、020、190〜192、132 と透明グループの個別例を先に調べる。
同じ条件で六枚の組み合わせページも処理し、手引きの十字と参照画像で各パッチを判定する。
加工指示の GOOD、WARNING、ERROR は別表に記録する。

A3 はメンテナーが Acrobat で出力条件と重ね刷りのシミュレーションを固定して版を切り替え、下色と版名を確認する。
同じ PDF を印刷所の RIP に通し、版の対応、見当、網点の角度と線数を試し出力で測る。
加工機では基材と中間と最大の高さを測り、事前合意した単位と許容差に照らす。
未手配の機器は未確認として残す。

## トレードオフ

独立した期待値と再計算には手間がかかるが、入力の読み取り、合成、網点と納品形式のどこで違いが生じたかを追跡できる。
外部資料と機器を任意の検査環境に分けるため、通常の CI だけでは実機の結果は得られない。

## 参考文献

- [Illustrator の四版の比較と試料](../research/2026-12-13-illustrator-spot-names.md)
- [RIP の検査に関する調査と一次資料 P1〜P16](../research/2026-12-13-rip-verification.md)
- [ISO 15930-7:2010](https://www.iso.org/standard/55843.html) の 6.4、6.13 と 6.20。
- [PDF 32000-1:2008](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf) の 8.6.7 と 11.7.4。
