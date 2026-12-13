# macOS CI の Rust テスト用デバッグ情報の比較

## 概要

[ADR 0100](../adr/0100-reduce-macos-ci-test-build-time.md) の設定について、macOS 15 の cold 3 組でテストビルドが中央値 173 秒から 115 秒へ短縮した。
各組で Cargo の対象ごとの合否と無視数は一致した。
復元を予定した 6 件は全件がキャッシュミスだったため、復元ありのジョブ実時間は未測定である。

## 測定経路

```mermaid
flowchart LR
  A["同一の cold 用ソース"] --> B["debug=2 と debug=0 の cold 各3件"]
  B --> C["debug ごとのキャッシュを保存"]
  C -. 復元なし .-> D["同一の後続ソースで各3件を実行"]
  B --> E["ビルドと各対象の結果を照合"]
  D --> E
```

## 環境と方法

[GitHub Actions の試行 2](https://github.com/tett23/shem/actions/runs/49092401610/attempts/2) の 12 ジョブを比較した。
全ジョブのランナーは macOS 15 arm64、イメージ `20261207.0585.1`、Cargo は Rust 1.99.1 のものだった。
cold の両設定は `f302fe934229737481f63585d5dacdbe6ba00cd8`、復元予定の両設定は `a9b37bea55f544c9e5b1f895e5f9385ae1917bbb` を使った。
各比較の二つの設定は同じソースで `cargo test --locked` を実行した。
`debug=0` は `CARGO_PROFILE_TEST_DEBUG` にだけ指定した。

ジョブ、キャッシュ復元、テスト、キャッシュ保存の区間は Actions Jobs API の開始・終了時刻の差を使った。
ビルド時間は Cargo の `Finished test profile` 行の秒数を使った。
実行等の時間はテストステップの経過時間からビルド時間を引いた値であり、Cargo の起動と試験報告を含む。
ジョブ開始前の待ち時間はこの比較のジョブ時間に含まない。

## 結果

| 実際のキャッシュ条件 | 組 | debug | ジョブ (秒) | 復元ステップ (秒) | テストビルド (秒) | 実行等 (秒) | 保存ステップ (秒) | ログ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| cold、ミス | 1 | 2 | 345 | 1 | 178 | 100 | 26 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151017454867) |
| cold、ミス | 1 | 0 | 264 | 0 | 118 | 79 | 21 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151017454491) |
| cold、ミス | 2 | 2 | 325 | 1 | 173 | 92 | 23 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151017454756) |
| cold、ミス | 2 | 0 | 179 | 0 | 73 | 67 | 13 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151017454782) |
| cold、ミス | 3 | 2 | 311 | 1 | 160 | 92 | 21 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151017454801) |
| cold、ミス | 3 | 0 | 269 | 1 | 115 | 93 | 21 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151017454759) |
| 復元予定、ミス | 1 | 2 | 342 | 1 | 176 | 107 | 21 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151076441108) |
| 復元予定、ミス | 1 | 0 | 235 | 1 | 107 | 78 | 17 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151076441144) |
| 復元予定、ミス | 2 | 2 | 285 | 0 | 138 | 91 | 20 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151076441120) |
| 復元予定、ミス | 2 | 0 | 330 | 1 | 150 | 111 | 21 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151076441122) |
| 復元予定、ミス | 3 | 2 | 361 | 1 | 179 | 113 | 24 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151076441145) |
| 復元予定、ミス | 3 | 0 | 233 | 1 | 96 | 86 | 20 | [ジョブ](https://github.com/tett23/shem/actions/runs/49092401610/job/151076441126) |

cold のテストビルドの中央値は 173 秒から 115 秒、ジョブの中央値は 325 秒から 264 秒に短縮した。
後続ソースのミス 3 組ではジョブの中央値が 342 秒から 235 秒に短縮し、第 2 組では 285 秒から 330 秒へ延びた。
この 3 組は後続ソースでキャッシュを復元できなかった場合の実測である。

cold の 6 件は各 20 対象で 1,181 合格、失敗なし、1 無視だった。
後続ソースの 6 件は各 21 対象で 1,189 合格、失敗なし、1 無視だった。
各フェーズ内の 6 件では、対象の一覧と対象ごとの合格・失敗・無視数が一致した。

## 詳細と再現

```sh
gh api 'repos/tett23/shem/actions/runs/49092401610/attempts/2/jobs?per_page=100'
gh run view 49092401610 --job 151017454491 --log
gh run view 49092401610 --job 151076441144 --log
```

キャッシュは cold 6 件のログ全てで対応する seed キーに保存され、復元予定 6 件では全てがミスと記録された。
調査時の Actions Cache API には実験キーが一つも残っていなかった。
キャッシュが使えなくなった正確な原因と時刻は未確認である。

## 限界

[A2](../adr/0100-reduce-macos-ci-test-build-time.md#受けいれ条件) のうち、復元成功した 3 組の比較が残る。
今回の値は個々のジョブの実測であり、ランナー割り当てを含むプルリクエスト全体の 300 秒予算の判定には使わない。

## 参考資料

- [比較ワークフロー](https://github.com/tett23/shem/blob/e45e65cf0b9a8aedf663889083e3e461eec747e2/.github/workflows/experiment-macos-timing.yml)
- [GitHub Actions のキャッシュキー照合と保持](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching)
