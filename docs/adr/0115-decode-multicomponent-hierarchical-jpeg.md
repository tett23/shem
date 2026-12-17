# ADR 0115: PDF の DCTDecode で多成分の階層 JPEG を復元する

Status: accepted-pending

## 文脈

[ADR 0106](0106-decode-hierarchical-jpeg.md) は、階層 JPEG の第一段として 8 ビット一成分の順次ハフマン基準フレーム（SOF0 と SOF1）と差分フレーム（SOF5）の復元を導入した。
同 ADR は第一段の後に多成分および残りの符号化方式へ広げる方針を示しており、[ロードマップ](../roadmap.md) にも多成分の階層 JPEG が残っている。
本 ADR は、既存の非階層 JPEG が扱う 3 成分と 4 成分の順次ハフマン画像と同じ枠組みで、多成分の階層 JPEG を復元する範囲と規則を決める。

## 調査した事項

[現行の階層デコーダー](../../src/jpeg/hierarchy.rs) は `Hierarchy::new` と `check_frame` で成分数 1 かつ 8 ビットのみを受け付け、それ以外を `unsupported` のエラーにしている。
`Reference` は単一成分の 16 ビット標本列だけを保持し、`finish` は成分数 1 を固定して `transform(1, adobe)` と 8 ビット標本列を返している。
一方、非階層の [画像組み立て経路](../../src/jpeg.rs) は、`upsample_row`、`transform`、色変換によって 1、3、4 成分の 8 ビット標本をインターリーブし、サブサンプリングされた成分をフル解像度へ展開している。

ITU-T T.81 の B.3 および Annex J では、DHP マーカーが最終画像の全成分の ID とサンプリング係数（$H_i, V_i$）を宣言し、後続の基準フレームと差分フレーム（SOF5）が各成分の順次復号と EXP による拡大と差分加算を進める。
差分加算は成分ごとの標本平面に対して行われ、色変換とアップサンプリングは最終解像度の全成分が揃った後に行われる。

## 実装すること

`DCTDecode` の階層 JPEG 復元を、8 ビットの 1、3、4 成分（既存の `transform` が扱う成分数）の順次ハフマン基準フレーム（SOF0 と SOF1）および差分フレーム（SOF5）に拡張する。
DHP マーカーの成分数と成分 ID、サンプリング係数を `Hierarchy` に保持し、後続フレームの成分数、成分 ID、順序を DHP と照合する。
成分ごとの `Reference`（幅、高さ、サンプリング、16 ビット符号付き差分の蓄積先となる `Vec<u16>`）を管理し、`EXP` による水平と垂直の展開と差分加算（`wrapping_add`）を成分ごとに独立して行う。
`EXP` 後の寸法検査は、各成分のサンプリングに応じた幅と高さ（`component.width`, `component.height`）に対して行う。

すべてのフレームを復号し終えた `finish` では、各成分の最終標本を `0..=255` にクランプしたうえで、既存の非階層経路と共通のアップサンプリングおよび `transform(components, adobe)`（YCbCr 変換、Adobe APP14 変換を含む）を適用して `Image` を返す。
中間フレームの合計標本数には既存のメモリ上限を適用する。

## 実装しないこと

- 階層プログレッシブ（SOF6 と SOF7）および階層ロスレスと算術符号化（SOF13〜15）。
- 8 ビット以外のサンプル精度（12 ビット等）。
- フレームごとに一部の成分だけを含む部分スキャン構成（全フレームが DHP と同じ成分集合を持つものとする）。

## 型とデータ構造

[階層デコーダー](../../src/jpeg/hierarchy.rs) の `Hierarchy` は単一成分のフィールドを成分ベクタへ改め、成分単位で参照平面を保持する。

```rust
struct ComponentHierarchy {
    id: u8,
    sampling: (usize, usize),
    reference: Option<Reference>,
}

pub(super) struct Hierarchy {
    width: u32,
    height: u32,
    components: Vec<ComponentHierarchy>,
    expansion: Option<Expansion>,
}
```

## 不変条件

- I1: 多成分の階層 JPEG は、各成分が独立に展開と差分加算を終えて全成分の最終解像度が DHP と一致したときだけ画像を返す。
- I2: DHP と成分数、成分 ID、サンプリング係数または展開後の寸法が矛盾するフレームは復号エラーになる。
- I3: 1 成分の階層 JPEG および非階層の 1、3、4 成分 JPEG は従来と同一の画素列を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 3 成分（4:4:4 および 4:2:0）の基準 SOF0 と差分 SOF5 の二段画像 | 独立計算した各成分の最終標本と色変換後の RGB 画素が一致する | I1 |
| 4 成分（CMYK / YCCK）の基準 SOF0 と差分 SOF5 の二段画像 | `APP14` 変換を含めて期待画素と一致する | I1 |
| DHP と成分数または成分 ID が異なる差分フレーム | 復号エラーを返す | I2 |
| 既存の 1 成分階層 JPEG および非階層 JPEG | 出力バイト列が変わらない | I3 |

## 受けいれ条件

- A1: 3 成分（サブサンプリングありとなし）および 4 成分の階層 JPEG 試料で、独立に計算した期待画素と一致する。

## テスト設計

- `adr0115_i1_a1_multicomponent_hierarchical_jpeg`: 3 成分 4:4:4、3 成分 4:2:0、4 成分（APP14 ありとなし）の基準と SOF5 階層試料をエンコードし、T.81 の式と `transform` から独立に求めた期待画素と一致することを確かめる。
- `adr0115_i2_multicomponent_hierarchy_errors`: DHP と成分数、ID、サンプリングが一致しないフレーム、展開後の寸法が矛盾するフレームでエラーになることを確かめる。
- `adr0115_i3_single_and_non_hierarchical_regression`: 既存の 1 成分階層 JPEG（`adr0106`）および非階層 JPEG の回帰テストがすべて通ることを確かめる。

## トレードオフ

全フレームが DHP と同じ成分集合を持つ前提に絞ることで、成分ごとの中間フレーム状態の不整合や欠損スキャンの組み合わせを単純に防げる。
一方、フレームごとに一部の成分だけを更新する特殊な階層ストリームには対応しないため、必要になった場合は後続の ADR で拡張する。

## 参考文献

- ITU-T、[T.81](https://www.itu.int/rec/T-REC-T.81)、Annex B.3 および Annex J。
- [ADR 0106](0106-decode-hierarchical-jpeg.md)。
- [ADR 0027](0027-images-and-figures.md)。
