# ADR 0087: 版別の連続階調から網点と加工用 TIFF を作る

Status: superseded [{"part":"受けいれ条件 A1 の実機照合","by":["docs/adr/0096-separate-software-acceptance-from-device-qualification.md"],"kind":"replace"},{"part":"PDF/X-4 入力と発注条件","by":["docs/adr/0139-stop-rip-on-fonts-that-are-not-embedded.md"],"kind":"supplement"},{"part":"rip のパスの縁で、被覆率で濃度を混ぜる規則","by":["docs/adr/0151-paint-rip-plates-by-pixel-centers-without-dropouts.md"],"kind":"replace"}]

## 文脈

製版には表示色へ変換する前の濃度が要る。
網点の位相がタイルの境で変わると、刷り上がりに継ぎ目が出る。

## 調査した事項

[現行仕様](../specifications.md) の出力は PNG である。
[ADR 0086](0086-webgl2-separation-preview-and-soft-proof.md) の分版は提案段階にある。
[RIP の検査に関する調査](../research/2026-12-13-rip-verification.md) で、ISO 15930-7:2010 の 6.13 がファイル内の網点辞書を Type 1 と 5 に限り、読取側に HT を無視することを認めると確認した。

## 実装すること

加工指示で `op-varnish` と `pseudo-emboss` を別々の用途として受け取る。
出力方式はそれぞれの版の指定に従い、用途名から重ね刷りや高さを推定しない。
発注先が指定した版名を PDF 名の復号後のバイト列と照合する。

### PDF/X-4 入力と発注条件

PDF/X-4 の製版経路では、分版に影響する入力の制約を [ADR 0092](0092-verify-rip-output.md) の検査と共有する。
版を出力する前に、文書全体で同名の Separation の alternateSpace と tintTransform を照合し、DeviceN の各特色の Colorants が欠けていれば止める。
プレビューで最初の定義を採用できる場合でも、矛盾する定義を製版に使わない。

網点はジョブで指定する。
PDF/X-4 では HT を網点の生成に使わず、指定があれば無視した旨を検査結果に残す。
発注で埋め込みのスクリーンを再現する必要がある場合は未対応として止める。
PDF 内の HalftoneType 6、10、16、HalftoneName、ExtGState の TR、HTP、Default 以外の TR2 は PDF/X-4 の入力違反として扱う。
ジョブで作る閾値配列は PDF に書き戻さない。

### Planar Contone

[ADR 0086](0086-webgl2-separation-preview-and-soft-proof.md) の版順、左上原点、16 ビットの平面配列を共有する。
Golem root ADR 0660 の `plates.json` と PDF の SHA-256、色材名、同名の代替色を照合する。
加工版は表を必須とし、不一致、未指定の出力方式、サイズの積の桁あふれでは一組の出力を中止する。
版名のバイト列を十六進に変えてファイル名とし、ページ番号ごとにディレクトリを分ける。

線には OP、塗りには op を使い、op 省略時に OP が指定されればその値を使う。
不透明な通常描画で抜くときは未指定版も 0 にする。
重ねるときは未指定版を保ち、指定版は置き換える。

CMYK 出力で現在色を直接 DeviceCMYK で指定して重ねるとき、OPM 1 は値 0 の成分を保つ。
線、塗り、文字と現在色を使う画像マスクをこの対象とする。
標本画像、シェーディング、DeviceGray と別の空間に置き換わった DefaultCMYK にこの規則を適用しない。
DeviceGray の黒と DeviceCMYK の K 単色は、下の CMY を抜く条件が異なる。
PDF/X-4 のページグループの CS が省略されていれば出力インテントから合成空間を決める。
OPM 0 と DeviceN の明示的な 0 はその版を消す。
None は描かず、Separation All は全版に描く。
加工領域に All が入れば発行を止める。

被覆率 a に対し `(1−a)旧値+a更新値` を最近接偶数に丸める。
透明グループは版ごとの形状と不透明度を区別し、合成に対応できない場合は対象オブジェクトを返して停止する。

### アルゴリズム（Rational Tangent 法）

各版に整数 p > 0、整数 q、正の整数 m、整数の位相 (dx,dy) を指定する。
格子ベクトルは (p,q) と (−q,p)、N = p²+q² とする。
実効角は atan2(q,p)、実効線数は dpi × m / √N とし、発注値との差を表示して承認した組だけを使う。
画素判定に角度の浮動小数点値を使わない。
ここでの順位は shem が定義するものであり、PostScript の supercell とのビット一致を前提にしない。

