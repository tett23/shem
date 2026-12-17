# Acrobat Pro 出力プレビューでのページ別版値の実測

## 概要

[ADR 0104](../adr/0104-test-acrobat-graphics-and-icc-fixtures.md) の試料 5 件について、[前回のプリフライト調査](2026-12-13-acrobat-pdf-x4-graphics-and-icc.md) で未確認だった Acrobat Pro「出力プレビュー」パネル上のシミュレーションプロファイル、オーバープリント有無、透明効果有無、および色分解版値を取得した。
`shem-op-icc-groups.pdf` の 8 ページ（隔離 Form `I=true`）と `shem-op-icc-groups-unisolated.pdf` の 8 ページ（非隔離 Form `I=false`）では、同一座標 `(370, 700)` で前者が `C 0% / M 50% / Y 50% / K 0%`、後者が `C 25% / M 50% / Y 25% / K 0%` と異なる分版値になることを確認した。
一方、2、3、10、11 ページの細い線上の版値は今回スキャンした座標範囲では下地（`Y 100%`）しか拾えておらず、未取得である。

## 範囲と方法

2026-12-17 に Acrobat Pro（クラシック UI、日本語 UI）で [試料の SHA-256 一覧](fixtures/2026-12-13-preflight-graphics/SHA256SUMS) に含まれる 5 件を開き、「印刷工程」の「出力プレビュー」（プレビュー：色分解、オーバープリントをシミュレート：有効、サンプルサイズ：指定したピクセル）を表示した。
`osascript`（`this.pageNum` と `zoomtype.fitP`）でページを切り替え、Swift `CGEvent` でメインウィンドウ上の対象位置へカーソルを移動させた状態で出力プレビューウィンドウを `screencapture` して読み取った。

## 詳細

### 5 試料の出力プレビュー実測値

| 試料とページ | 座標 (px) | シミュレーションプロファイル | オーバープリント / 透明 / ブレンド空間 | 分版値 (C / M / Y / K, 総インキ) |
| --- | --- | --- | --- | --- |
| `shem-op-icc-groups.pdf` 1 | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / なし | 0 / 0 / 100 / 0, 100% |
| `shem-op-icc-groups.pdf` 2 | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / なし | 0 / 0 / 100 / 0, 100% |
| `shem-op-icc-groups.pdf` 3 | `(370, 700)` | `出力インテント :Golem test CMYK` | **はい** / いいえ / なし | 0 / 0 / 100 / 0, 100% |
| `shem-op-icc-groups.pdf` 4（塗り） | `(296, 845)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / なし | **0 / 100 / 0 / 0**, 100% |
| `shem-op-icc-groups.pdf` 5（塗り） | `(296, 845)` | `出力インテント :Golem test CMYK` | **はい** / いいえ / なし | **0 / 100 / 0 / 0**, 100% |
| `shem-op-icc-groups.pdf` 6 | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / なし | 0 / 0 / 100 / 0, 100% |
| `shem-op-icc-groups.pdf` 7 | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / **デバイス CMYK** | 0 / 0 / 100 / 0, 100% |
| `shem-op-icc-groups.pdf` 8（隔離 Form） | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / **はい** / なし | **0 / 50 / 50 / 0**, 100% |
| `shem-op-icc-groups.pdf` 9（隔離 Form） | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / **はい** / なし | **0 / 50 / 50 / 0**, 100% |
| `shem-op-icc-groups.pdf` 10 | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / なし | 0 / 0 / 100 / 0, 100% |
| `shem-op-icc-groups.pdf` 11 | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / なし | 0 / 0 / 100 / 0, 100% |
| `shem-op-icc-groups-unisolated.pdf` 8（非隔離） | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / **はい** / なし | **25 / 50 / 25 / 0**, 100% |
| `shem-catalog-present.pdf` 1 | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / なし | 0 / 0 / 100 / 0, 100% |
| `shem-catalog-missing.pdf` 1 | `(370, 700)` | `U.S. Web Coated (SWOP) v2` | いいえ / いいえ / なし | 0 / 0 / 100 / 0, 100% |
| `shem-catalog-class.pdf` 1 | `(370, 700)` | `出力インテント :Golem test CMYK` | いいえ / いいえ / なし | 0 / 0 / 100 / 0, 100% |

4 ページと 5 ページの塗り（`0 1 0 0 scn`）では、OPM 0・1 のいずれでも下地のイエローをノックアウトして `M 100%` になった。
一方、8 ページの透明 Form では、隔離あり（`I=true`）と非隔離（`I=false`）でシアン版とイエロー版が明確に異なる結果（`0/50/50/0` と `25/50/25/0`）となった。

## 再現と残る問い

2、3、10、11 ページの `4 w` の線（`4 30 m 60 30 l S`）上の版値を取得するには、ページ表示を拡大して線の位置にカーソルを合わせて再計測する必要がある。

## 参考文献

- [P1] [Acrobat Pro での PDF/X-4 の重ね刷り・透明グループ・ICC 照合](2026-12-13-acrobat-pdf-x4-graphics-and-icc.md)、`docs/research/2026-12-13-acrobat-pdf-x4-graphics-and-icc.md`。
- [P2] [ADR 0104](../adr/0104-test-acrobat-graphics-and-icc-fixtures.md) の試料（`docs/research/fixtures/2026-12-13-preflight-graphics/`）。
