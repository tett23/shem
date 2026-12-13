# macOS CI のジョブ分割と Rust テストのプロファイル

## 概要

直近の macOS Rust 成功ジョブ6件では、実行時間の中央値は293.5秒、`cargo test` ステップは226秒だった。
依存先の `classify` 完了後からランナー割り当てまでの中央値は106秒で、3件が100秒を超えた。
ジョブ実行と割り当て待ちの両方が短縮の対象になる。
今回の6件は Rust ジョブだけで選んだため、PR 全体の第95百分位には使わない。

ローカルの Rust テストでは、後半の採取区間で、ラスタ試験の参照実装がセルを並べ替える処理と、Wasm 試験が破損入力を処理する経路を観測した。
テスト用のビルドを短縮する方法と、重いテストや macOS ジョブを分ける方法は別の比較として扱う。

## 計測経路

```mermaid
flowchart LR
  A["GitHub Actions API"] --> B["classify 完了から割り当て"]
  A --> C["ジョブとステップの実行時間"]
  D["固定した shem のソース"] --> E["cargo test --no-run --timings"]
  D --> F["macOS sample で libtest のスタック採取"]
  B --> G["案の比較条件"]
  C --> G
  E --> G
  F --> G
```

## GitHub Actions の結果

macOS Rust が成功した6件について、GitHub Actions の初回試行 API から、ジョブとステップの開始・完了時刻を取得した。
現行の CI の流れはワークフロー本体で照合した [S1]。
割り当て待ちは `classify` の完了時刻から、ランナー名を持つ macOS Rust ジョブの開始時刻までの差とした。
ステップの時刻は秒単位である。
先頭の試行は macOS Rust が成功し、別の macOS 翻訳は取り消された。

