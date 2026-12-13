# ADR 0090: RIP の分版を GPU で表示し加工面を立体で検査する

Status: superseded-pending [{"part":"受けいれ条件 A1 の実機照合","by":["docs/adr/0096-separate-software-acceptance-from-device-qualification.md"],"kind":"replace"},{"part":"加工面プレビューで使う Aleph の表示部","by":["docs/adr/0097-share-relief-lighting-rules-with-aleph.md"],"kind":"replace"}]

## 文脈

版を切り替えるたびに PDF を解釈し直さず、加工面を傾けて白版と隆起の重なりを調べたい。

## 調査した事項

[ADR 0086](0086-webgl2-separation-preview-and-soft-proof.md) は分版の画面表示、[ADR 0087](0087-planar-rip-and-tiff.md) は製版を提案している。

## 実装すること

### 同梱する RIP と GPU の範囲

標準の shem に分版、網点化と TIFF 出力を組み込み、`shem rip` と Rust API から同じ処理を呼ぶ。
PDF、加工指示、版設定を渡し、版一覧と連続階調のタイルをページごとに取得できるようにする。
CPU が PDF の解釈と版ごとの合成を確定する。

GPU は WebGL2 の整数テクスチャにタイルを保持し、版の切り替え、LUT 評価、警告、光沢と立体の描画を並列に行う。
同じ入力で表示だけが変わる場合は変更した設定だけを転送する。
上限を超えるタイルは分割し、隣の画素を一列ずつ含めて境界の傾きを求める。
GPU が使えないときは CPU の分版、確定画像と TIFF を維持し、使えない表示機能を通知する。

### アルゴリズム（分版と立体）

CMYK、特色、白インク、ニス、厚盛 UV、擬似エンボス、箔、HeightMap を名前と用途で表示する。
単独、複数、全版を切り替え、白と透明な加工には識別用の疑似色と凡例を付ける。
総インキ量は非表示の版も含む CMYK の和とし、`Aleph ADR 0243` と同じ厳密な上限超過を重ねて示す。
値が壊れている場合は超過と別の模様で示し、製版を止める。

高さ版の各画素中心を格子の頂点とし、横と縦の間隔を `25400/dpi` µm、高さを `maxUm × c/65535` µm とする。
各四角形を左上と右下の対角線で二分して三角形を描き、深度検査を行う。
ドラッグで回転、ホイールで拡大し、正面と斜視を切り替える。
実寸比を既定とし、高さを強調した場合は倍率を常時示す。
法線、ニスの反射と照明は Aleph と同じ表示部で計算する。
高さの指定がないエンボスと箔にはマスク表示だけを使い、物理的な厚みを推定しない。

## 実装しないこと

GPU の概算から入稿物を作らず、箔と白インクの分光特性の一致を保証しない。

## 型とデータ構造

プレビュー用の頂点と入稿用の整数平面は別々に保持する。
疑似コードの `?` は省略可能な値を表す。

```text
Vertex = {xUm: Rational, yUm: Rational, heightUm: Rational}
Surface = {width: Nat, height: Nat, vertices: List<Vertex>}
Preview = {generation: Nat, visible: List<Text>, inkWarning: List<Bool>, relief: Surface?}
```

出力条件は [ADR 0087](0087-planar-rip-and-tiff.md) の Job を JSON で渡す。

## CLI の呼び出しとヘルプ

次の例で実行し、最後の行でヘルプを表示する。

```sh
shem rip book.pdf --plates plates.json --job job.json --output plates
shem rip --help
```

ヘルプの文面を示す。

```text
使い方: shem rip INPUT.pdf --plates FILE --job FILE --output DIR

  INPUT.pdf      分版する PDF
  --plates FILE  PDF と対応する版の定義
  --job FILE     出力領域、解像度と版ごとの出力条件を持つ JSON
  --output DIR   ページ別の TIFF を書き出すディレクトリ
  -h, --help  このヘルプを表示する
```

## 不変条件

- I1: 視点と版の表示を変えても製版 TIFF と確定校正 PNG は変わらない。
- I2: 同じ画素の高さと総インキ量の判定はタイル分割によらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 高さ 0 | 平面 | I2 |
| 全量 | maxUm | I2 |
| 上限ちょうど | 警告なし | I2 |
| GPU 喪失 | CPU で同じ出力 | I1 |

## 受けいれ条件

- A1: 同じページで全版の切り替えと立体の回転を行い、再解釈せずに表示を更新できる。

## テスト設計

`adr0090_a1_help` は上の実行例とヘルプを検査し、引数の不足と未知のオプションを拒むことを確かめる。

`adr0090_i1_output` は GPU の有無と操作前後のファイルを比較する。
`adr0090_i2_seam` はタイル境界を横切る斜面と閾値前後のマスクを比較する。
A1 はメンテナーが同じ端末で CPU と GPU の同じ版切り替えを繰り返し、初回転送時間、更新時間の中央値、再解釈回数を記録する。
更新が短縮した環境と短縮しなかった環境を分けて報告する。

## トレードオフ

転送済みの版を再利用できる一方、GPU メモリと初回転送の負担が増える。

## 参考文献

なし
