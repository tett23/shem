# macOS CI の Rust テスト用デバッグ情報の比較（復元あり）

## 概要

[ADR 0100](../adr/0100-reduce-macos-ci-test-build-time.md) の A2 のうち、[前回の記録](2026-12-13-macos-test-debug-ci.md) で未測定だった復元ありの 3 組を測った。
先行コミットでビルドした `target` を復元してから後続コミットを検査すると、ジョブ全体の中央値は `debug=2` の 483 秒から `debug=0` の 382 秒に短縮した。
3 組のすべてで `debug=0` のほうが短かった。
各組の二つの設定は、21 対象、1,189 合格、0 失敗、1 無視で、対象ごとの結果も一致した。

## 測定経路

前回の比較では、復元を予定した 6 件がすべて Actions cache のミスだった。
そのため今回は、同じ実行の中で作った `target` を成果物で受け渡して復元した。

```mermaid
flowchart LR
  A["先行コミットで seed（debug=2 と debug=0）"] --> B["target とレジストリを成果物にする"]
  B --> C["後続コミットで復元（設定ごとに 3 件）"]
  C --> D["cargo test --locked"]
  D --> E["ジョブ時間と対象ごとの結果を照合"]
```

## 環境と方法

[GitHub Actions の実行 49439399912](https://github.com/tett23/shem/actions/runs/49439399912) の 8 ジョブを使った。
ワークフローは [`experiment-macos-timing.yml`](https://github.com/tett23/shem/blob/0f662d71afc557af95049c1403339e46f39b0e44/.github/workflows/experiment-macos-timing.yml) で、ブランチ `experiment/0100-macos-timing-artifact` への push で起動した。
全ジョブのランナーは macOS 15 arm64、イメージ `20261207.0585.1`、Rust は 1.99.1 だった。
seed は前回と同じ `f302fe934229737481f63585d5dacdbe6ba00cd8`、計測は前回と同じ `a9b37bea55f544c9e5b1f895e5f9385ae1917bbb` を使った。
`debug=0` は `CARGO_PROFILE_TEST_DEBUG` にだけ指定した。

seed ジョブは `cargo test --locked` の後に、`target`、`~/.cargo/registry`、`~/.cargo/git` を gzip した成果物を作る。
計測ジョブは同じ設定の seed の成果物をダウンロードし、ソースのコミット、ホームと作業ディレクトリのパス、ランナーイメージ、アーキテクチャ、設定、`rustc -vV` の一致と SHA-256 を確かめてから展開する。
計測ジョブも最後に同じ形の成果物を作ってアップロードし、本番の Actions cache の保存に当たる処理を行う。
ジョブは `max-parallel: 1` で 1 件ずつ走らせた。

時間は Actions Jobs API の時刻の差である。
復元は成果物のダウンロードと検証と展開のステップの合計、保存はアーカイブとアップロードのステップの合計とした。
テストビルドは Cargo の `Finished test profile` 行の秒数、実行等はテストステップの経過時間からテストビルドを引いた値である。
ジョブ開始前の待ち時間はジョブ時間に含まない。

## 結果

| 組 | debug | ジョブ (秒) | 復元 (秒) | テストビルド (秒) | 実行等 (秒) | 保存 (秒) | ログ |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 2 | 418 | 47 | 161 | 94 | 80 | [ジョブ](https://github.com/tett23/shem/actions/runs/49439399912/job/152192254412) |
| 1 | 0 | 390 | 77 | 104 | 99 | 71 | [ジョブ](https://github.com/tett23/shem/actions/runs/49439399912/job/152192254523) |
| 2 | 2 | 515 | 47 | 197 | 123 | 104 | [ジョブ](https://github.com/tett23/shem/actions/runs/49439399912/job/152192254440) |
| 2 | 0 | 251 | 31 | 71 | 65 | 55 | [ジョブ](https://github.com/tett23/shem/actions/runs/49439399912/job/152192254507) |
| 3 | 2 | 483 | 93 | 167 | 94 | 89 | [ジョブ](https://github.com/tett23/shem/actions/runs/49439399912/job/152192254448) |
| 3 | 0 | 382 | 40 | 113 | 101 | 82 | [ジョブ](https://github.com/tett23/shem/actions/runs/49439399912/job/152192254360) |

ジョブの中央値は 483 秒から 382 秒に、テストビルドの中央値は 167 秒から 104 秒に短縮した。
組ごとのジョブの差は、組 1 から順に −28 秒、−264 秒、−101 秒だった。
復元しても、後続コミットでは shem のクレートとテストバイナリを作り直すため、テストビルドは 71〜197 秒かかった。

6 件はすべて 21 対象で 1,189 合格、0 失敗、1 無視だった。
各組の二つの設定では、対象の並びと、対象ごとの合格数、失敗数、無視数が一致した。

[前回の記録](2026-12-13-macos-test-debug-ci.md) のキャッシュなし 3 組では、テストビルドの中央値が 173 秒から 115 秒に短縮した。
今回の結果と合わせると、A2 が求めるキャッシュなしのテスト用ビルドと復元ありのジョブ全体の経過時間は、ともに中央値で短くなった。

## 限界

復元と保存には、本番の CI が使う Actions cache ではなく、同じ実行の成果物を使った。
両設定は同じ方式で復元しており、比較の条件はそろっている。
ただし、復元と保存の秒数は Actions cache の値とは異なる。
Actions cache で復元が成功したときの値は未確認である。

同じ方式の [予備の実行 49126199230](https://github.com/tett23/shem/actions/runs/49126199230) では、1 組のジョブが `debug=2` で 555 秒、`debug=0` で 372 秒だった。
この組は上の 3 組に含めていない。

この値は個々のジョブの実測であり、ランナー割り当てを含むプルリクエスト全体の 300 秒予算の判定には使わない。

## 再現

```sh
gh api 'repos/tett23/shem/actions/runs/49439399912/attempts/1/jobs?per_page=100'
gh run view 49439399912 -R tett23/shem --log
```

ログの `Run Rust tests` ステップの `Running` 行と `test result:` 行を、組ごとに二つの設定で並べて照合した。
