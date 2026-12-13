# CI の待ち時間、Rust の PDF 描画と RIP プレビューの計測

## 概要

2026-12-13 の計測では、直近 20 件のプルリクエストの CI の第 95 百分位が 347 秒だった。[ADR 0056](../adr/0056-budget-ci-latency.md) の 300 秒を超えた 9 件では、すべて macOS の Rust ジョブが最後に終わった。第 95 百分位に当たる試行では、ワークフローの作成から Rust ジョブの開始までに 64 秒、ジョブ自体に 283 秒かかった。

Rust の描画経路を 1 ワーカーで測ると、5 周すべてで PNG エンコードが最も時間を要した。Golem の 129 ページを 150 dpi で処理したとき、並行ビルド中は PNG エンコードの中央値が 16.85 秒、描画が 11.43 秒だった。ビルドが終わってから同じバイナリで測り直すと、PNG は 571 ms、描画は 374 ms だった。スタック採取では 3,720 標本のうち 2,075 標本に `encode_png` が含まれた。

## 測定経路

```mermaid
flowchart TD
    CI["GitHub Actions の最初の試行 20 件"] --> Job["最後の必須ジョブの完了時刻"]
    Job --> P95["第 95 百分位と Rust ジョブのステップ時間"]
    PDF["Golem の蟹工船 129 ページ"] --> Rust["Rust API を release ビルドで実行"]
    Rust --> Stages["PDF 解析・ページ読み込み・検査・描画・PNG エンコード"]
```

## CI の環境と方法

CI には [ADR 0059](../adr/0059-measure-the-ci-budget-after-its-implementation.md) の集計スクリプトを使った。2026-12-06 11:54:33 JST 以降に作られたプルリクエストの試行から、取り消しを除いた初回のうち、必須ジョブの完了時刻を取得できた最新 20 件を採った。必須ジョブの時刻またはチェックの欠落は 0 件だった。この 20 件の第 95 百分位は、所要時間の昇順で 19 番目に当たる。

### CI の計測値

開始前はワークフロー作成から最後の必須ジョブの開始まで、実行はそのジョブの開始から完了までを表す。開始前の秒数には依存ジョブの完了を待つ時間も入り得る。

| 試行 | 所要時間 (秒) | 最後の必須ジョブ | 開始前 (秒) | 実行 (秒) |
| --- | ---: | --- | ---: | ---: |
| 49071209030 | 278 | `rust (macos-15)` | 13 | 265 |
| 49059219738 | 30 | `adr` | 26 | 4 |
| 49054027028 | 347 | `rust (macos-15)` | 64 | 283 |
| 48455619945 | 271 | `rust (macos-15)` | 13 | 258 |
| 48454268499 | 66 | `adr` | 61 | 5 |
| 48453436416 | 327 | `rust (macos-15)` | 15 | 312 |
| 48453292319 | 318 | `rust (macos-15)` | 19 | 299 |
| 48447050514 | 310 | `rust (macos-15)` | 12 | 298 |
| 48446281964 | 271 | `rust (macos-15)` | 13 | 258 |
| 48444459326 | 28 | `adr` | 23 | 5 |
| 48444218861 | 28 | `adr` | 24 | 4 |
| 48442756285 | 336 | `rust (macos-15)` | 17 | 319 |
| 48438846352 | 489 | `rust (macos-15)` | 18 | 471 |
| 48435926109 | 32 | `adr` | 28 | 4 |
| 48427467950 | 34 | `adr` | 31 | 3 |
| 48427063727 | 38 | `adr` | 36 | 2 |
| 48425422251 | 302 | `rust (macos-15)` | 14 | 288 |
| 48424205713 | 37 | `adr` | 30 | 7 |
| 48363367772 | 305 | `rust (macos-15)` | 12 | 293 |
| 48361980384 | 302 | `rust (macos-15)` | 12 | 290 |

最も時間がかかった 3 件では、いずれも `cargo test --locked` が Rust ジョブで最も長いステップだった。このステップにはテスト用のビルドとテストの実行が含まれる。ステップの開始・完了時刻で測ったため、二つの内訳はこの表から求められない。

