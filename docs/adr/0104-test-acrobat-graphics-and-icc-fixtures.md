# ADR 0104: Acrobat で OP・透明グループ・ICC を個別の試料で照合する

Status: accepted-pending

## 文脈

[ADR 0101](0101-align-pdf-x4-decisions-with-golem.md) は規格による判定を優先する。
[ADR 0102](0102-test-acrobat-colorants-fixtures.md) は実測した PDF を Colorants の CLI 回帰に使う。
OP と op、透明グループ、ICC と OutputIntent に対しても、Acrobat と shem の差を項目ごとに再現できるようにする。

## 調査した事項

[既存の調査](../research/2026-12-13-shem-pdf-x4-decision-alignment.md#詳細) の OPM 試料は DeviceCMYK の塗りで OP と op を同時に変えていた。
Colorants の対照は ICC プロファイルを持たず、透明グループの合成条件も変えていない。
shem の [グラフィックス](https://github.com/tett23/shem/blob/0faf9b32cc63ce512e01fb4d7913b957d0638137/src/rip_input/pdfx4/graphics/tests.rs#L61) と [ICC](https://github.com/tett23/shem/blob/0faf9b32cc63ce512e01fb4d7913b957d0638137/src/rip_input/pdfx4/color/tests.rs#L53) の検査候補には、規格から期待値を置いた合成試験がある。

## 実装すること

必要な宣言と一つの Catalog OutputIntent を持つ共通試料を用意し、比較する条件を一組につき一要因ずつ変える。
基準試料と変更試料はすべて SHA-256 を固定し、どの条項と規則 ID を照合するかを対応付ける。

| 対象 | 最初の対照 |
| --- | --- |
| OP、op、OPM | 四色 ICCBased と CMYK 出力条件を固定する。独立した線の OP と塗りの op に対し、重ね刷りが有効な場合の OPM 0 と 1 を比べる |
| 透明グループ | ページの色空間の省略と明示、Form の隔離と knockout を一要因ずつ変える。判定と見た目はプリフライトと出力プレビューで個別に観察する |
| ICC、OutputIntent | Catalog の有効なプロファイル、欠落、許可されないクラス、および出力プロファイルと ICCBased の同一・別プロファイルを比べる |

Acrobat Pro では [ADR 0101](0101-align-pdf-x4-decisions-with-golem.md) の環境とプロファイルの記録を使い、フィックスアップなしで開き直しを含む二回の解析を行う。
規格で決まる試料は既存の Rust 試験で規格の期待値を保ち、Acrobat との差があれば調査に記録する。
有用な違いを再現する試料は CLI の回帰に加え、CI ではバージョン管理した試料と期待値を使う。

## 実装しないこと

外部の Acrobat をランタイムや CI の依存に加える工程は対象外とする。
加工版の物理的な入稿・受領は案件ごとの証跡で確認する。

## 不変条件

- I1: 一つの比較対は調べる条件が一つであり、対象以外の入力条件と検査設定を共有する。
- I2: 規格で決まる規則の期待値は、Acrobat の観測値を変えても変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| OP だけを変えた線の対 | op、ICC、出力条件は固定 | I1 |
| 規格の期待と Acrobat が異なる対 | 規格の期待で試験し、観測差を記録 | I2 |

## 受けいれ条件

- A1: 三分野それぞれで有効な対照を実機で解析し、環境、試料、各回の結果と適用範囲を research に記録できる。

## テスト設計

A1 は同じ基準試料を対象別に観測し、有効な対照で対象の検査が働くことを確認する。
`adr0104_i1_i2_graphics_icc_contrasts` は回帰に採用する試料のハッシュと対象規則の期待値を確認する。

## トレードオフ

一要因の試料は増えるが、文書全体の合否が同じ場合でも、差が出た規則と条件を再現できる。

## 参考文献

- [PDF/X-4 入力検査と RIP の判定方針](../research/2026-12-13-shem-pdf-x4-decision-alignment.md)。
- [Acrobat Pro の Colorants 再解析](../research/2026-12-13-acrobat-pdf-x4-colorants-repeat.md)。
