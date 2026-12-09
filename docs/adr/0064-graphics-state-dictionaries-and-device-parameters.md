# ADR 0064: グラフィックス状態の辞書と、装置に依存する指定

Status: superseded [{"part":"透明の項目の暫定のエラー","by":["docs/adr/0073-transparency-groups-soft-masks-and-blend-modes.md"],"kind":"replace"}]

## 文脈

`gs` は、資源の `ExtGState` の辞書で、グラフィックス状態の項目をまとめて設定する。
Golem 以外の生成系の PDF の多くは、`gs` を書く。
shem は、`gs` を知っている演算子として読み、未対応のエラーにしている。
[ADR 0034](0034-sequence-static-pdf-rendering.md) は、`gs` の導入と線などの項目を 2e、透明の項目を 3c、印刷向けの指定（オーバープリント、転送関数、ハーフトーン、ストローク調整、スムーズネス）を 4c で、それぞれ個別の ADR で決めるとした。
4c の指定は、どれも `ExtGState` の項目なので、この ADR で 2e と一緒に決める。
透明の項目は [ADR 0073](0073-transparency-groups-soft-masks-and-blend-modes.md) で、レンダリングインテントの効き目は [ADR 0066](0066-icc-color-management-and-rendering-intents.md) で決める。

## 調査した事項