| macOS の Rust ジョブ | ジョブ実行 (秒) | Clippy (秒) | `cargo test --locked` (秒) | キャッシュの復元ステップ (秒) | 保存ステップ (秒) |
| --- | ---: | ---: | ---: | ---: | ---: |
| [48438846352](https://github.com/tett23/shem/actions/runs/48438846352/job/148784932705) | 471 | 18 | 350 | 40 | 31 |
| [49054027028](https://github.com/tett23/shem/actions/runs/49054027028/job/150889624194) | 283 | 11 | 223 | 1 | 27 |
| [48442756285](https://github.com/tett23/shem/actions/runs/48442756285/job/148798542393) | 319 | 17 | 238 | 20 | 19 |

同じ 3 件のジョブログで、Cargo が出したテスト用ビルドの所要時間と、ライブラリの単体テストの所要時間を読んだ。いずれもテスト用ビルドのほうが、ステップ全体の時間の半分以上を占めた。

| 試行 | テスト用ビルド (秒) | ライブラリの単体テスト (秒) | `tests/golden.rs` (秒) | `tests/golem_fixtures.rs` (秒) |
| --- | ---: | ---: | ---: | ---: |
| 48438846352 | 200 | 113.60 | 14.57 | 9.36 |
| 49054027028 | 118 | 78.70 | 10.96 | 6.08 |
| 48442756285 | 136 | 74.59 | 10.13 | 6.95 |

### CI の手順

```sh
sh scripts/ci/ci-latency.sh collect tett23/shem > ci-records.json
sh scripts/ci/ci-latency.sh summary ci-records.json
sh scripts/ci/ci-latency.sh percentile ci-records.json
gh api 'repos/tett23/shem/actions/runs/49054027028/attempts/1/jobs?per_page=100' \
  --jq '.jobs[] | select(.name == "rust (macos-15)") | .steps'
```

集計対象は GitHub Actions の実行が進むと変わる。上の表にこの計測で使った試行 ID と秒数を残した。

## Rust の環境と方法

基準は shem の `2e936e9ea9b42d457b73c2968de1374043a90e93`。Apple M1 Max（10 コア、64 GB）の macOS 27.0（26A428、arm64）で Rust 1.100.0 を使い、`release` プロファイルに行番号のデバッグ情報を加えてビルドした。入力は [Golem の『蟹工船』の fixture](../../tests/fixtures/golem/kanikosen.pdf) で、SHA-256 は `6dc0d3fdff93f89c436a3764be91e0385993d740c5b2c3198e6ced5918fc192c`。毎回 129 ページを 150 dpi、1 ワーカーで処理した。

`std::time::Instant` で、`Document::parse`、`Document::pages` とセッション作成、`Session::check_pages`、`Session::render_pages` の経過時間を測った。描画中はページごとの `encode_png` も測り、その合計を描画時間から引いた。PDF は計測前にメモリに読み、PNG もメモリに生成した。各周で文書とセッションを作り直し、最初の 1 周をウォームアップとした。

### Rust の計測値

表の値はミリ秒。全周で 129 ページ、PNG は合計 23,409,948 バイトだった。各周で全体に占める PNG エンコードの比率の中央値は 59.6% だった。

| 周 | PDF 解析 | ページ読み込みと準備 | 検査 | 描画 | PNG エンコード | 全体 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0（ウォームアップ） | 0.778 | 337.094 | 3,005.714 | 22,636.881 | 39,239.499 | 65,219.967 |
| 1 | 1.006 | 108.137 | 2,596.604 | 22,251.719 | 37,832.797 | 62,790.262 |
| 2 | 0.662 | 540.237 | 1,959.533 | 17,582.567 | 27,228.008 | 47,311.007 |
| 3 | 0.325 | 450.523 | 1,292.698 | 11,426.621 | 14,335.015 | 27,505.182 |
| 4 | 12.472 | 15.563 | 824.747 | 8,182.990 | 13,784.423 | 22,820.195 |
| 5 | 5.903 | 453.822 | 1,956.606 | 9,010.556 | 16,852.840 | 28,279.728 |
| 1〜5 の中央値 | 1.006 | 450.523 | 1,956.606 | 11,426.621 | 16,852.840 | 28,279.728 |

計測中は同じホストで複数の Rust ビルドが動いており、全体の経過時間は 22.82〜62.79 秒にばらついた。この結果で比較できるのは同じ周で測った工程の時間である。ホストを占有できる条件での処理時間と、他の入力や解像度での内訳は未計測である。並行ビルドの終了後に同じ条件で再計測した結果を後述する。

### Rust の手順

次のコマンドで、計測対象のコミットをチェックアウトしたディレクトリの外へ、行番号情報付きのライブラリをビルドする。計測プログラムを `"$profile_dir/measure.rs"` として保存してから実行する。

```sh
profile_dir=$(mktemp -d)
CARGO_TARGET_DIR="$profile_dir/target" CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \
  cargo +1.100.0 build --release --locked --offline
rustc +1.100.0 --edition=2024 -O -C debuginfo=1 \
  --extern shem="$profile_dir/target/release/libshem.rlib" \
  "$profile_dir/measure.rs" -o "$profile_dir/measure"
"$profile_dir/measure" tests/fixtures/golem/kanikosen.pdf 5
```

<details>
<summary>計測プログラム</summary>

```rust
use shem::{pdf::Document, png::encode_png, render::Session};
use std::{
    convert::Infallible,
    hint::black_box,
    num::NonZeroUsize,
    sync::Mutex,
    time::{Duration, Instant},
};

fn main() {
    let mut args = std::env::args().skip(1);
    let data = std::fs::read(args.next().unwrap()).unwrap();
    let rounds: usize = args.next().unwrap().parse().unwrap();
    let jobs = NonZeroUsize::MIN;
    println!("run,parse_ms,pages_ms,check_ms,render_ms,png_ms,total_ms,pages,png_bytes");
    for round in 0..=rounds {
        let start = Instant::now();
        let doc = Document::parse(black_box(&data)).unwrap();
        let parsed = Instant::now();
        let pages = doc.pages().unwrap();
        let session = Session::from_pages(&doc, &pages, 150);
        let indices: Vec<_> = (0..pages.len()).collect();
        let ready = Instant::now();
        session.check_pages(&indices, jobs).unwrap();
        let checked = Instant::now();
        let totals = Mutex::new((Duration::ZERO, 0));

        session.render_pages(&indices, jobs, |_, canvas| {
            let encode_start = Instant::now();
            let size = black_box(encode_png(canvas)).len();
            let elapsed = encode_start.elapsed();
            let mut totals = totals.lock().unwrap();
            totals.0 += elapsed;
            totals.1 += size;

            Ok::<_, Infallible>(())
        }).unwrap();
        let end = Instant::now();
        let (png, bytes) = totals.into_inner().unwrap();

        let millis = |duration: Duration| duration.as_secs_f64() * 1000.0;
        println!(
            "{round},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{bytes}",
            millis(parsed - start),
            millis(ready - parsed),
            millis(checked - ready),
            millis(end - checked - png),
            millis(png),
            millis(end - start),
            pages.len(),
        );
    }
}
```

</details>

### 並行ビルドの終了後に再計測

この作業の Rust ビルドを終えてから、同じ未署名の計測用バイナリを同じ引数で実行した。入力と全周の出力バイト数は初回と一致した。全体の中央値は 1,005 ms で、全体に占める PNG エンコードの比率の中央値は 57.1% だった。

| 周 | PDF 解析 | ページ読み込みと準備 | 検査 | 描画 | PNG エンコード | 全体 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0（ウォームアップ） | 2.062 | 9.840 | 54.917 | 371.457 | 571.366 | 1,009.641 |
| 1 | 0.099 | 7.901 | 49.839 | 373.053 | 570.488 | 1,001.381 |
| 2 | 0.091 | 7.992 | 49.503 | 377.064 | 570.219 | 1,004.869 |
| 3 | 0.072 | 7.731 | 48.776 | 373.994 | 575.215 | 1,005.789 |
| 4 | 0.088 | 7.791 | 47.880 | 369.130 | 571.418 | 996.308 |
| 5 | 0.080 | 7.766 | 48.290 | 375.595 | 574.271 | 1,006.002 |
| 1〜5 の中央値 | 0.088 | 7.791 | 48.776 | 373.994 | 571.418 | 1,004.869 |

### スタックサンプリング

過去の Linux 計測では `perf record` を使っていた。macOS では最初の `sample` が `pid_for_task` で失敗し、Instruments の Time Profiler は記録を開始したが出力を確認できなかった。計測用バイナリの複製だけをデバッグ用に署名して再実行すると、`sample` がスタックを取得できた。

間隔 2 ms を指定し、処理の繰り返し中に 10 秒間採取した。メインスレッドで得た 3,720 標本のうち、呼び出し元も含めて `shem::png::encode_png` が現れたのは 2,075 標本（55.8%）だった。下表は最上位フレームの回数で、サンプリングの比率は経過時間の計測とは別に扱う。

| 最上位フレーム | 標本数 |
| --- | ---: |
| `shem::png::zlib` | 1,475 |
| `shem::raster::render_row_piece` | 381 |
| `shem::raster::Canvas::fill` | 328 |
| `shem::png::choose_kind` | 230 |
| `shem::png::match_length` | 156 |

同じバイナリを使って macOS で再現するには、上の手順のあとに次を実行する。

```sh
cp "$profile_dir/measure" "$profile_dir/measure-sample"
cat > "$profile_dir/debug.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>com.apple.security.get-task-allow</key><true/></dict></plist>
PLIST
codesign --force --sign - --entitlements "$profile_dir/debug.plist" "$profile_dir/measure-sample"
"$profile_dir/measure-sample" tests/fixtures/golem/kanikosen.pdf 30 > "$profile_dir/sample-stages.csv" &
sample_target_pid=$!
sleep 1
sample "$sample_target_pid" 10 2 -file "$profile_dir/stack.txt"
kill "$sample_target_pid" 2>/dev/null || true
wait "$sample_target_pid" 2>/dev/null || true
```

## RIP プレビューの計測

shem の `ba08a461ccbccbc0b9df81de825cd077386a3b16` を Chrome 158 のヘッドレス実行で測った。WebGL2 のレンダラーは ANGLE と SwiftShader で、シェーダーもソフトウェアで処理する構成だった。

平面プレビューでは、8 × 4 画素の分版を保持し、K 版の表示を切り替える操作を各経路で 9 回ずつ測った。CPU で確定画素を作る経路と WebGL2 で概算する経路について、表示の更新を呼び出してから `gl.finish()` が返るまでを `performance.now()` で測った。高さ面は 5 × 4 の曲率を持つ試料をタイルで描き、正面と斜視を 9 回切り替えて同じ方法で測った。画素の読み戻しは、時間の測定とは別に行った。

| 操作 | 経過時間 |
| --- | ---: |
| 平面プレビューの WebGL2 概算の初回 | 96.8 ms |
| 版切り替えの中央値、CPU で確定画素を作る経路 | 0.2 ms |
| 版切り替えの中央値、WebGL2 で概算する経路 | 0.2 ms |
| 高さ面の初回描画 | 19.4 ms |
| 高さ面の視点更新の中央値 | 0.1 ms |

曲率を持つ高さ面では、タイル分割の有無で RGBA がバイト一致した。分版の呼び出しは 1 回で、表示の操作と WebGL2 のコンテキスト喪失の後も、4 版の画素と確定 PNG 213 バイトが一致した。同じ PDF を `shem rip` でブラウザ試験の前後に処理し、4 版の TIFF もバイト一致した。

### Apple M1 Max の GPU

同じ macOS の Chrome 158.0.8127.108 を、一時プロファイルと `--headless --use-angle=metal` で起動した。試験で取得した WebGL2 のレンダラーは `ANGLE (Apple, ANGLE Metal Renderer: Apple M1 Max, Unspecified Version)` だった。3 回ともプロファイルを作り直し、各回で K 版と高さ面を前節と同じ手順で計測した。表の各時間はミリ秒。

| 回 | 平面の WebGL2 初回 | 版切り替えの中央値 CPU | 版切り替えの中央値 WebGL2 | 高さ面の初回 | 視点更新の中央値 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 447.6 | 0.3 | 0.3 | 12.4 | 0.1 |
| 2 | 114.6 | 0.3 | 0.3 | 18.2 | 0.2 |
| 3 | 124.6 | 0.3 | 0.3 | 23.6 | 0.2 |

別の回では、同じブラウザ試験の `settings` に、全版表示と C、M、Y、K のいずれかを隠す五つの状態を渡し、CPU と WebGL2 で同じ順序に 21 回ずつ切り替えた。各経路で更新直後の `gl.finish()` までを計測した。初回は CPU が 0.5 ms、続けて測った WebGL2 が 114.2 ms で、更新時間の中央値は両方 0.3 ms だった。初回の順序を変えた場合は計測していない。

すべての回で PDF を開いて分版したのは最初の一度だった。版切り替えと高さ面の回転後に分版の呼び出しは増えず、4 版の標本と確定 PNG 213 バイトはコンテキスト喪失後も一致した。この試行は小さな試料での WebGL2 描画と更新時間を測る。接続中の物理ディスプレイの Display P3 の発色は未確認である。

## 参考文献

- CI の対象と集計規則。決定を記録した [ADR 0056](../adr/0056-budget-ci-latency.md) と [ADR 0059](../adr/0059-measure-the-ci-budget-after-its-implementation.md)、この計測で使った [集計スクリプト](https://github.com/tett23/shem/blob/2e936e9ea9b42d457b73c2968de1374043a90e93/scripts/ci/ci-latency.sh)。
- Rust で測った経路。[描画 CLI](https://github.com/tett23/shem/blob/2e936e9ea9b42d457b73c2968de1374043a90e93/src/cli.rs#L271) と [PNG エンコード](https://github.com/tett23/shem/blob/2e936e9ea9b42d457b73c2968de1374043a90e93/src/png.rs#L796)、[PNG の zlib 圧縮](https://github.com/tett23/shem/blob/2e936e9ea9b42d457b73c2968de1374043a90e93/src/png.rs#L647)。
- 以前の Linux のプロファイリング手順。[ADR 0014](../adr/0014-thread-workspaces-and-faster-check-and-fill.md) と [ADR 0015](../adr/0015-faster-png-render-and-decoding.md)。
- RIP の [ブラウザ試験](https://github.com/tett23/shem/blob/ba08a461ccbccbc0b9df81de825cd077386a3b16/wasm/relief_browser_test.ts#L144)（`ba08a46`）。
