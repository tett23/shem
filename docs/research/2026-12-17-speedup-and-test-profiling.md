# shem のビルド、テスト、実行速度のボトルネック調査と高速化方針

## 概要

shem の高速化対象を切り分けるため、ローカル環境（Apple M1 Max、10 論理 CPU）で製品バイナリ（`release`）の実行時間と、`cargo test --locked --offline` のビルド時間および全 21 テストバイナリの実行時間を計測した。
製品バイナリ（`opt-level = 3`）による `kanikosen.pdf`（129 ページ、72 dpi PPM）の描画は `--jobs 1` で 3.62 秒、`--jobs 4` で 0.30 秒と十分高速であり、支配的なボトルネックはテストのビルド（147.58 秒）とテスト実行（21 バイナリ合計 223.2 秒）にあることを確認した。
テスト実行時間の 83.2%（185.5 秒）は `lib`（101.98 秒）、`golem_fixtures`（44.59 秒）、`golden`（38.95 秒）の上位 3 バイナリに集中しており、テスト内の並列化不足、`40x30` 経路検査や `kanikosen` 破損試験の偏り、および `[profile.test]` の `opt-level = 1` が主な原因である。

## 範囲と方法

基準コミットは `main` の `1635f7d` 前後（`ADR 0104` 受け入れおよび `ADR 0115` マージ後）とする。
計測は macOS arm64（Apple M1 Max、64 GiB、Rust 1.99.1 相当のローカルツールチェーン）でオフライン実行した。
テストビルドは `cargo test --locked --offline --no-run`、個別バイナリの実行時間は Python `subprocess` で実測し、テストケース単位の所要時間は `RUSTC_BOOTSTRAP=1 <binary> -Z unstable-options --format=json --report-time` の `exec_time` を集計した。
製品バイナリの計測には `cargo build --release --locked --offline` で生成した `target/release/shem` を用いた。

```mermaid
flowchart LR
  Build["テストビルド --no-run (147.58s)"] --> Lib["lib: 101.98s (45.7%)"]
  Build --> Golem["golem_fixtures: 44.59s (20.0%)"]
  Build --> Golden["golden: 38.95s (17.5%)"]
  Build --> Rest["残り 18 本: 37.7s (16.9%)"]
```

## 詳細

### 製品バイナリの実行速度

`kanikosen.pdf`（129 ページ）を 72 dpi の PPM へ描画した所要時間は、`--jobs 1` で `real 3.62s`（`user 0.41s`, `sys 0.07s`）、`--jobs 4` で `real 0.30s`（`user 0.45s`, `sys 0.06s`）だった。
製品のラスタライズ処理自体は `--jobs 4` で 1 秒未満に収まっており、CI 予算超過や開発サイクルの律速は製品実行速度ではない。

### テストバイナリ別の実行時間内訳

全 21 バイナリの合計実行時間は 223.2 秒だった。
上位 5 バイナリの内訳は次のとおりである。

| テストバイナリ | テスト数 | 実測時間 (秒) | 全体比率 | 主な中身 |
| --- | ---: | ---: | ---: | --- |
| `lib` | 1,061 | 101.98 | 45.7% | 単体テスト（合計 `exec_time` 629.97 秒） |
| `golem_fixtures` | 8 | 44.59 | 20.0% | Golem fixture 全ページ描画と `startxref` 再構築比較 |
| `golden` | 3 | 38.95 | 17.5% | ゴールデン PNG とハッシュ比較 |
| `system_fonts` | 24 | 9.30 | 4.2% | システムフォント代替検査 |
| `cli` | 52 | 5.51 | 2.5% | CLI 引数と診断検査 |
| 残り 16 本合計 | 76 | 22.89 | 10.3% | 各 0.23〜3.28 秒 |

### 上位 3 バイナリの重いテストケース

各バイナリ内部の `exec_time` を計測したところ、数本のテストがクリティカルパスを支配していることが分かった。

