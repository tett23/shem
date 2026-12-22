# 分版の画像の色変換を速くした前後の計測（2026-12-22）

## 概要

[ADR 0141](../adr/0141-convert-separated-image-colors-faster.md) の実装の前後で、197 MB の PDF（monet-catalog、54 ページ）の分版を比べた。
1 ページ目を 144 dpi で分版する CPU 時間は、WebAssembly（以下 wasm）の中央値で 115.2 秒から 9.7 秒になった。
変える前の 8.4 % であり、ADR の見込みの約 15 秒（約 13 %）より短い。
全 54 ページの版の値は、変える前と後、ネイティブと wasm の四つの組み合わせで一致した。

## 受けいれ条件の結果

| 条件 | 上限または期待 | 結果 |
| --- | --- | --- |
| `A3` 全ページの版の値 | 変える前と後、ネイティブと wasm で同じ | 54 ページすべてで同じ |
| `A4` 1 ページ目の変換の回数 | 672,772 回 | 672,772 回 |
| `A4` 1 ページ目の比較の回数 | 6,100,000 回以下 | 4,607,737 回 |
| `A5` 1 ページ目の CPU 時間（wasm、中央値） | 変える前の 40 % 以下 | 8.4 % |
| `A6` 1 ページ目の `shem_proof_prepare` の後の wasm のメモリ | 変える前からの増加が 40 MB 以下 | 増加は 0 MB（変える前も変えた後も 803 MB） |

`A1` と `A2` は CI のテストで確かめる。
固定した試料の期待値は変える前のコードで作り、試料だけを足したコミットの [CI](https://github.com/tett23/shem/actions/runs/50948377763) で確かめた。
この CI は rebase 前の `b788a18` で動いた。
今の履歴で対応するコミットは [`833ecf1`](https://github.com/tett23/shem/commit/833ecf176dacbb65a552e3c29c77707d7a42abac) で、ツリーは同じである。

## 環境と方法

計測には Apple M1 Max（10 コア）、macOS 27.0、Node.js 26.15.0、rustc 1.99.1（`rust-toolchain.toml` の版）を使った。
変える前は [`d8084b5`](https://github.com/tett23/shem/commit/d8084b57b7fd095ca0285537863a48b300a0c8a5)、変えた後は実装のコミット [`069bf64`](https://github.com/tett23/shem/commit/069bf64b32b63c6aa654f7c989f34213916b271b) である。
入力の PDF の SHA-256 は `84f67c2b5b27c172929755deb4038a6d307200ab88d0b1ed891aa8307e52f63f` である。

この機械ではほかの作業が動いており、1 ページ目の CPU 時間を測る各回の直前の、1 分間の負荷の平均は 275 から 359 だった。
経過時間はこの負荷で大きく変わるので、CPU 時間で比べた。
変える前と後は、同じ機械で交互に 3 回ずつ動かした。

## 1 ページ目の CPU 時間

`shem_proof_prepare` の CPU 時間と、始める前の 1 分間の負荷の平均は次のとおりである。

| 回 | 変える前（秒） | 負荷 | 変えた後（秒） | 負荷 |
| --- | ---: | ---: | ---: | ---: |
| 1 | 114.587 | 359 | 10.655 | 283 |
| 2 | 118.886 | 275 | 9.656 | 313 |
| 3 | 115.208 | 324 | 9.245 | 275 |
| 中央値 | 115.208 | | 9.656 | |

wasm のメモリは、`shem_proof_prepare` の後で、6 回とも 803 MB だった。

## 変換と比較の回数

回数は、数えるコードを足した使い捨ての複製をネイティブで動かして数えた。
変える前の値は[調査](../research/2026-12-22-separation-speed.md)による。

| ページ | 指標 | 変える前 | 変えた後 |
| --- | --- | ---: | ---: |
| 1 | 変換 | 8,624,882 | 672,772 |
| 1 | べき乗 | 25,872,408 | 2,016,283 |
| 1 | 比較 | 527,635,539 | 4,607,737 |
| 6 | 変換 | 3,953,843 | 456,253 |
| 6 | べき乗 | 23,643,953 | 2,708,013 |
| 6 | 比較 | 275,009,155 | 5,798,905 |

変えた後の変換の回数は、どちらのページでも、画像にある色の種類の数と同じである。

## 全ページの版の値

各ページの版の値の FNV-1a（64 ビット）を [hashes.txt](2026-12-22-separation-colors/hashes.txt) に置く。
変える前のネイティブ、変える前の wasm、変えた後のネイティブ、変えた後の wasm の出力が、すべてこのファイルと同じだった。

## 再現

計測用のプログラムは [2026-12-22-separation-colors](2026-12-22-separation-colors/) と、調査の [fixtures](../research/fixtures/2026-12-22-separation-speed/) にある。

```sh
B=docs/benchmarks/2026-12-22-separation-colors
F=docs/research/fixtures/2026-12-22-separation-speed
mkdir -p examples && cp $B/page_hashes.rs $F/proof_bench.rs examples/
cargo build --release --locked --example page_hashes
sh scripts/ci/build-wasm.sh shem.wasm

# 変える前の版（使い捨ての worktree で作る）
git worktree add --detach ../shem-before d8084b5
mkdir -p ../shem-before/examples && cp $B/page_hashes.rs ../shem-before/examples/
(cd ../shem-before && cargo build --release --locked --example page_hashes && sh scripts/ci/build-wasm.sh shem.wasm)

# 全ページの版の値
./target/release/examples/page_hashes monet.pdf 144 1 54 | diff - $B/hashes.txt
node $B/page_hashes.mjs shem.wasm monet.pdf 144 1 54 | diff - $B/hashes.txt

# 1 ページ目の CPU 時間とメモリ（proof_bench のページの番号は 0 から数える）
node $F/proof_bench.mjs shem.wasm monet.pdf 144 0 prepare

# 変換と比較の回数（使い捨ての複製で行う）
patch -p1 < $B/count.patch
cargo build --release --locked --example proof_bench
./target/release/examples/proof_bench monet.pdf 144 0 prepare
```

全ページの版の値は、`../shem-before` の二つのビルドでも同じように比べる。
CPU 時間は、変える前と後の `shem.wasm` で `proof_bench.mjs` を交互に 3 回ずつ動かして比べる。

## 限界

計測した入力は 1 冊だけである。
色の種類が少ない画像や、画像のないページでの速さは、別に比べていない。
変換の表が上限（2^20 色）に達する画像のメモリも測っていない。
CPU 時間にも、キャッシュの取り合いや遅いコアへの割り当てによる負荷の影響が残る。
空いた機械での値は測っていない。
