# ADR 0083: JBIG2 の復号の仕事に上限を置く

Status: accepted-pending

## 文脈

[ADR 0081](0081-coverage-guided-fuzzing.md) の試しの fuzzing で、30 バイトの JBIG2 のデータが、`jbig2::decode` に 81 秒かかる入力として見つかった。
[ADR 0081](0081-coverage-guided-fuzzing.md) は、この入力を直すのを後の ADR に回した。
[ADR 0081](0081-coverage-guided-fuzzing.md) の実装は、この入力と、その後の fuzzing で見つかった二つの遅い入力を、`jbig2` のターゲットの形（先頭の 2 バイトが `JBIG2Globals` の長さ）で `tests/fixtures/fuzz-pending/jbig2/` に置いた。
三つは、`slow-data.bin`（32 バイト。試しの入力の頭に `00 00` を付けたもの）、`slow-globals.bin`（30 バイト）、`slow-ci.bin`（43 バイト）である。
この ADR がその後の ADR である。
「調査した事項」で中身を調べたのは、試しの入力（`slow-data.bin`）だけである。

[ADR 0070](0070-jbig2-decoder.md) は、JBIG2 の大きさ（記号の数、記号の画素、画像のバイト数、参照の鎖の長さ）に上限を置いた。
しかし、復号の仕事（算術符号の復号の回数、行や格子のループの回数、重ねる画素の数）には上限が無い。
そのため、小さなデータが、大きさの上限の中で長い時間を使える。
これは、[ADR 0021](0021-limits-on-hostile-input.md)、[ADR 0030](0030-limits-on-forms-clips-and-jpeg-scans.md)、[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) と同じ脅威である。

## 調査した事項

確かめた shem は main の 2d9b5d1 である。
時間は release のビルドで測ったが、測った間の機械の load average は 216 で、時間は目安である（同じストリームを二度測ると 1.24 秒と 1.09 秒だった）。
回数（算術符号の復号の回数、行の回数、画素の数）は、機械の負荷によらない。
回数は、`src/mq.rs` の `Decoder::decode` と、`src/jbig2/generic.rs` の二つの行のループに数えるカウンタを足した、作業用の写しで数えた。

### 遅い入力の中身

- セグメントは一つで、型 0（記号の辞書）、データの長さ 14 である。
  辞書のフラグは算術符号、template 1 で、新しい記号の数は 127,897（2^20 の上限の中）である。
  算術符号の復号器に渡るデータは `32 00` の 2 バイトだけである。