| GitHub Actions 試行とジョブ | 割り当て待ち (秒) | ジョブ実行 (秒) | Cargo test (秒) | Clippy (秒) | キャッシュ復元 (秒) | 保存 (秒) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [49082306058](https://github.com/tett23/shem/actions/runs/49082306058/job/150979973706) | 35 | 299 | 232 | 10 | 18 | 20 |
| [49081943559](https://github.com/tett23/shem/actions/runs/49081943559/job/150978769504) | 148 | 288 | 220 | 11 | 16 | 21 |
| [49081466032](https://github.com/tett23/shem/actions/runs/49081466032/job/150977552182) | 64 | 354 | 254 | 16 | 34 | 25 |
| [49081297882](https://github.com/tett23/shem/actions/runs/49081297882/job/150976789301) | 231 | 288 | 203 | 11 | 31 | 23 |
| [49081096253](https://github.com/tett23/shem/actions/runs/49081096253/job/150976115873) | 40 | 280 | 204 | 11 | 26 | 19 |
| [49079226734](https://github.com/tett23/shem/actions/runs/49079226734/job/150970350202) | 428 | 307 | 247 | 16 | 0 | 21 |
| 中央値 | 106 | 293.5 | 226 | 11 | 22 | 21 |

[CI の前回調査](2026-12-13-ci-latency-and-rust-profile.md#ci-の計測値) では、直近20試行の必須 CI の第95百分位が347秒だった。
この調査の6件はジョブ分割の前後で採る指標を決めるために使った。
計測時点では [#135](https://github.com/tett23/shem/pull/135)、[#136](https://github.com/tett23/shem/pull/136)、[#139](https://github.com/tett23/shem/pull/139) の macOS Rust と macOS 翻訳が待機中だった。
API に `started_at` があっても `runner_name` が空のジョブは、ランナー上で開始された試行に含めなかった。

[ADR 0100](../adr/0100-reduce-macos-ci-test-build-time.md) の [PR #128 の macOS Rust](https://github.com/tett23/shem/actions/runs/49092453313/job/151018001040) は試行2で312秒、`cargo test` は241秒だった。
キャッシュ復元は2秒、保存は22秒だった。
[同一ソースを比較する実験](https://github.com/tett23/shem/actions/runs/49092401610) は、初回の cold 6件が割り当て前に取り消され、取得時に試行2の cold 6件が割り当て待ちだった。
warm の有効な計測はなかった。
#128 の単独ジョブと上の6件は、キャッシュとソースが同じ対照ではない。

時刻は次の API で再確認できる。
ジョブの `started_at` と `completed_at` を引き、`steps` も同様に差を取った。

```sh
run=49081943559
gh api "repos/tett23/shem/actions/runs/$run/attempts/1/jobs?per_page=100" \
  --jq '.jobs[] | select(.name == "classify" or .name == "rust (macos-15)") |
       {name, runner_name, started_at, completed_at, steps}'
```

## ローカルビルドと Rust のプロファイル

Apple M1 Max、10論理 CPU、64 GiB の macOS 27.0（26A428、arm64）と Rust 1.99.1 で計測した。
ローカルビルドの基準は shem `9e283e9c55b5170863743a4499399389f8193527`。
テストプロファイルの最適化レベル1を固定し、デバッグ情報の環境変数だけを変えた。
対象ごとに空の `target` へ一度ビルドし、続いて同じ設定と `target` で全テストを走らせた。
Cargo の `--no-run` と `--timings` で、テスト実行を含まないビルド時間を計測した [P1]。
デバッグ情報ありの計測中には、同じホストで別の試験バイナリのプロファイルも動かした。
そのため両者の差をデバッグ情報だけの短縮率には使わない。

| デバッグ情報 | cold ビルドの実時間 (秒) | 同じ target でのテスト (秒) | テストの結果 | 反復 |
| --- | ---: | ---: | --- | ---: |
| `debug=2` | 278.18 | 130.27 | 1,189合格、0失敗、1無視 | 1 |
| `debug=0` | 121.21 | 100.23 | 1,189合格、0失敗、1無視 | 1 |


Cargo timings のライブラリのテストバイナリは、`debug=2` で277.57秒、`debug=0` で120.95秒だった。
通常のライブラリのコンパイルは144.28秒、42.09秒だった。
同じ条件の中で両者は同時に始まっているため、工程時間を足し合わせて経過時間にはしない。
`--no-run` が列挙した20実行ファイルの合計は、`debug=2` で1,211,430,008バイト、`debug=0` で1,204,035,616バイトだった。
デバッグ情報を省いても受け渡す候補は圧縮前で約1.20 GBあり、分割を評価するときは圧縮後の転送量も測る。

```sh
probe_dir=$(mktemp -d)
for level in 2 0; do
  CARGO_PROFILE_TEST_DEBUG="$level" CARGO_TARGET_DIR="$probe_dir/target-$level" \
    /usr/bin/time -p cargo +1.99.1 test --locked --offline --no-run --timings
  CARGO_PROFILE_TEST_DEBUG="$level" CARGO_TARGET_DIR="$probe_dir/target-$level" \
    /usr/bin/time -p cargo +1.99.1 test --locked --offline
done
```

スタック採取には [#139](https://github.com/tett23/shem/pull/139) の先端 `39d73bb113fe462d59a6a335a182943470a1bfef` でビルドした libtest バイナリを使った。
一時ディレクトリに複製し、macOS の `sample` がそのプロセスを読めるように複製へ `get-task-allow` を付けてアドホック署名した。
採取間隔の指定は2 ms。プロセス開始直後に10秒、同じプロセスの後半に8秒採った。
標本数は OS のスケジューリングにも依存する。

| 区間 | 観測した最上位フレーム | 標本数 |
| --- | --- | ---: |
| 開始直後 | `flate::adler32` | 334 |
| 開始直後 | `pdf::lexer::Lexer::next_token` | 242 |
| 開始直後 | `flate::codes` | 233 |
| 後半 | `raster::reference::merge` 内の quicksort | 1,118 |
| 後半 | `flate::adler32` | 443 |
| 後半 | `flate::codes` | 421 |

開始直後には `_dyld_start` が最上位の875標本も含まれた。
後半はメインスレッドが待機し、主に [ラスタの参照比較](https://github.com/tett23/shem/blob/39d73bb113fe462d59a6a335a182943470a1bfef/src/raster/outside_tests.rs#L198) と [Wasm の破損 PDF 試験](https://github.com/tett23/shem/blob/39d73bb113fe462d59a6a335a182943470a1bfef/src/wasm/tests.rs#L246) が続いていた。
ラスタ試験スレッドの2,716標本中、最上位が上記の quicksort だったものは1,118標本だった。
これは約41%で、同スレッドのこの採取区間に対する割合である。
[参照実装の `merge`](https://github.com/tett23/shem/blob/39d73bb113fe462d59a6a335a182943470a1bfef/src/raster/reference.rs#L149) はセルを行列順に並べ替え、同じセルの値を加算する。
計測と並行した全 libtest は1,026件が合格し、165.45秒かかった。
この採取結果から製品の描画処理全体の実行時間は求められない。

ローカルの生ログは `/tmp/shem-ci-profile-0103.3WIvvo/` にある。
`build-*.log`、`test-*.log`、各 `target` の `cargo-timings/cargo-timing.html` がビルドとテストの記録である。
スタックは `libtest.sample.txt` と `raster.sample.txt`。
SHA-256 は順に `7d672b40f694dddbbc44c0c2f6bb60063d568507531cb9029f1e570a2f9b39b6` と `0f897a9b9392cb2634740bead528a223ef1a42dbc866f6d25a00b5fe5b980636`。

## ジョブ時間の短縮と CI 分割の候補

| 案 | 対象と実験 | 採用前に確認する点 |
| --- | --- | --- |
| テスト用デバッグ情報を省く | [ADR 0100](../adr/0100-reduce-macos-ci-test-build-time.md) の既存方針を使用し、`debug=2` と `debug=0` を変更のない同じソースで各3組以上比較 | コンパイル、テスト結果、キャッシュ復元と保存時間を個別に照合 |
| 同じ macOS ランナーで Rust と翻訳 | BSD の翻訳スクリプト検査を Rust と同じ割り当て内で実行。GitHub 上で求める検査の対応は実験のあとに設計 | ランナー要求が2回から1回になる場合の待ち時間と、追加されるステップ時間、翻訳が失敗したときの必須検査の結果 |
| 一度のビルドからテストを分割 | macOS で test バイナリを一度作り、同じ OS・アーキテクチャ・Rust のジョブに成果物を渡す。候補はライブラリ単体試験と残りの二群 | 分割先の割り当て待ち、アーカイブ・転送・展開、doctest、ビルド時に埋め込まれた実行ファイルと試料のパス、テスト件数の一致 |
| 長い単体試験の作業を小分けにする | ラスタ参照試験を固定した寸法群に分け、Wasm 試験はシードと入力の列を先に固定して分割する実験を行う | 同じ入力を漏れなく検査し、独立した参照結果を保つ。単一ランナー上でテストスレッド数を変えた対照も測る |

`debug=0` のローカル試行で、テストターゲットと doctest が報告した実行時間の和は81.88秒だった。
ライブラリが62.88秒、その他が19.00秒だった。
両群の実行時間が同じまま並行に走ると仮定すると、削れる直列部分の目安は19.00秒である。
分割ジョブの追加の割り当て待ちと転送、集約の時間でこの差が消えることがある。
成果物は実行ファイルと同じコミットの試料に絞り、キャッシュ用の `target` 全体とは区別する [P2, P3]。
既存のテストは `env!("CARGO_BIN_EXE_shem")` や `env!("CARGO_MANIFEST_DIR")` を使うため、別ランナーへの受け渡しでは、取得後のパスで試料と CLI を解決できることを確認する。

短縮の比較は現行の必須チェックと別の試行で始める。
結果は、テスト件数と成否の一致、ランナーの要求数、キャッシュ条件、割り当て待ち込みの完了時刻で判断する。
GitHub では依存ジョブのスキップが後続に伝播し、条件でスキップされたジョブがマージを止めないことがある。
本番向けの案を作る時点では、分割先の失敗や欠落を既存の必須検査で見落とさないことを確認する [P3, P4]。

## 限界

ローカルのビルドは1ホストの値であり、GitHub の `macos-15` の同条件比較は測定待ちである。
CPU スタックの分布は採取した試験の区間を表す。
ジョブ分割、成果物の転送、同一ランナーへの翻訳の統合はまだ GitHub 上で比較していない。
既存の [300秒予算](../budgets.md) の判定には、従来どおり [ADR 0059](../adr/0059-measure-the-ci-budget-after-its-implementation.md) の方法を使う。

## 参考文献

- [P1] Rust、[The Cargo Book の cargo test](https://doc.rust-lang.org/cargo/commands/cargo-test.html)、`--no-run`、`--timings`、テストターゲットの実行順。
- [P2] GitHub、[成果物によるジョブ間のデータ共有](https://docs.github.com/en/actions/tutorials/store-and-share-data)。
- [P3] GitHub、[Actions のワークフロー構文](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax)、ジョブ依存とランナーの可用性。
- [P4] GitHub、[ジョブの実行条件](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-jobs-with-conditions)、スキップの扱い。
- [S1] shem、[計測時点の CI ワークフロー](https://github.com/tett23/shem/blob/9e283e9c55b5170863743a4499399389f8193527/.github/workflows/ci.yml)。
