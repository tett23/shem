# ADR 0106: PDF の DCTDecode で階層 JPEG の差分フレームを復元する

Status: accepted-pending

## 文脈

[ロードマップ](../roadmap.md) に JPEG の階層符号化が残っている。
静的な PDF の画像として、階層 JPEG の最終解像度の画素を復元する範囲を決める。

## 調査した事項

[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md) と [ADR 0085](0085-decode-jpeg-sof11-with-a-test-encoder.md) は、階層の SOF5〜7、13〜15を対応範囲外に置いた。
既存の [JPEG デコーダー](https://github.com/tett23/shem/blob/9e283e9c55b5170863743a4499399389f8193527/src/jpeg.rs#L1264) は DHP と EXP を読み飛ばし、対応外の SOF で停止する。
W3C が掲載する ITU-T T.81 の Annex J で、基準フレームと後続の差分フレームの復元手順を確認した。

## 実装すること

既存の `DCTDecode` に階層フレームの復元を加える。
第一段は既存の順次ハフマン DCT 復号を使える基準フレームと、差分順次ハフマンの SOF5 を含む一成分の階層画像とする。
DHP で階層全体の寸法と成分を読み、EXP が指定する軸の展開と差分の合成をデコード済みの成分ごとに行う。
展開の補間、境界処理、差分の値域は T.81 の規則を使い、実装前に同じ規則から期待値を計算した試料を作る。
最終画像の寸法と成分を PDF の画像辞書と照合し、既存のデコード上限を中間フレームにも適用する。

第一段が通った後に、同じ要領で多成分、SOF6・7、SOF13〜15を方式別の対照に広げる。
サポートを宣言する方式は、最終画素を独立に照合できたものに限る。

## 実装しないこと

階層 JPEG の書き出しは製品の対象外とする。
第一段で選ばなかった方式は対応外の診断で扱う。

## 不変条件

- I1: 階層 JPEG は最後まで復元して初めて PDF の画像として出力できる。
- I2: 階層の途中の寸法が上限または規定の展開条件を満たさなければ復号は失敗する。
- I3: 既存の非階層 JPEG は同じ画素を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 基準と SOF5 の二段を持つ試料 | 最終画素を期待値と照合 | I1 |
| 展開が DHP の寸法と矛盾する | 復号エラー | I2 |
| 既存の非階層試料 | 画素一致 | I3 |

## 受けいれ条件

- A1: 水平、垂直、両軸の展開を含む小さな試料で、独立に求めた最終画素と一致する。

## テスト設計

`adr0106_i1_i2_a1_hierarchical_jpeg_frames` で 1×1 からの展開、奇数寸法、非ゼロ差分、途中で切れたフレームを試す。
`adr0106_i3_non_hierarchical_regression` で既存の JPEG と PDF 画像の結果を照合する。

## トレードオフ

成分ごとの中間フレームを保持するため、メモリ上限と最終フレームを判定する処理が増える。
差分方式を一つずつ足すと、補間と個別の符号化処理を別々に確かめられる。

## 参考文献

- ITU-T、[T.81 の発行ページ](https://www.itu.int/rec/T-REC-T.81) と [W3C 掲載の本文](https://www.w3.org/Graphics/JPEG/itu-t81.pdf)、Annex B.2、Annex J。
- [ADR 0027](0027-images-and-figures.md)、[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)、[ADR 0085](0085-decode-jpeg-sof11-with-a-test-encoder.md)。
