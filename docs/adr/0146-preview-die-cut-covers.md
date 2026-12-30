# ADR 0146: 型で抜いた後の表紙を `cover-preview` で確かめる

Status: accepted-pending

## 文脈

角を丸めた表紙、曲線で断つ表紙、窓を開けた表紙は、矩形のプレビューでは仕上がりが分からないので、絵柄のどこが切り落とされるかを入稿の前に画像で確かめたい。
Golem は、この形を `finishing.json` の版 2 に書く。
golem root ADR 0843「変形断裁と角丸と窓」が輪郭、角丸、窓を `die` に書く。
同じ版 2 には、golem root ADR 0842「製本の指示を production.json に書く」が、背幅を製本の指示から求めた表紙も書く。
しかし、今の `shem cover-preview` は版 2 を拒む。
そのため、[ADR 0112](0112-preview-golem-cover-finishing.md) の版 1 だけを読む決まりを変え、shem の対応を Golem より先に入れる。

## 調査した事項

本節の shem の事実は、main の a59c2b1 のソースで確かめた。

- `Finishing::parse` は `version` が 1 でないとエラーにし、知らないキーも拒む（[finishing.rs L51-L71](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/cli/cover_preview/finishing.rs#L51-L71)、[L304-L309](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/cli/cover_preview/finishing.rs#L304-L309)）。
- PP は、描いた後の RGB の画素に、`trimBox` の中に中心がある画素だけ表を引いて掛ける。その後にガイドを描く（[overlay.rs L14-L75](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/cli/cover_preview/overlay.rs#L14-L75)）。
- パスは 1/256 画素の整数の座標を持ち、曲線は制御点のずれが 1/16 画素以内になるまで分ける（[raster.rs L11-L21](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/raster.rs#L11-L21)）。`Path` は `PathOf<i32>` である（[raster.rs L78-L88](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/raster.rs#L78-L88)）。
- `Clip::intersect_into` はパスの被覆を画素ごとに 0 から 255 で作り、`Clip::modulate` は行ごとに被覆を書き換える（[clip.rs L71-L83](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/clip.rs#L71-L83)、[L149-L152](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/clip.rs#L149-L152)）。

版 2 の形は、2026-12-30 の golem root ADR 0842 と 0843 の文面で確かめた。
座標は PDF の既定のユーザー空間の pt で、版 1 で書ける内容は版 1 のまま書かれる。
Golem は、輪郭の外接矩形が TrimBox から 0.01 mm まで離れることを許す。
四分円を係数 0.5522847498 の三次ベジエ曲線で近似したときの半径のずれは、10001 点の標本の最大で半径の 0.0273% であり、半径 10 mm なら約 0.0027 mm になる。

## 実装すること

### 版 2 の読み取り

`Finishing::parse` は、`version` が 1 と 2 の `finishing.json` を読む。
版 2 では、版 1 との違いを次のとおりに検査する。

| 項目 | 検査 |
| --- | --- |
| `kind` | 版 1 と同じ `cover` か `jacket` |
| `binding` | 必須。`left` か `right` で、パネルの並びがこの綴じの並びと一致する |
| `spine` | `mode` に、版 1 の二つに加えて `production` を許す |
| `die` | 必須。次の節の形か `null` |

`spine.mode` が `production` のときは、`widthMm`、`productionPdfSha256`、`blockThicknessMm`、`adjustmentMm` を必須とする。
`widthMm` と `blockThicknessMm` は正の数、`adjustmentMm` は 0 と負の数を含む数とし、背幅の足し算は確かめ直さない。
`productionPdfSha256` は 64 桁の小文字の十六進とし、本文の PDF とは照合しない。

### 型の検査

`die` の六つのキーについて、shem は、描く形が決まることだけを確かめる。

- `outline`、`corners`、`windows` の少なくとも一つがあり、`outline` と `corners` は同時に非 `null` にならない。
- パスは一つの部分パスで、`["M",x,y]` で始まり、一つ以上の `["L",x,y]` か `["C",x1,y1,x2,y2,x,y]` を挟み、`["Z"]` で終わる。
- パスの線分と曲線の端点は、`trimBox` の外に 0.02 mm を超えて出ない。制御点は外にあってもよい。Golem は 0.01 mm までのずれを通した後で座標を pt の小数 4 桁に丸めるので、同じ 0.01 mm では、丸めの分だけ Golem の通した輪郭を拒みうる。
- `corners` の `radiusMm` は正の数で、`at` は一つ以上の角を `topLeft`、`topRight`、`bottomRight`、`bottomLeft` の順に重複なく並べる。
- 隣り合う二つの角を丸めるとき、半径の和がその辺の長さを超えない。一つだけのときも、半径が両側の辺の長さを超えない。
- `jacket` の `corners` と、どちらの種類の `plate` も `null` とする。`golem cover` は、どちらも書かない。
- `pdf` と `pdfSha256` は、ともに `null` か、ともに文字列とする。

輪郭の自己交差、輪郭の外接矩形と `trimBox` の一致、窓と輪郭の位置は、golem root ADR 0843 が出力の前に調べるので、shem では調べない。
異常は、版 1 と同じく `finishing.json: <項目パス>: <理由>` の表示と終了値 1 で報告する。

### アルゴリズム（残る範囲の被覆）

型を掛けた画像は、残る範囲の被覆を画素ごとに求め、背景色と合成して作り、座標と被覆には固定小数点と整数だけを使う。

1. 輪郭のパスは、`outline` があればそれを、`corners` があれば角を丸めた矩形を、どちらも無ければ `trimBox` の矩形を使う。
2. 角の丸みは、係数 0.5522847498 の三次ベジエ曲線一つで描く。半径は `radiusMm × 72 / 25.4` pt とし、角の名前は、回転を掛ける前の PDF の座標で上下左右を読む。
3. 端点と制御点を `pdf_to_pixel` で画素の座標に写し、1/256 画素に丸める。`i32` に入らない座標はエラーにする。直線に分けた後、`signed_area` が負のパスは点の順を逆にし、書かれた向きが結果に影響しないようにする。
4. 輪郭の `Clip` を、非ゼロの規則で作る。これを残る範囲の被覆 `k` の初期値とする。
5. 窓ごとに `Clip` を作り、`Clip::modulate` で `k` を `mul_alpha(k, 255 − 窓の被覆)` に置き換える。輪郭の被覆に掛けるだけなので、窓が輪郭の外にはみ出しても絵柄は出ない。

### 画像の合成

合成の順は、描画、PP、型、ガイドとする。
型では、画素の各成分を `composite(背景, 255 − k, 画素)` に置き換える。
背景には PP が掛からないので、PP の見え方は残った範囲だけに出る。

型を掛けるのは、`--box trim` のときだけとする。
`--box bleed` は、塗り足しが輪郭の外まで続くことを確かめる表示なので、絵柄を切り落とさない。
背景の既定は白とし、白い紙の縁を見分けられるように、`--die-background` で PNG の RGB の値を指定できる。

### ガイド

`--guides` では、`outline` か `corners` があるとき、`trimBox` の矩形の断裁線の代わりに輪郭を描く。
窓があれば、窓の縁も描く。
線は断裁線と同じ色の幅 1 画素で、`--box bleed` でも描き、背と袖の折り線は変えない。
`--die off` は型の合成とガイドの両方を止め、断裁線を版 1 と同じ矩形に戻す。

## 実装しないこと

- 背の無い表 1 と表 4 の板（`kind` の `board`）は読まず、今と同じ `kind: expected cover or jacket` のエラーにする。golem root ADR 0844「コデックス装」は採択されていないので、採択するときに別の ADR で足す。
- `production.json` の `die`（本文の変形断裁）は、このコマンドでは読まない。本文の全ページを型で抜いた画像は、必要になったら別の ADR で決める。
- 3D の製本プレビュー（[ADR 0111](0111-preview-book-spine-and-gutter.md)）の表紙は、型で抜かない。
- 窓の向こうに見える本文、切り口の紙の厚み、断裁のずれは描かない。型の線の PDF も開かない。

## 型とデータ構造

```text
Die = {outline: PathData | null, windows: List<PathData>,
       corners: {radiusMm: Number, at: List<Corner>} | null,
       plate: Text | null, pdf: Text | null, pdfSha256: LowercaseHex64 | null}
```

## CLI の呼び出しとヘルプ

実行例は `shem cover-preview --finishing finishing.json --pp --die-background D0D0D0 cover.pdf cover.png` である。
`shem cover-preview --help` は次を表示する（変えない行は省く）。

```text
usage: shem cover-preview --finishing <finishing.json> [--box trim|bleed]
                          [--dpi <N>] [--guides] [--pp] [--die on|off]
                          [--die-background <RRGGBB>] [--profile [text|json]]
                          [--profile-detail] <input.pdf> <output.png>

  --die on|off      型の輪郭の外と窓を背景色で塗る（既定 on、--box trim のときだけ）
  --die-background RRGGBB  型で抜いた所の色（既定 FFFFFF）
```

`--die` の値が `on` と `off` 以外のとき、`--die-background` が六桁の十六進でないとき、同じオプションが二度あるときは、使い方の誤りとして終了値 64 を返す。
`shem help cover-preview --ai` の文書にも、同じ二つを足す（[ADR 0136](0136-cli-help-human-and-ai-json.md)）。

## 不変条件

- I1: 版 1 の入力では、新しいオプションの値によらず、PNG と標準エラーの文面が今と同じバイト列になる。
- I2: 被覆 `k` が 255 の画素は `--die off` の画素と等しく、`k` が 0 の画素は背景色と等しい（ガイド無しのとき）。
- I3: 同じ入力では、マシンによらず同じバイト列の PNG を返す。
- I4: 窓のパスの向きと輪郭のパスの向きを逆にしても、PNG は変わらない。
- I5: `render`、`separate`、`rip` の TIFF、確定校正の PNG は、`finishing.json` の型とこの二つのオプションに影響されない。
- I6: 検査に通らない版 2 では、PNG を作らない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 版 1、`--die off --die-background 000000` | 今の PNG と一致 | I1 |
| `die` が `null` の `cover`、`trimBox` と同じ矩形の `outline`（寸法は整数画素） | `--die off` の PNG と一致 | I2 |
| 窓が一つ、右回りと左回り | 窓の中は背景色、二つの PNG が一致 | I2, I4 |
| 左の二つの角の半径の和が高さと等しい、最小の刻みだけ超える | 成功、エラー | I6 |
| `Z` の無いパス、端点が `trimBox` から 0.01 mm 外、0.03 mm 外、制御点だけが外 | エラー、成功、エラー、成功 | I6 |
| 90 度回転したページで `topLeft` だけの角丸 | 回転後の画像で対応する角が丸い | I2 |
| `jacket` に `corners`、`outline` と `corners` の両方、`kind` が `board` | エラー | I6 |
| 版 2 の `production` で、`adjustmentMm` が 0、負の数、`blockThicknessMm` が 0 | 成功、成功、エラー | I6 |
| 版 1 に `production` か `die`、版 2 に `die` のキーが無い、`binding` がパネルの並びと逆 | エラー | I1, I6 |

## 受けいれ条件

- A1: 角丸の表紙、曲線の輪郭のカバー、窓のある表紙のそれぞれで、抜いた後の PNG と、塗り足しに輪郭を重ねた PNG を作れる。
- A2: 同じ表紙のグロスとマットで、残った範囲だけに PP の違いが出る。
- A3: `spine.mode` が `production` で `die` が `null` の表紙を、版 1 の表紙と同じに描ける。
- A4: Golem の版 2 の出力を固定した共同の fixture で、両リポジトリの読み書きが一致する。

## テスト設計

- `adr0146_i1_version_1_output_is_unchanged` は、今の版 1 の fixture を新しいオプションの組と通し、PNG を比べる。
- `adr0146_i2_kept_and_removed_pixels` は、輪郭と窓の中、外、縁の画素を選び、`--die off` の画素と背景色に照らす。角丸は、90 度回転でも調べる。
- `adr0146_i3_i4_golden_pixels_in_both_directions` は、輪郭と窓の向きの四つの組の PNG を、固定したハッシュと CI のすべてのマシンで比べる。
- `adr0146_i5_other_outputs_are_unchanged` は、[ADR 0112](0112-preview-golem-cover-finishing.md) の I4 のテストの入力に版 2 を足す。
- `adr0146_i6_bad_dies_make_no_png` は、境界の表のエラーの行を CLI で通し、項目のパスと、出力が無いことを確かめる。
- `adr0146_a1_die_cut_covers` と `adr0146_a2_pp_stays_on_the_kept_area` は、三つの fixture の代表の画素を調べる。`adr0146_a3_production_spine` は、背幅の同じ `explicit` の版 1 と `production` の版 2 の PNG を比べる。
- A4 の fixture は、Golem の対の ADR の実装で作る。作った Golem のコミット、コマンドと、PDF と JSON の SHA-256 を fixture の隣に書く。それまでは手で書いた版 2 の JSON を使う。
- [仕様書](../specifications.md) の「表紙とブックカバーのプレビュー」を同じ変更で直す。

## トレードオフ

形の検査の多くを Golem に任せるので、手で書いた不正な型でもプレビューが出る。
shem にも同じ検査を置けば止められるが、曲線の交差の判定が二つのリポジトリで食い違いうる。

型を既定で掛けるので、版 2 の表紙では、オプションを付けない出力が矩形にならないが、付け忘れて矩形の仕上がりと思い込むより安全である。

## 参考文献

- [ADR 0088](0088-page-coordinate-map.md)、[ADR 0111](0111-preview-book-spine-and-gutter.md)、[ADR 0112](0112-preview-golem-cover-finishing.md)、[ADR 0136](0136-cli-help-human-and-ai-json.md)
- golem root ADR 0842「製本の指示を production.json に書く」、golem root ADR 0843「変形断裁と角丸と窓」、golem root ADR 0844「コデックス装」（2026-12-30 に手元の作業ツリーで読んだ。golem の main の 681ab94 には無い）