| バイナリ | テスト名 | 時間 (秒) | ボトルネックの構造 |
| --- | --- | ---: | --- |
| `lib` | `raster::outside_tests::strokes_of_paths_off_the_canvas_equal_the_reference_40x30` | 165.50 | [ADR 0109](../adr/0109-parallelize-expensive-rust-tests.md) で 3 分割した後も 40×30 群だけが突出して重い |
| `lib` | `wasm::tests::broken_pdfs_fail_without_a_panic_kanikosen` | 88.90 | 5 分割後も `kanikosen`（129 ページ）の破損群が最大負荷 |
| `lib` | `raster::outside_tests::strokes_of_paths_off_the_canvas_equal_the_reference_300x300` | 73.26 | 300×300 のキャンバス外ストローク参照比較 |
| `lib` | `raster::outside_tests::coverages_of_paths_off_the_canvas_equal_the_reference` | 35.33 | 未分割のキャンバス外カバレッジ参照比較 |
| `lib` | `png::tests::zlib_streams_are_as_before` | 33.75 | PNG zlib ストリーム回帰（未分割） |
| `lib` | `raster::outside_tests::strokes_of_small_curves_beyond_the_margin_equal_the_reference` | 27.74 | 小曲線ストローク参照比較 |
| `golem_fixtures` | `adr0062_a1_a_broken_startxref_renders_as_before` | 33.53 | 全 9 fixture（194 ページ）を `original` と `broken` で計 388 ページ単一スレッド描画 |
| `golem_fixtures` | `every_page_renders` | 17.74 | 全 9 fixture（194 ページ）を単一スレッド描画 |
| `golden` | `adr0040_a3_..._existing_images_are_unchanged` | 32.76 | 5 スレッド並列のうち `kanikosen` 129 ページ担当の 1 スレッドが律速 |

`tests/golem_fixtures.rs` と `tests/golden.rs` を合わせると、同じ `kanikosen.pdf`（129 ページ）を含む全 194 ページが 1 回の `cargo test` で合計 4 回描画されており、そのうち `golem_fixtures` の 2 テストは完全に単一スレッドで走っている。

### 高速化の方針と優先順位

以上の実測に基づき、効果が大きく副作用の少ない順に 4 つの高速化策を整理する。

| 優先順位 | 対象 | 施策案 | 期待効果（見積もり） | 必要な手続き |
| ---: | --- | --- | --- | --- |
| 1 | `golem_fixtures` と `golden` | `adr0062` と `every_page_renders` に `render_pages`（[ADR 0009](../adr/0009-render-pages-in-parallel.md)）または fixture 単位の並列化を導入し、`golden` の `kanikosen` 129 ページもページ並列化する | `golem_fixtures`（44.6s）と `golden`（39.0s）の合計 83.5 秒を約 15〜25 秒へ短縮 | テスト変更のみ（既存の不変条件と比較対象は不変） |
| 2 | `lib` の重量テスト分割 | `strokes_of_paths_..._40x30`（165.5s）、`broken_pdfs_..._kanikosen`（88.9s）、`coverages_...`（35.3s）、`zlib_streams_...`（33.8s）を [ADR 0109](../adr/0109-parallelize-expensive-rust-tests.md) と同じ決定論的シード分割でさらに細分化する | `lib` の 101.98 秒（ローカル 10 CPU）および CI（3〜4 CPU）のクリティカルパスを 30〜50% 短縮 | 新規 ADR または [ADR 0109](../adr/0109-parallelize-expensive-rust-tests.md) の後続 ADR |
| 3 | `[profile.test]` の最適化レベル | `Cargo.toml` の `[profile.test] opt-level = 1` を `opt-level = 2`（または依存と本体のみ最適化）に変えた場合のビルド時間増とテスト実行時間減のトレードオフを測る | 実行時間 223 秒の大幅短縮が見込まれる一方、コンパイル時間（147.6 秒）との差し引きで純減するか要計測 | ベンチマーク比較の後に判断 |
| 4 | テストバイナリ統合とリンク時間 | `tests/*.rs` 19 本の個別バイナリを主題ごとに統合してリンク回数を減らし、147.58 秒のビルドおよびリンク時間を短縮する | リンク時間およびテスト起動オーバーヘッドの削減 | テスト構成変更（`adr-guard` と CI テスト名の影響確認） |

## 再現と残る問い

ローカル環境で本調査を再現するコマンドは次のとおりである。

```sh
/usr/bin/time -p cargo test --locked --offline --no-run
RUSTC_BOOTSTRAP=1 <test_binary> -Z unstable-options --format=json --report-time
/usr/bin/time -p target/release/shem render --dpi 72 --format ppm --jobs 4 tests/fixtures/golem/kanikosen.pdf /tmp/out
```

残る問いは、`[profile.test]` の `opt-level = 2` 化がビルド時間の増加を含めても純減になるか（GitHub Actions の `ubuntu-24.04` および `macos-15` 環境を含む比較計測）である。

## 参考文献

- [P1] 本調査のローカル実測（`cargo test --locked --offline --no-run`、全 21 テストバイナリ個別実行、`-Z unstable-options --format=json --report-time`、`target/release/shem` 計測）、2026-12-17 実施。
- [P2] [Cargo.toml](../../Cargo.toml)、[tests/golem_fixtures.rs](../../tests/golem_fixtures.rs)、[tests/golden.rs](../../tests/golden.rs)。
- [P3] [ラスタ参照試験と Wasm 破損 PDF 試験の分割計測](2026-12-13-parallel-rust-test-comparison.md)、[ADR 0109](../adr/0109-parallelize-expensive-rust-tests.md)。
