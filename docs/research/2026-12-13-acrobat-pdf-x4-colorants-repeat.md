# Acrobat Pro での PDF/X-4 Colorants 再解析

## 概要

Acrobat Pro の組み込み PDF/X-4 プロファイルで既存の2試料を再解析した。
`colorants.pdf` は2回とも1–6ページの6箇所で DeviceN の Colorants 不足を指摘された。
必要な特色をすべて定義した `complete.pdf` では、この指摘は出なかった。
shem の実装候補でも、両試料で指摘の有無と該当ページは一致した。

## 範囲と方法

2026-12-13 に macOS 27.0（26A428）の Acrobat Pro 26.003.22110（日本語 UI）で確認した。
「プリフライト」のライブラリ「PDF 規格」で「PDF/X-4 への準拠を確認」を選び、「解析」で全ページを検査した。
順序は `colorants.pdf`、`complete.pdf`、`colorants.pdf` である。
3回目は開いてある `colorants.pdf` に戻り、プロファイル画面から再度「解析」した。
フィックスアップと監査証跡の埋め込みは行わず、結果ツリーで重大度、該当箇所数、各ページを確認した [P1]。

| 試料 | ページ数 | SHA-256 |
| --- | ---: | --- |
| `colorants.pdf` | 10 | `af0465078f188892e182a07b735b66c24db66cf645e94991fec4a0cd2d9c73c5` |
| `complete.pdf` | 48 | `b3dc23220ba13235434e6b114b2a220673343f1f0b54281c0a88a271b85593f6` |

## 詳細

「DeviceN カラーにすべての特色の色材エントリがない」は Acrobat のエラーとして表示された。
Acrobat は該当する DeviceN の使用箇所を数え、shem の `devicen.colorants` は不足する特色ごとに違反を返した。
1–2ページで数え方が異なるが、色材辞書の不備があるページは一致する [M1, M2]。

| 試料とページ | DeviceN の色材辞書 | Acrobat の該当箇所 | shem の `devicen.colorants` |
| --- | --- | --- | --- |
| `colorants.pdf` 1–2 | 属性辞書なし | 1、2ページに各1件 | 各ページで Varnish、Foil の2件 |
| `colorants.pdf` 3–4 | Varnish のみ | 3、4ページに各1件 | 各ページで Foil の1件 |
| `colorants.pdf` 5–6 | Foil のみ | 5、6ページに各1件 | 各ページで Varnish の1件 |
| `colorants.pdf` 7–8 | Varnish、Foil | 0件 | 各ページで条件を満たす |
| `colorants.pdf` 9–10 | Foil、Varnish | 0件 | 各ページで条件を満たす |
| `complete.pdf` 全体 | 対象の DeviceN に両方を定義 | 0件 | 29、30ページの対象が条件を満たす |

両試料とも、PDF/X の出力インテントなし、PDF/X-4 エントリなしまたは不正、XMP なし、文書 ID なしの4項目は残った。
色材辞書の指摘が消えた `complete.pdf` も、プロファイル全体では不適合だった。

## 再現と残る問い

試料は [元の調査と試料を収めたコミット](https://github.com/tett23/shem/tree/14609703b6b5ca57617ab34fb78c6b58b41cd60e/docs/research) の `fixtures/2026-12-13-preflight/` にある。
試料の SHA-256 を確認し、同じライブラリとプロファイルで「解析」を実行する。
結果ツリーの DeviceN の指摘を展開すると、`colorants.pdf` は1–6ページに Varnish と Foil の組が1箇所ずつ並ぶ。

[ADR 0101](../adr/0101-align-pdf-x4-decisions-with-golem.md) が示す Colorants の判定根拠は ISO 15930-7:2010 の6.4.3.4であり、今回の観測はその回帰の対照に使える。
プロファイル自体のハッシュと変更日は取得していない。
独立した線の OP、透明グループ、ICC プロファイル、加工版の入稿条件はこの再解析の対象外である。

## 参考文献

- [P1] Adobe、[Acrobat Pro のプリフライト結果の表示](https://helpx.adobe.com/acrobat/desktop/print-documents/preflight-pdfs-for-print-production/viewing-preflight-results-objects-resources.html)、「View results in a list」、2026-12-13 参照。
- [M1] Acrobat Pro 26.003.22110、2026-12-13、上記3回の結果ツリーの観測。試料の設定は [元の Adobe 実測](https://github.com/tett23/shem/blob/14609703b6b5ca57617ab34fb78c6b58b41cd60e/docs/research/2026-12-13-adobe-preflight.md) の「Acrobat の PDF/X-4 検査」に記録されている。
- [M2] shem の [実装候補 #136](https://github.com/tett23/shem/pull/136) の `0faf9b32cc63ce512e01fb4d7913b957d0638137` と同じ判定処理を持つ、Clippy 向けの修正前にビルドしたバイナリでの `shem rip-check` の JSON 結果。入力は上記の SHA-256 を持つ2試料。
