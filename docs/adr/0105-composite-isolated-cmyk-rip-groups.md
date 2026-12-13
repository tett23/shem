# ADR 0105: RIP で隔離 CMYK 透明グループを版ごとに合成する

Status: accepted-pending

## 文脈

PDF/X-4 の透明グループ規則を満たす入力でも、別レイヤーの合成が必要な Form の分版は停止し得る。
既存の平面 CMYK 分版を拡張し、最初は Normal 合成の隔離 CMYK グループに対応する。

## 調査した事項

[ADR 0073](0073-transparency-groups-soft-masks-and-blend-modes.md) は RGB 描画の透明グループを定める。
RIP の [Form 分版](https://github.com/tett23/shem/blob/0faf9b32cc63ce512e01fb4d7913b957d0638137/src/render/group.rs#L380) は、非隔離かつ非 knockout の CMYK グループで、追加の合成を要しない場合に通る。
[ページグループの検査](https://github.com/tett23/shem/blob/0faf9b32cc63ce512e01fb4d7913b957d0638137/src/render/separation.rs#L280) は非 CMYK と knockout を RIP 未対応にする。

## 実装すること

Form が明示の DeviceCMYK、`I=true`、`K=false` を持つとき、透明な初期状態から版ごとの色材量とカバレッジを描く。
第一段は、ソフトマスクなし、合成が Normal、プロセス4版のみ、対象グループの内外で重ね刷りが無効なケースに限る。
グループ内部の描画と、親への合成を区別する。
透明な親に描く場合も、既存の固定小数点の透明合成と丸めを再利用する。
グループの外に描画が漏れないよう、Form の BBox と呼び出し元のクリップを適用する。

優先するのは版別の連続階調値である。
網点処理と TIFF 出力は既存の RIP の入口に渡し、PDF/X-4 の規格判定は既存の規則を使う。
対象外になった場合は RIP の未対応として製版を停止する。

## 実装しないこと

非 CMYK、knockout、ソフトマスク、Normal 以外のブレンド、透明グループ内外のオーバープリントと特色版は後続の対象とする。
これらに必要な追加試料は Acrobat の比較調査で記録する。

## 不変条件

- I1: グループのカバレッジが0の画素は親の各版の値を保持する。
- I2: グループを隔離し、内部の描画は親の既存の色材量に依存しない。
- I3: 対応範囲外のグループ処理では合成済みの版 TIFF を公開しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| グループの外またはカバレッジ0 | 親の画素を保持 | I1 |
| 親の色だけを変えた同一の隔離 Form | 親に合成する直前のグループ画素が一致 | I2 |
| knockout を有効にした Form | RIP 未対応で TIFF の公開なし | I3 |

## 受けいれ条件

- A1: 0、半量、全量の各版の連続階調値が手計算した Normal 合成の期待値と一致する。
- A2: 既存の対応済み試料の TIFF がバイト一致し、未対応の対照を検出する。

## テスト設計

`adr0105_i1_i2_a1_isolated_cmyk_values` で、異なる下地、半透明な図形2個の重なり、グループの境界とクリップを試す。
`adr0105_i3_a2_unsupported_groups` で、既存経路のバイト一致と対応範囲外の公開停止を確かめる。

## トレードオフ

版別の中間レイヤーにメモリが要る。
最初の対応範囲をプロセス4版と Normal に限ると、見た目が依存する色空間変換と特色の重ね刷りから独立して版値を検証できる。

## 参考文献

- [ADR 0073](0073-transparency-groups-soft-masks-and-blend-modes.md)、[ADR 0087](0087-planar-rip-and-tiff.md)、[ADR 0101](0101-align-pdf-x4-decisions-with-golem.md)。
- Adobe、[PDF Reference 1.6](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.6.pdf) の透明合成とトランスペアレンシーグループ。
