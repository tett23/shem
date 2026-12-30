# ADR 0112: Golem の表紙とブックカバーの断裁・PP 加工を確認する

Status: superseded [{"part":"加工情報の読み取りのうち、版 1 だけを読むこと","by":["docs/adr/0146-preview-die-cut-covers.md"],"kind":"replace"}]

## 文脈

本体表紙と袖付きのブックカバーについて、仕上がりと塗り足しを切り替え、断裁線、背と袖の折り線、外面の PP 加工を確認する。
Golem が決めた位置と寸法を shem の描画に重ねる。
[ADR 0111](0111-preview-book-spine-and-gutter.md) の製本プレビューは本文を含む冊子の見え方を扱う。
Golem の出力を確認する経路では、背幅とパネルの座標を付属ファイルから取得する。

## 調査した事項

Golem root ADR 0697 の提案は、一ページ PDF と同じ出力ディレクトリに `finishing.json` を置く。
Golem の作業中の `Golem.Cli.Cover.Render` は各パネルを `{kind, box}` で書き、`paper` に `body` と `output` を入れる。
PDF と JSON の座標には同じ `spToPt` の表記を使う。
確認した ADR と出力コードは以下の参考文献に示す作業ツリーの未コミット案であり、ローカルの導入済み Golem に対する `golem cover --help` は未知の引数を返し、共同 fixture の生成は未確認である。

shem の既存 CLI は [ADR 0039](0039-render-page-boxes-and-resolve-form-resources.md) の `render --box trim` と `render --box bleed` を持つ。
`--page-box` は既存のオプション名に含まれない。
[ADR 0088](0088-page-coordinate-map.md) の `Session::render_geometry_v1` は、そのページを実際に描いた行列を返す。
通常のページ描画では省略されたページボックスを補完できるため、加工情報を照合する際は PDF に明示されたボックスを読む必要がある。

[ADR 0087](0087-planar-rip-and-tiff.md) の `plates.json` は印刷・加工版を指定する。
[ADR 0097](0097-share-relief-lighting-rules-with-aleph.md) の加工面プレビューは、照明による見え方を版と確定校正から独立させる。

## 実装すること

### 加工情報の読み取り

PDF と `--finishing` で指定された JSON を読み、SHA-256 を元の PDF のバイト列で照合する。
一ページ PDF の1ページ目を対象とする。
加工情報の `trimBox` と `bleedBox` は、PDF に明示された `TrimBox` と `BleedBox` と照合する。
同じ固定小数点表現で比較し、ページボックスの補完や `MediaBox` へのクリップを行う前の値を使う。
両矩形は正の面積を持ち、`trimBox ⊆ bleedBox ⊆ MediaBox` を満たす。
PDF の `Rotate` と `UserUnit` は検証後に実描画の行列の一部として適用する。

パネルは `trimBox` の内側にある正の面積の矩形とする。
`cover` は表、背、裏、`jacket` はさらに表側と裏側の袖を一つずつ持つ。
PDF 座標で左から並べると、パネルは仕上がりの全高を持ち、間に隙間や面積を持つ重複がなく、仕上がりを覆う。
左綴じは裏、背、表、右綴じは表、背、裏の順とし、袖付きなら表裏と対応する袖を両端に置く。
shem はパネルと用紙条件を組み直さず、検証したパネルを図に使う。
異常は `finishing.json: <項目パス>: <理由>` の診断と非ゼロ終了で報告する。
版番号、型、未知の加工種別、ハッシュ、ページ、ボックス、パネル、用紙と背の情報は採択時に合意した形式に従って検査する。

### 仕上がり・塗り足しと PP の表示

仕上がりと塗り足しは既存の `PageBox::Trim` と `PageBox::Bleed` で実際に描画する。
断裁線と背・袖・表裏のパネル境界は、その描画が返した `geometry-v1` の行列で PDF 座標から画像座標に写す。
PNG の寸法を使った再スケールは行わず、行列による外縁と、端数 DPI で生じる末尾の画素の切り上げを区別する。
ガイドは重複する境界を一度だけ描き、画像の範囲でクリップする。
ガイドと PP は独立して選択でき、出力は表示用の PNG とする。

PP は外面の `trimBox` 内の表示画素に適用する。
同じ平面法線と固定した光源・視点に対し、[ADR 0097](0097-share-relief-lighting-rules-with-aleph.md) のハーフベクトルを用いた反射を使う。
`none` は効果なしとする。
表示の初期値として、光源方向は平面の法線方向、視線方向は (3/5, 0, 4/5) とする。
グロスは強さ0.35と指数32、マットは強さ0.04と指数8を使い、線形 RGB に対し `base + (1 − base) × reflection` でハイライトを重ねる。
この係数は表示上の比較用であり、変換は既存の固定小数点演算と表示色変換で行う。
これらの処理は描画後の専用画像にだけ適用する。

### 共同の入力例

Golem の確定した版1の出力で、本体表紙、左右綴じのブックカバー、同一原稿の `none`・グロス・マットを作る。
両リポジトリのテストで同じ PDF と JSON を使い、作成に使った Golem のコミット、生成コマンド、PDF と JSON それぞれの SHA-256 を記録する。
90度回転と端数 DPI は同じ座標検証器を通る shem の追加対照で扱う。
形式と共同 fixture を Golem 側の出力と照合し、実装検証の入力を固定する。

## 実装しないこと

