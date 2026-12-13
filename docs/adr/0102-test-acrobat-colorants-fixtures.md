# ADR 0102: Acrobat の実測試料で PDF/X-4 Colorants のページ別判定を回帰検査する

Status: accepted-pending

## 文脈

[ADR 0101](0101-align-pdf-x4-decisions-with-golem.md) は、DeviceN の Colorants を ISO 15930-7:2010 の6.4.3.4に従って判定する。
Acrobat の観測は、この規則の回帰試験に使う比較資料である。
規則の実装を確かめる最小の自作試料に加え、実際に Acrobat で解析した入力を shem の公開 CLI に渡すと、報告されたページと、別の規則が違反したときに残る Colorants 判定を確かめられる。

## 調査した事項

[Acrobat Pro の再解析](../research/2026-12-13-acrobat-pdf-x4-colorants-repeat.md) では、`colorants.pdf` の1–6ページに各1箇所の Colorants 不足があり、7–10ページにこの指摘はなかった。
`complete.pdf` の48ページにはこの指摘がなかった。
両試料とも OutputIntent の欠落など、文書全体に関する別のエラーが残った。

調査で使った shem の `rip-check` では、`devicen.colorants` の違反は `colorants.pdf` の1–6ページにあり、7–10ページでは条件を満たした。
1、2ページでは、Acrobat は DeviceN の使用箇所を1件ずつ、shem は不足している Varnish と Foil を2件ずつ報告した。
`complete.pdf` の29、30ページの対象は shem で Colorants の条件を満たし、OutputIntent の欠落は別の違反として残った。

[ADR 0101 の実装候補の単体テスト](https://github.com/tett23/shem/blob/0faf9b32cc63ce512e01fb4d7913b957d0638137/src/rip_input/pdfx4/tints.rs#L320) は、Colorants 辞書の5条件を10ページの小さな PDF に合成し、色材の検査関数が返すページ集合を確かめる。
Acrobat で測った PDF のバイト列と、公開 CLI の集約結果を併せて確認する回帰試験を追加する。

## 実装すること

`tests/rip_check.rs` に、調査で使った `colorants.pdf` と `complete.pdf` を読む統合試験を追加する。
試料は `docs/research/fixtures/2026-12-13-preflight/` に置く[元の調査のファイル](https://github.com/tett23/shem/tree/14609703b6b5ca57617ab34fb78c6b58b41cd60e/docs/research/fixtures/2026-12-13-preflight) を使い、複製を作らない。
両方の SHA-256 を再解析記録の値と照合し、各試料に対応するダイジェストを版指示に渡す。
既存の統合試験と同じ方法で `shem rip-check` を実行し、標準出力の `inputConformance` を読む。

Acrobat との比較では、一つの試料について、対象の規則で違反があった1始まりのページ番号の集合を使う。
shem の試験では、違反ページ集合に加え、色材が揃った DeviceN があるページに `satisfied` が出ていることを確かめる。
対象規則の判定不能を違反なしとして扱わないよう、両試料の `devicen.colorants` に `indeterminate` がないことも確かめる。
OutputIntent の欠落は `output-intents` の違反として照合し、入力規格の集約でも違反が残ることを確認する。

## 実装しないこと

変更範囲は、版管理した試料と既存 CLI を使う回帰試験に限る。
各診断の件数や文章は製品間の比較条件に含めず、同じページの特色別の診断は既存の形式で出力する。
Acrobat はメンテナーが比較資料を再採取するときに使用し、統合試験はローカルの試料だけで動く。
Acrobat と照合する規則は `devicen.colorants` に限る。
入力規格の集約は shem が検査した範囲について確かめる。

## 不変条件

- I1: 指定の二つの試料で、`devicen.colorants` の違反ページ集合と条件を満たした対象ページ集合は、同じページに対する診断件数にかかわらず表のとおりになり、判定不能は残らない。
- I2: Colorants の違反ページ集合が空でも、独立した必須規則の違反があれば入力規格の集約は違反になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `colorants.pdf` の全10ページ | 違反は1–6ページ、条件を満たすのは7–10ページ | I1 |
| `complete.pdf` の全48ページ | Colorants の違反は0ページ、29、30ページの対象は条件を満たす。OutputIntent と入力規格の集約は違反 | I1, I2 |

## 受けいれ条件

- A1: 試料の SHA-256、対象規則の違反ページ集合と条件を満たしたページ集合、および出力インテントの独立した違反を、Acrobat がない CI 環境で公開 CLI を通して確認できる。

## テスト設計

`adr0102_i1_i2_a1_colorants_research_fixtures` で両試料を検査する。
SHA-256 の期待値は再解析記録から転記し、試料のバイト列との不一致を CLI の実行前に検出する。
対象規則、判定と位置からページの集合を作り、不変条件の表と照合する。
同じページにおける複数の不足特色は、ページ集合では1要素として比較する。
2試料のそれぞれで `output-intents` と入力規格の集約が違反であることを検査する。

## トレードオフ

実測試料を使う統合試験では、合成した小さな単体試験よりも入力の構造が増える。
その分、Acrobat で観測したページに加え、CLI の解析から報告までの途中で対象規則の診断が落ちる回帰も検出できる。
ページ番号を比較すれば、Acrobat の表示単位に合わせて shem の特色別診断をまとめる必要がない。

## 参考文献

- [ADR 0101](0101-align-pdf-x4-decisions-with-golem.md) の根拠の選び方、受けいれ条件 A2、テスト設計。
- [Acrobat Pro での PDF/X-4 Colorants 再解析](../research/2026-12-13-acrobat-pdf-x4-colorants-repeat.md) の試料の SHA-256、ページ別診断、および shem との比較。
