# Golem の本体表紙・ブックカバーの出力試料

2026-12-13 に Golem ソースの基準コミット `8cee44cd6608259da083513e88c4f3341c5376a2` に重なった、Golem root ADR 0697 の作業中の実装を使った。
使用した実行ファイルの SHA-256 は `3220ec6c9424b9a0d1107b763fefde90e6a7893a1ee7b403a83450eb48565b61`。
この版の実装コードは生成時点で未コミットだったため、ソースの基準コミットと実行ファイルを区別して記録する。
Golem 側の自動テストで同じバイト列を使う照合は未実施。

`jacket-template` は Golem が描いた折り線のある設計用テンプレート。
その PDF を `artwork.pdf` として配置する4件のカバーは同じ PDF を持ち、左右綴じと外面の PP 指定だけを変えている。
`cover-right-none` は97ページと紙厚0.1 mmから背幅を自動計算した本体表紙。
Poppler の `pdfinfo -box` は本体表紙とカバーをそれぞれ1ページと報告し、`TrimBox` と `BleedBox` の位置を読み取れた。
試料はテスト用に生成し、実際の印刷案件の絵柄を含まない。

再生成はこのディレクトリから、出力が存在しない別の場所を指定して行う。

```sh
dest=$(mktemp -d)
golem cover jacket-template.json --output "$dest/jacket-template"
cmp artwork.pdf "$dest/jacket-template/jacket.pdf"
for config in cover-right-none jacket-left-none jacket-left-pp-gloss \
    jacket-left-pp-matte jacket-right-pp-matte; do
  golem cover "$config.json" --output "$dest/$config"
done
shasum -a 256 -c SHA256SUMS
```
