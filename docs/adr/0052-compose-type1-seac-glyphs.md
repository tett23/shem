# ADR 0052: Type 1 の seac で合成グリフを描く

Status: accepted-pending

## 文脈

[ADR 0051](0051-render-embedded-type1-fontfiles.md) は、単純 Type 1 の `FontFile` から個々のグリフの輪郭を描く。次は、同じフォントの基底グリフとアクセントを組み合わせる `seac` を扱う。既存のグリフ名の対応と輪郭の描画を使う。

## 調査した事項

Adobe Type 1 Font Format の 6.4 は、`seac` の引数を `asb adx ady bchar achar` とする。`bchar` と `achar` は Adobe StandardEncoding のコードで、`asb` はアクセントの左サイドベアリングの x 座標である。合成グリフの `hsbw` または `sbw` は基底グリフと同じで、`seac` でグリフを終える。Adobe の補足仕様の正誤表では、`adx` と `ady` は原点間の差から、左サイドベアリング点間の差へ訂正されている。

FreeType の Type 1 デコーダーは `bchar` と `achar` を Adobe StandardEncoding のグリフ名で解決し、部品を解決する途中の `seac` をエラーにする。

## 実装すること

`FontFile` に埋め込まれた単純 Type 1 で `seac` を扱う。二つの整数コードから Adobe StandardEncoding のグリフ名を引き、同じフォント内で基底とアクセントを選ぶ。組み立てに使う二つのコードには PDF の `Encoding` とフォント内蔵の対応を適用しない。コードが範囲外、名前が未定義、または名前に対応するグリフがなければ描画前にエラーにする。

両部品の輪郭は、グリフの原点を基準とし、それぞれのサイドベアリングを含む。`asb` をアクセントの左サイドベアリングの x 座標と照合する。基底をそのまま置き、アクセントを「基底のサイドベアリング点に `(adx, ady)` を加えた点」から「アクセントのサイドベアリング点」を引いた量だけ平行移動する。二つの輪郭を一つのグリフとして描き、字送りと `Tw` は PDF の元の文字コードで決める。

合成グリフのサイドベアリングと幅の値は基底と照合する。`seac` はパスを作っていないグリフの終端に置く。部品にある `seac` と、未対応の演算子は出力前にエラーにする。解釈した数と演算子は、合成グリフと二つの部品のサブルーチンを含めて合算し、[ADR 0051](0051-render-embedded-type1-fontfiles.md) の上限を使う。

## 実装しないこと

CFF Type 2 の `endchar` による合成、Type 1 の Flex と `OtherSubrs` のヒント置換は別の実装単位で扱う。

## 不変条件

- `I1` 部品は Adobe StandardEncoding のグリフ名で決まり、PDF のエンコーディングを変えても部品は変わらない。
- `I2` 基底とアクセントの左サイドベアリング点の差は `(adx, ady)` になる。
- `I3` 部品を描いても、合成グリフの字送りと `Tw` は PDF の元のコードで決まる。
- `I4` 不正な引数、存在しない部品、部品内の `seac`、処理の上限超過は画像出力前に検出する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| PDF の差分で `bchar` に別のグリフ名を指定 | 合成には元の StandardEncoding の名前を使う | I1 |
| 部品の左サイドベアリング点が異なる | 両点の差が指定した `(adx, ady)` になる | I2 |
| 二つの PDF コードが一つの合成グリフを指し、幅が異なる | 同じ輪郭を使い、異なる字送りにする | I3 |
| StandardEncoding の未定義コード、存在しない部品、部品内の `seac` | 描画前にエラーにする | I4 |

## 受けいれ条件

- `A1` Type 1 の合成グリフのページと Form の描画が、部品の期待座標で組み立てた輪郭の画素と一致する。
- `A2` 合成グリフを含まない Type 1、Type1C、単純 TrueType と既存 Golem fixture の出力は実装前と一致する。

## テスト設計

- `I1`、`I3` 内蔵と PDF の差分の両方で合成への文字コードを変更し、部品の選択、二つの幅、`Tw` を確かめる。
- `I2`、`A1` 非ゼロの x と y のサイドベアリング、負の `adx`、サブルーチンを使う部品を組み合わせ、明示した輪郭の期待画像と比較する。
- `I4` 0 と 255 の未定義コード、範囲外と非整数、欠落部品、`asb` と幅の不一致、部品内の `seac`、処理上限の境界を確かめる。後続ページに不正を置き、CLI の出力がないことを確認する。
- `A2` Type 1、Type1C、TrueType の画像テストを実行し、Golem fixture の描画を実装前後で比較する。

## トレードオフ

部品をフォント内のグリフ名で引くと、文字コードを差し替えた PDF でも同じ部品を選べる。フォント内蔵のエンコーディングで部品の割り当てが Adobe の想定と異なる場合にも、FreeType と同じく名前から解決する。

## 参考文献

- [Adobe Type 1 Font Format、6.4](https://adobe-type-tools.github.io/font-tech-notes/pdfs/T1_SPEC.pdf#page=56)。
- [Adobe Type 1 Font Format Supplement、6 Errata](https://adobe-type-tools.github.io/font-tech-notes/pdfs/5015.Type1_Supp.pdf#page=33)。
- [FreeType の Type 1 デコーダー](https://github.com/freetype/freetype/blob/master/src/psaux/t1decode.c#L242)。