PP 用の特色や製版 TIFF の作成、Golem の背幅・坪量・袖の再計算、フィルムの実測値の推定、印刷所の仕上がり適合判定は対象外とする。

## 型とデータ構造

```text
FinishingV1 = {
  version: 1, pdfSha256: LowercaseHex64, page: 1,
  kind: "cover" | "jacket", trimBox: PdfRect, bleedBox: PdfRect,
  panels: [{kind: "front" | "spine" | "back" | "frontFlap" | "backFlap",
            box: PdfRect}],
  paper: {body: Paper, output: Paper}, spine: ResolvedSpine,
  finish: "none" | "pp-gloss" | "pp-matte", template: Bool
}
PdfRect = [left, bottom, right, top]
Paper = {name: String, weight: {grammageGsm: Number} |
         {kg: Number, widthMm: Number, heightMm: Number, sheets: PositiveInt},
         thicknessMm?: Number}
ResolvedSpine = {widthMm: Number, mode: "explicit"} |
                {widthMm: Number, mode: "automatic", bodyPages: PositiveInt,
                 adjustmentMm: Number}
```

`PdfRect` は PDF の既定ユーザー空間の有限な数を表す。
上記の下位キーと単位は Golem の作業中の `Config.hs` と `Render.hs` を反映している。
共同 fixture で確認した版1を実装の基準とする。
`template` が真の原稿は標準エラーの案内で設計用と示し、PDF に含まれる既存の線は通常の絵柄として保持する。

## CLI の呼び出しとヘルプ

```text
shem cover-preview --finishing <finishing.json> [--box trim|bleed]
                   [--dpi <N>] [--guides] [--pp] <input.pdf> <output.png>

  --finishing PATH  PDF と照合する加工指示
  --box trim|bleed  仕上がりまたは塗り足しを表示（既定 trim）
  --dpi N           描画解像度（既定は render と同じ）
  --guides          断裁とパネルの境界を表示
  --pp              finishing.json の外面の PP を概算表示
```

通常の `shem render --box trim` と `shem render --box bleed` は既存の出力コマンドとして使える。

## 不変条件

- I1: PDF と加工情報の対応、矩形の包含とパネルの構成を検証できた場合だけプレビューを生成する。
- I2: 断裁線と折り線の表示座標は選択したページ描画の `geometry-v1` の行列から求まる。
- I3: ガイド無しで `finish=none` を表示した画像は、同じページボックスと DPI の通常の PNG とバイト一致する。
- I4: PP とガイドの表示操作は、色材一覧、分版、RIP TIFF、確定校正 PNG のバイト列を変えない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 同寸の左綴じと右綴じのカバー | 表、裏、両袖の位置が左右で対応する | I1, I2 |
| 原点がずれた両ボックス、90度回転、端数 DPI | 断裁とパネル境界が実際の画像上の位置と一致する | I2 |
| ハッシュ不一致、ページ2、重複パネル、範囲外の断裁、未知の PP | 項目パスの診断を返し、プレビューを作らない | I1 |
| ガイド無し、`none` と同じ PDF のグロス・マット | `none` は通常の PNG と一致し、グロスとマットは概算画像で区別できる | I3, I4 |

## 受けいれ条件

- A1: 共同 fixture で仕上がりと塗り足し、外面の背・袖、PP 指定を確認できる。
- A2: CLI とテストで異常の原因を特定でき、表示だけを切り替えても既存の出力が一致する。
- A3: Golem と shem の両テストで共同 fixture のハッシュと判定が一致する。

## テスト設計

`adr0112_i1_source_and_panel_validation` は左右綴じ、SHA-256 不一致、ページ番号、欠落または範囲外のボックス、パネル重複と未知の加工を CLI で確認する。
`adr0112_i2_guides_follow_render_geometry` は回転と端数 DPI の対照で実描画行列を用い、既知の色の両側で線の位置を確かめる。
`adr0112_i3_i4_pp_is_display_only` は同じ入力の通常描画、分版、RIP TIFF、確定校正 PNG を設定変更の前後で比較する。
確定校正まで通す試料は有効な印刷条件を持つ入力を使う。
`adr0112_a3_golem_finishing_fixture` は共同 fixture の双方のハッシュ、パネルと加工種別を照合する。

## トレードオフ

加工情報を明示すると、PDF と対応しない加工指示を表示する前に検出できる。
固定した照明で比較するため、グロスとマットの違いを同じ原稿で見比べられる。
ガイドの寸法は Golem と PDF の一致を検証した値を用いるため、増し刷りや製本工程での実際のずれは別途確認する。

## 参考文献

- Golem root ADR 0697 の提案。2026-12-13 に基準 `f29fedd6e85ad5cae1e3bb9817267fe175b981c8` 上の未コミット案を参照。
- Golem の `modules/golem-cli/shared/Golem/Cli/Cover/{Config,Render}.hs` と `modules/golem-cli/test/CoverSpec.hs`。2026-12-13 に基準 `8cee44cd6608259da083513e88c4f3341c5376a2` 上の作業ツリーで、JSON のキーと左右綴じの期待値を確認。
- [shem の既存 CLI](../../src/cli.rs)、[ページボックスの CLI テスト](../../tests/cli.rs)、[描画座標の実装](../../src/render/geometry.rs)。
- [shem ADR 0087](0087-planar-rip-and-tiff.md)、[shem ADR 0088](0088-page-coordinate-map.md)、[shem ADR 0097](0097-share-relief-lighting-rules-with-aleph.md)。