- 算術符号の復号器は、データの終わりより先を 0xFF として読む（[src/mq.rs L105-L107](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/mq.rs#L105-L107)）。
  そのため、2 バイトのデータから、記号の幅と高さと画素を、上限に当たるまで復号し続ける。
- release のビルドでは、5.96 秒の後に `JBIG2 data too large` のエラーで終わった。
  その間に、記号 142 個（最大の幅 455,114、最大の高さ 17）を一般の領域の手続きで復号し、復号した画素は 536,199,414 個だった。
  ビットマップのバイト数は 67,026,121 で、ページのほかの画像の予算（2^26 バイト、[src/jbig2.rs L50-L62](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2.rs#L50-L62)）を使い切った所で止まった。
- fuzz のビルド（デバッグの表明と AddressSanitizer つき）の 81 秒は、同じ仕事に、その重さが加わったものである。

### 仕事が何に比例するか

- 予算は、ビットマップを作るときに `stride × height` バイトを引く（[src/jbig2/bitmap.rs L68-L73](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/bitmap.rs#L68-L73)）。
  一般の領域は、1 画素につき算術符号の復号を 1 回行う（[src/jbig2/generic.rs L108-L131](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/generic.rs#L108-L131)）。
  1 バイトは 8 画素なので、予算の 2^26 バイトは、2^29 回の復号を許す。
- 一般の領域（型 36、template 0）の時間は、画素の数に比例した。
  4096 × 4096 で 0.46 秒、8192 × 8192 で 2.05 秒、16384 × 16384 で 6.8 秒、32768 × 16384（2^29 画素、予算ちょうど）で 10.7 秒だった。
- 幅が 0 の領域は、バイトが 0 なので予算を引かない。
  記号と文字の領域の画素の上限（幅 × 高さ ≦ 2^24、[src/jbig2/symbol.rs L138-L141](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/symbol.rs#L138-L141)、[src/jbig2/text.rs L127-L132](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/text.rs#L127-L132)）も、0 なので通る。
  それでも、行のループと、行ごとの TPGDON の復号（[src/jbig2/generic.rs L112-L121](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/generic.rs#L112-L121)）と TPGRON の復号（[同 L218-L224](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/generic.rs#L218-L224)）は回る。
  - 型 36、幅 0、TPGDON の 39 バイトのデータは、高さ 2^24 で 0.15 秒、2^28 で 4.7 秒、0xFFFFFFFF で 50.7 秒かかった。
  - 型 42（精細化）、幅 0、TPGRON の 65 バイトのデータは、高さ 0xFFFFFFFF で 14.1 秒かかった。
  - 高さ 2^28 の同じセグメントを三つ並べると、時間はほぼ三倍になった。
    セグメントの数に上限は無い。
- ハーフトーンの領域は、格子のセル一つごとに、パターン（最大 255 × 255 画素）を `compose` で重ねる（[src/jbig2/halftone.rs L133-L142](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/halftone.rs#L133-L142)、[src/jbig2/bitmap.rs L127-L145](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/bitmap.rs#L127-L145)）。
  この重ねは算術符号の復号をしない。
  パターンが一つなら、格子の復号もしない。
  予算はセル一つにつき 1 ビットだけを引く（[src/jbig2/halftone.rs L67](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/halftone.rs#L67)）。
  - 255 × 255 のパターン一つの辞書と、256 × 256 の中間のハーフトーンの領域を持つ 68 バイトのデータを `limit` 1 で復号すると、格子 16 × 16 で 0.059 秒、64 × 64 で 0.88 秒、128 × 128 で 3.57 秒かかった。
    時間はセルの数に比例した。
  - 格子の幅 0、高さ 0xFFFFFFFF、パターン一つでは、`limit` 1 で 3.02 秒かかった。
- `compose` の外側の行のループは、重ねる列が空でも回る。
  このループには、Huffman の記号の辞書から切り出した幅 0 の記号、文字の領域に置いた幅 0 の記号、高さの大きなページに重ねる領域から届く（時間は測っていない）。
- 記号の参照を集める `State::symbols` は、参照するセグメントの記号をすべて集めてから、記号の数の上限と比べる（[src/jbig2.rs L290-L299](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2.rs#L290-L299)）。
  参照は、同じセグメントを重ねて並べてよい。
  そのため、記号 2^20 個の辞書を N 回参照すると、比べる前に N × 2^20 個を集める（コードを読んだ結論で、時間は測っていない）。

### PDF からの経路

- `limit` の引数は、ページの画像だけを抑える。
  記号、領域、パターンは、`limit` と関係の無い固定の予算 2^26 バイトから引く。
- PDF の画像では、`limit` は画像の標本のバイト数（`ceil(Width × 成分の数 × BitsPerComponent / 8) × Height`）である（[src/picture.rs L350-L354](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/picture.rs#L350-L354)）。
  JBIG2 が最後のフィルタなら、それがそのまま `jbig2::decode` に渡る（[src/pdf/filter.rs L581-L599](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/pdf/filter.rs#L581-L599)）。
- 遅い入力を `limit = 1` で復号しても、6.30 秒かかった。
  記号の辞書と中間の領域は、ページの情報なしで復号されるので、1 × 1 の画像からでも同じ仕事に届く。
- 算術符号の復号器 `mq::Decoder` は、JPEG 2000 と共有している（仕様書の JBIG2 の節）。
  一度の `jbig2::decode` の中で、`Decoder` はセグメントごとに作られ、Huffman の文字の領域では精細化のたびに作り直される（[src/jbig2/text.rs L147](https://github.com/tett23/shem/blob/2d9b5d19cbc44a5becab3016904b6bf6231f8908/src/jbig2/text.rs#L147)）。

### 実際のストリームの仕事

ここでの仕事は、算術符号の復号の回数と、`generic.rs` の二つの行のループの回数（TPGDON と TPGRON で飛ばした行、幅 0 の行を含む）の和である。
比を、仕事をページの画素の数（ページの情報の幅 × 高さ）で割った値とする。
MMR と Huffman の符号の行と、`compose` で重ねた画素は数えていない。

- mozilla/pdf.js の commit `3b2422eb363d4e7fcfb733f851bb3d7d4e57837b` の `test/pdfs/` で `JBIG2Decode` を含む 104 個の PDF から、ストリームと `JBIG2Globals` を取り出し、`limit = ceil(W/8) × H` で `jbig2::decode` に渡した。
  113 本のうち 107 本が復号でき、比は最小 0、中央値 0.488、最大 4.103 だった。
- 比の最大は、`bitmap-composite-and-xnor-refine`（ページの画素 159,600、復号 651,174 回、行 3,738）の 4.103 だった。
  比が 2 以上の 10 本は、どれも精細化を使う合成の試験の画像だった。
  精細化は、一般の領域で復号した画素を、もう一度復号するためである。
- 実際のスキャンの文書（`issue12963` の 8 本、2480 × 3506）は、どれも比が 1.000 だった。
- shem のテストのストリーム（`adr0070` のテストの 110 回の呼び出し）の比の最大は 2.000 で、1 画素の一般の領域（復号 1 回、行 1 回）だった。

### ほかの実装

- pdfium（commit `a84323421e94f484faca52dd9d027934eba42ab8`）は、算術符号の復号器がデータの終わりを越えると印を立てる（[JBig2_ArithDecoder.cpp L110-L112](https://github.com/chromium/pdfium/blob/a84323421e94f484faca52dd9d027934eba42ab8/core/fxcodec/jbig2/JBig2_ArithDecoder.cpp#L110-L112)）。
  一般の領域は、画素と行ごとにその印を見て、立っていれば失敗を返す（[JBig2_GrdProc.cpp L121、L143](https://github.com/chromium/pdfium/blob/a84323421e94f484faca52dd9d027934eba42ab8/core/fxcodec/jbig2/JBig2_GrdProc.cpp#L121-L143)）。
  画像の幅と高さは 1 から 65535 までに限る（[JBig2_Image.cpp L103-L104](https://github.com/chromium/pdfium/blob/a84323421e94f484faca52dd9d027934eba42ab8/core/fxcodec/jbig2/JBig2_Image.cpp#L103-L104)）。
- jbig2dec（commit `27817ffbb6aa4ba9d3ef4601538c1f83a74de5b9`）は、幅か高さが 0 の画像を致命的なエラーにする（[jbig2_image.c L40-L43](https://github.com/ArtifexSoftware/jbig2dec/blob/27817ffbb6aa4ba9d3ef4601538c1f83a74de5b9/jbig2_image.c#L40-L43)）。
  算術符号の復号器はデータの終わりの後も読み続け（[jbig2_arith.c L164-L171](https://github.com/ArtifexSoftware/jbig2dec/blob/27817ffbb6aa4ba9d3ef4601538c1f83a74de5b9/jbig2_arith.c#L164-L171)）、仕事の上限は持たない。

## 実装すること

### 仕事

`jbig2::decode` の一度の呼び出し（`JBIG2Globals` とページのデータの両方）について、**仕事**を一つの数で数える。
数は呼び出しの中のすべての手続きで共有し、手続きの間で引き継ぐ。
仕事に足すのは、次の五つである。

| 何 | 足す量 | 足す時 |
|---|---|---|
| JBIG2 の算術符号の復号 | 1 回につき 1 | 復号の前 |
| `generic::decode` と `generic::refine` の行（どの手続きから呼ばれても。飛ばす行と幅 0 の行を含む） | 1 行につき 1 | 行の頭 |
| MMR の一般の領域 | 領域の高さ | 復号の前 |
| `compose` | 重ねる行の数 × (1 + 重ねる列の数) | 重ねる前 |
| ハーフトーンの格子（グレースケールの格子の復号と、パターンを置くループのそれぞれ） | 格子の高さ × (1 + 格子の幅) | ループの前 |

- 算術符号の復号は、JBIG2 の側の包みで数える。
  `src/mq.rs` は変えず、JPEG 2000 の復号は変わらない。
- 仕事を足すと上限を超えるときは、その仕事をせずに、今の上限のエラーと同じ `JBIG2 data too large` のエラーを返す。
  上限ちょうどまでは仕事をする。

### 仕事の上限

- 上限は `min(64 × limit + 2^20, 2^30)` とする。
  `limit` は `jbig2::decode` の引数（ページの画像のバイト数の上限）である。
  式は `u64` の飽和の演算で求め、wasm32 の 32 ビットの `usize` でもあふれさせない。
- 上限を求める関数 `work_limit(limit)` を内部の関数として置き、テストから呼べるようにする。

### 上限の値の根拠

- ページの画素の数は `8 × limit` 以下である。
  1 画素は 1 ビットで、各行は `ceil(幅 / 8)` バイトなので、幅 × 高さ ≦ 8 × バイト数 ≦ 8 × limit となる。
- `64 × limit` は、ページの画素の数の 8 倍以上であり、実際のストリームの比の最大 4.103 の約 2 倍の余裕を持つ。
  ただし、この比は `compose` と MMR の仕事を含まない（「調査した事項」）。
  実装のプルリクエストで、同じ 107 本の比を、この ADR の数え方で測り直して書く。
- `2^20` は、小さな画像（1 × 1 など）でも、ページの情報の前の記号の辞書を少し復号できるための余地である。
- `2^30` は、`limit` が大きいとき（16,760,833 バイト以上）の上限である。
  上限ちょうどの仕事の時間は、「調査した事項」の数から外挿すると、release で約 20 秒になる（推定）。
  この時間に届くのは、画素 1.3 × 10^8 以上の画像を名乗る PDF だけである。

### 記号の参照を集める上限

- `State::symbols` は、集める途中で記号の数が 2^20（[ADR 0070](0070-jbig2-decoder.md) の記号の数の上限）を超えた時点で、集めるのをやめ、`JBIG2 data too large` のエラーを返す。

### fuzz のターゲット

- [ADR 0081](0081-coverage-guided-fuzzing.md) の `jbig2` のターゲットは、`limit` に 2^26 を渡す。
  この上限のもとでは仕事の上限は 2^30 で、遅い入力（仕事 5.4 × 10^8）は止まらない。
- そこで、`jbig2` のターゲットの `limit` を 2^16 にする。
  仕事の上限は 2^22 + 2^20 = 5,242,880 になる。
  大きな画像の仕事は、`render` のターゲットが PDF の `Width` と `Height` を通して試す。

### 遅い入力

- `tests/fixtures/fuzz-pending/jbig2/` の三つの入力を、`tests/fixtures/fuzz/jbig2/` に移す。
  [ADR 0081](0081-coverage-guided-fuzzing.md) の退行のテストが、それを読む。
- ロードマップの「JBIG2 の遅い入力」の項目を消す。
- [ADR 0081](0081-coverage-guided-fuzzing.md) の `I2` は、`jbig2` をこの ADR の実装まで条件から外している。
  この ADR を実装したら、`jbig2` も `I2` に入る。

### 文書とステータス

- 仕様書の JBIG2 の上限の段に、仕事の上限と、その数え方を足し、この ADR にリンクする。
- 仕様書の fuzzing の節の `jbig2` のターゲットの `limit` を 2^16 に直す。
- 採択の後に、[ADR 0081](0081-coverage-guided-fuzzing.md) のステータスに、`{"part":"ターゲットの表の jbig2 の行","by":["docs/adr/0083-bound-jbig2-decoding-work.md"],"kind":"replace"}` を記録する。
  [ADR 0081](0081-coverage-guided-fuzzing.md) は `accepted` なので、`superseded` にする。

## 実装しないこと

- 算術符号の復号器がデータの終わりを越えたときに止めること（pdfium の形）。
  データの終わりで止めない符号化器の出力を、どこまで越えてよいかを確かめていないためである。
- 幅か高さが 0 の領域と記号をエラーにすること（jbig2dec の形）。
  規格が 0 を許すかを確かめておらず、仕事の上限で時間は抑えられるためである。
- Huffman の符号の仕事の上限。
  Huffman の復号はデータを 1 ビット以上読んで進むので、仕事はデータの長さに比例すると考える（未確認）。
  [ADR 0081](0081-coverage-guided-fuzzing.md) の fuzzing で確かめ続ける。
- ページ一枚の描画の時間の上限。
  [ADR 0021](0021-limits-on-hostile-input.md) と同じく、呼び出し側に任せる。

## 不変条件

- `I1`: どの入力でも、`jbig2::decode` の一度の呼び出しの仕事は、`work_limit(limit)` を超えない。
  仕事を足すと超えるときは、その仕事をせずに `JBIG2 data too large` のエラーを返す。
- `I2`: 仕事が上限以下のストリームの出力は、この ADR の前と同じである。
- `I3`: 幅か高さが 0 の領域、記号、格子も、表の量を仕事に足す。
- `I4`: 記号の参照を集めるとき、集めた数は 2^20 を超えない。
- `I5`: JPEG 2000 の復号の出力とエラーは、この ADR の前と同じである。
- `I6`: `work_limit(limit)` は、`limit` のどの値でも `min(64 × limit + 2^20, 2^30)` を、あふれずに返す。

| 入力 | 期待 | 不変条件 |
|---|---|---|
| `work_limit(0)` | 2^20 | `I6` |
| `work_limit(16,760,832)` | 1,073,741,824（2^30 ちょうど） | `I6` |
| `work_limit(16,760,833)` | 2^30 | `I6` |
| `work_limit(usize::MAX)` | 2^30 | `I6` |
| `tests/fixtures/fuzz-pending/jbig2/` の三つの入力のそれぞれ、`limit` 2^16 | 仕事は上限以下（`slow-data.bin` は `JBIG2 data too large` のエラー） | `I1` |
| 同じ入力、`limit` 1 | 同上 | `I1` |
| 型 36、幅 0、TPGDON、高さ 0xFFFFFFFF の中間の領域、`limit` 1 | 同上 | `I1`、`I3` |
| 幅 0 のページの情報の後に、型 42、幅 0、TPGRON、高さ 0xFFFFFFFF の、参照の無い直接の精細化の領域、`limit` 1 | 同上 | `I1`、`I3` |
| 255 × 255 のパターン一つの辞書と、格子 128 × 128 の中間のハーフトーンの領域、`limit` 1 | 同上 | `I1`、`I3` |
| パターン一つの辞書と、格子の幅 0、高さ 0xFFFFFFFF のハーフトーンの領域、`limit` 1 | 同上 | `I1`、`I3` |
| 記号 2^20 個の辞書を 2 回参照する文字の領域 | `JBIG2 data too large` のエラー | `I4` |
| 仕事がちょうど上限になる一般の領域 | 今までどおり復号する | `I1`、`I2` |
| 仕事が上限を 1 超える一般の領域 | `JBIG2 data too large` のエラー | `I1` |
| `adr0070` のテストのストリーム | 今までと同じ出力 | `I2` |
| `tests/fixtures/jpx/` の JPEG 2000 | 今までと同じ出力 | `I5` |

## 受けいれ条件

- `A1`: [ADR 0081](0081-coverage-guided-fuzzing.md) の `jbig2` のターゲット（`limit` 2^16）を、遅い入力を種に加えて 10 分走らせ、時間切れが無い。
- `A2`: pdf.js の commit `3b2422eb363d4e7fcfb733f851bb3d7d4e57837b` の `test/pdfs/` の JBIG2 のストリームのうち、この ADR の前に復号できた 107 本が、同じ出力のまま復号できる。
  あわせて、この ADR の数え方での比の最大を記録する。

## テスト設計

- 仕事の数を返す内部の関数（`jbig2::decode` と同じ引数を取り、結果と仕事の数を返す）を置く。
  上限を引数に取る形も置き、テストから小さな上限で確かめられるようにする。
- 実装の前の失敗は、この内部の関数が無いことと、遅い入力と幅 0 の領域で時間がかかることで確かめる。
  時間はテストの判定に使わない。
- `adr0083_i6_work_limit` は、表の `work_limit` の四行を確かめる。
- `adr0083_i1_the_fuzzed_inputs_stay_within_the_limit` は、三つの遅い入力を `limit` 2^16 と 1 で復号し、仕事が上限以下であることと、`slow-data.bin` が `JBIG2 data too large` になることを確かめる。
- `adr0083_i1_i3_zero_width_regions_count_their_rows` は、表の型 36 と型 42 の行を確かめる。
- `adr0083_i1_i3_halftone_cells_count` は、表のハーフトーンの二行を確かめる。
- `adr0083_i4_symbol_references_stop_at_the_limit` は、表の記号の参照の行を確かめる。
- `adr0083_i1_i2_work_at_the_limit` は、上限を引数に取る形で、仕事がちょうど上限の一般の領域が復号でき、1 超えるとエラーになることを確かめる。
- `I2` は今ある `adr0070` のテストを、`I5` は今ある JPEG 2000 のテストを、変えずに通すことで確かめる。
- `A1` と `A2` は、実装のプルリクエストで手で確かめ、結果をプルリクエストに書く。
  `A2` の取り出しの手順は、作業用のスクリプトで行い、コミットしない。

## トレードオフ

- 上限を `limit` に比例させたので、大きな画像を名乗る PDF は、大きな仕事を使える（最悪で約 20 秒、推定）。
  そのかわり、正しい大きな画像は、その大きさに見合う仕事で描ける。
- `2^30` の上限のため、画素 2^28 を超える画像で精細化を重ねたストリームは、正しくても `JBIG2 data too large` になりうる。
  pdf.js の試験の 107 本には、そのようなストリームは無かった。
- 仕事の数を、算術符号の復号の 1 回ごとと行ごとに足すので、復号は少し遅くなる。
  遅さは、実装のプルリクエストで、`issue12963` のストリームの時間を前後で比べて書く。
- fuzz の `jbig2` のターゲットの `limit` を小さくするので、大きな `limit` での JBIG2 の分岐は、`render` のターゲットだけが試す。

## 参考文献

- ITU-T T.88（JBIG2）、附属書 E（算術符号）
- mozilla/pdf.js（commit `3b2422eb363d4e7fcfb733f851bb3d7d4e57837b`） https://github.com/mozilla/pdf.js/tree/3b2422eb363d4e7fcfb733f851bb3d7d4e57837b/test/pdfs
- chromium/pdfium（commit `a84323421e94f484faca52dd9d027934eba42ab8`） https://github.com/chromium/pdfium/tree/a84323421e94f484faca52dd9d027934eba42ab8/core/fxcodec/jbig2
- ArtifexSoftware/jbig2dec（commit `27817ffbb6aa4ba9d3ef4601538c1f83a74de5b9`） https://github.com/ArtifexSoftware/jbig2dec/tree/27817ffbb6aa4ba9d3ef4601538c1f83a74de5b9
- [ADR 0021](0021-limits-on-hostile-input.md)、[ADR 0030](0030-limits-on-forms-clips-and-jpeg-scans.md)、[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)、[ADR 0070](0070-jbig2-decoder.md)、[ADR 0081](0081-coverage-guided-fuzzing.md)