ページ左上からの整数画素に位相を足した座標 (x,y) から `u=(px+qy) mod N`、`v=(−qx+py) mod N` を非負剰余で求める。
格子の基本平行四辺形を半開に取り、整数点 N 個を列挙する。
`r(t)=2(mt mod N)−N` とし、`r(u)²+r(v)²`、u、v、基本領域内の y、x の昇順で 0 から順位を付ける。
逆格子座標の床を引いて得た基本領域の点で順位を引く。
濃度 c のとき順位が `roundEven(cN/65535)` 未満の点を着色する。

### TIFF の直列化

出力領域は発注時に media、crop、bleed、trim、art から一つ指定する。
[ADR 0088](0088-page-coordinate-map.md) の描画領域、回転後の左上原点、画素寸法と整数 dpi を全版でそろえる。
Classic TIFF の II、IFD 一つ、タグ番号順、非圧縮、単一ストリップ、Orientation 1、SamplesPerPixel 1、FillOrder 1 とする。
XResolution と YResolution は dpi/1、ResolutionUnit は inch とする。

CTP は 1 ビットの WhiteIsZero とし、着色を 1 として上位ビットから詰め、行末を 0 で埋める。
加工機は網点を通さず BlackIsZero の符号なし 16 ビットか `roundEven(c/257)` の 8 ビットを使う。
高さは 0 が基材、最大値が maxUm に対応する。
発注先が Group 4 圧縮を必須とする場合や指定ビット深度を扱えない場合は出力方式の不一致として止める。
この形式に TIFF/IT-SD 適合や 16 ビットの Baseline TIFF 適合の表示を付けない。

日時と機種名を入れず、IFD、外部値、画素の順に偶数境界へ 0 で詰める。
32 ビットのオフセットに収まらなければ失敗とする。

## 実装しないこと

網点の角度を自動で選ばない。
トラッピング、重ね刷りの物理シミュレーション、機種ごとの高さ補正は対象外とする。

## 型とデータ構造

入稿ジョブの各版で、網点と連続階調の出力形式を選ぶ。
発注先の条件を delivery に記録し、plates と版名の集合が異なれば拒否する。

```text
Screen = {p: PositiveInt, q: Int, m: PositiveInt, dx: Int, dy: Int}
Output = {kind: screen, cell: Screen} | {kind: gray, bits: 8 | 16}
Delivery = {embeddedScreenRequired: Bool, compression: none | group4,
            acceptedBits: List<1 | 8 | 16>}
Job = {dpi: PositiveInt, box: media | crop | bleed | trim | art,
       plates: Map<Text, Output>, delivery: Map<Text, Delivery>}
```

## 不変条件

- I1: 均一な濃度の基本領域で着色する点数は指定した順位の上限に等しい。
- I2: 同じ入力と版設定ではタイルの分け方によらず各 TIFF がバイト一致する。
- I3: PDF/X-4 の網点指定が禁止されている場合と、発注条件を満たせない場合は版を一枚も発行しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| N=5、濃度 0 と 65535 | 0 点と 5 点 | I1 |
| N=5、濃度 32768 | 3 点 | I1 |
| 幅 8 と 9 の全着色 | FF と FF80 | I2 |
| 禁止の Type 6 と発注側の有効な格子 | 入力違反で停止 | I3 |
| Group 4 必須 | 方式の不一致で停止 | I3 |
| 高さ 32768 | 8 ビットで 128 | I2 |

## 受けいれ条件

- A1: CTP と加工機の受け入れ先で極性、解像度、見当と高さの対応を確認できる。

## テスト設計

同じ代替色の OPニスと疑似エンボスで別の TIFF ができ、片方の版名が異なると一組とも出力しないことを確かめる。

`adr0087_i1_cell` は (2,1) と (4,2) で全順位と周期性を検査する。
`adr0087_i2_tiles` は版をまたぐ重ね刷りと抜きの見本を一枚と分割で比較し、独立した TIFF リーダーでタグと画素を読む。
`adr0087_i3_delivery` は禁止辞書、必須の埋め込み網点と圧縮方式の不一致で部分出力が残らないことを調べる。
A1 はメンテナーが Acrobat の出力プレビューと各版のパッチを照合し、発注先で 0、半量、全量の試し出力を測って合意した許容差と比べる。

## トレードオフ

整数格子で位相を再現できるが、線数と角度の組は離散的になる。

## 参考文献

[ISO 15930-7:2010](https://www.iso.org/standard/55843.html) の 6.4、6.13、6.20 と [TIFF 6.0](https://www.itu.int/itudoc/itu-t/com16/tiff-fx/docs/tiff6.pdf) と [ISO 32000-2](https://www.iso.org/standard/75839.html)