- `gs` と `ri` は、知っている演算子の一覧にあり（[src/content.rs:453](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/content.rs#L453)、[src/content.rs:471](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/content.rs#L471)）、解釈する演算子の一覧に無いので `unsupported operator gs` のエラーになる（[docs/specifications.md](../specifications.md) の「ページの内容の演算子」）。
- `i`（平坦度）は解釈し、正の値は既定値（1/16 画素）との小さいほうを曲線の分割に使う（docs/specifications.md の「パス」、[ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md)）。
- [ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md) は、`ExtGState` による平坦度の設定を実装しないとした。
- 線の幅、線端、結合、マイター、破線は、`w`、`J`、`j`、`M`、`d` で設定する（同じ節）。

## 実装すること

### `gs` と `ri`

- `gs` は、資源の `ExtGState` の辞書を名前で引き、項目を書かれた順によらず次の規則で今のグラフィックス状態に設定する。辞書が無ければ `no ExtGState <名前>` のエラーにする。
- `ri` は、名前の被演算子を取り、レンダリングインテントを設定する。値の効き目は [ADR 0066](0066-icc-color-management-and-rendering-intents.md) に従う。知らない名前は `RelativeColorimetric` として扱う（ISO 32000-2 のレンダリングインテントの既定）。

### 線とフォントの項目

| 項目 | 設定 |
| --- | --- |
| `LW` | `w` と同じ |
| `LC` | `J` と同じ |
| `LJ` | `j` と同じ |
| `ML` | `M` と同じ |
| `D` | `[配列 位相]` を `d` と同じ |
| `Font` | `[フォントの辞書への参照 大きさ]` を `Tf` と同じ（名前ではなく参照で引く） |
| `RI` | `ri` と同じ |
| `FL` | `i` と同じ |
| `Type` | 読み飛ばす |

値の型と範囲の誤りは、対応する演算子と同じエラーにする。

### 装置に依存する項目（4c）

shem の出力は 8 ビットの RGB の連続階調で、色分解をしない。
次の項目は、型だけを検査し、画素を変えない。

| 項目 | 扱い | 理由 |
| --- | --- | --- |
| `SM`（スムーズネス） | 画素を変えない | シェーディングは画素ごとに色を求める |
| `SA`（ストローク調整） | 画素を変えない | 線の覆いは、アンチエイリアスで求める |
| `OP`、`op`、`OPM`（オーバープリント） | 画素を変えない | 色分解しない出力では、オーバープリントは効かない（ISO 32000-2 8.6.7）。模擬はしない |
| `BG`、`BG2`、`UCR`、`UCR2` | 画素を変えない | RGB から CMYK へ変換するときだけ使う |
| `TR`、`TR2`（転送関数） | 画素を変えない | 装置の階調の補正で、PDF 2.0 では非推奨 |
| `HT`（ハーフトーン）、`HTO` | 画素を変えない | 連続階調で出力する |
| `UseBlackPtComp` | 名前の `/ON`、`/OFF`、`/Default` を読み、効き目は [ADR 0066](0066-icc-color-management-and-rendering-intents.md) に従う | 色の管理の指定 |

### 透明の項目

- `CA`、`ca`、`BM`、`SMask`、`AIS`、`TK` は [ADR 0073](0073-transparency-groups-soft-masks-and-blend-modes.md) で読む。
- [ADR 0073](0073-transparency-groups-soft-masks-and-blend-modes.md) を実装するまでは、既定値（`CA 1`、`ca 1`、`BM` が `/Normal` か `/Compatible` か、それを最初に持つ配列、`SMask /None`、`AIS false`、`TK true`）なら画素を変えず、ほかの値は `unsupported ExtGState <項目> <値>` のエラーにする。

### 知らない項目

- 上の表に無い項目は読み飛ばす（後の版の項目と私的な項目のため）。

## 実装しないこと

- オーバープリントの模擬、転送関数、ハーフトーン、黒の生成と下色除去の効き目。
- 透明の項目の効き目（[ADR 0073](0073-transparency-groups-soft-masks-and-blend-modes.md)）。

## 不変条件

- `I1`: `gs` で設定した状態は、同じ値を演算子で設定した状態と同じ画素を描く。
- `I2`: 装置に依存する項目だけを持つ `gs` は、画素を変えない。
- `I3`: `gs` で設定した値は、`q` と `Q` で保存と復元をする。
- `I4`: `gs` を持たない PDF の出力は、今と同じである。
- `I5`: 資源に無い名前の `gs` と、[ADR 0073](0073-transparency-groups-soft-masks-and-blend-modes.md) の前の既定でない透明の項目は、決まった文のエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `LW 3` の `gs` と `3 w` | 同じ画素 | `I1` |
| `D [[3 2] 1]` の `gs` と `[3 2] 1 d` | 同じ画素 | `I1` |
| `Font [参照 12]` の `gs` と `/F1 12 Tf` | 同じ画素 | `I1` |
| `OP true op true OPM 1` | 画素を変えない | `I2` |
| `TR /Identity HT /Default` | 画素を変えない | `I2` |
| `q /GS1 gs … Q` | `Q` の後は元の状態 | `I3` |
| `ca 0.5`（[ADR 0073](0073-transparency-groups-soft-masks-and-blend-modes.md) の前） | `unsupported ExtGState ca 0.5` | `I5` |
| `ca 1` | 画素を変えない | `I2` |
| 資源に無い名前 | `no ExtGState <名前>` | `I5` |
| `FL 0.01` の `gs` と `0.01 i` | 同じ画素 | `I1` |
| 既存の fixture | 今と同じ | `I4` |

## 受けいれ条件

- `A1`: 境界の表の行を、`gs` と演算子の二つの PDF にして描き比べるテストを置く。

## テスト設計

テストの名前は `adr0064_i1_…` の形とする。
`I4` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 境界の表の各組を描き、画素を比べる。
- `I2`: 装置に依存する項目の組み合わせの乱数で `gs` を作り、`gs` のない PDF と画素を比べる。
- `I3`: `q`、`gs`、`Q` の後の線を描き、`gs` の前と同じ幅であることを確かめる。
- `I4`: 既存のゴールデンを通す。
- `I5`: 境界の表のエラーの行の文を確かめる。

## 前の ADR の変更と仕様書の更新

- [ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md) の実装しないことの「`ExtGState` による平坦度の設定」を、この ADR で置き換える。
  採択の後に、[ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md) のステータスに記録する。
- 仕様書の「ページの内容の演算子」の解釈する演算子の一覧に `gs` と `ri` を足し、`ExtGState` の項目の扱いを書く。

## トレードオフ

- オーバープリントを模擬しないので、印刷の仕上がりを画面で確かめる用途には合わない。
  多くのビューアーの既定と同じである。
- 知らない項目を読み飛ばすので、将来の項目で見た目が変わる PDF も、エラーにならずに描く。

## 参考文献

- [ADR 0003](0003-paths-fill-stroke-and-antialiasing.md)
- [ADR 0034](0034-sequence-static-pdf-rendering.md)
- [ADR 0038](0038-draw-pdf-path-aliases-and-device-colors.md)
- ISO 32000-2:2020 8.4.5（グラフィックス状態の引数の辞書）、8.6.7（オーバープリント）
