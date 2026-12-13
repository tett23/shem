# ADR 0085: 算術符号の可逆の JPEG（SOF11）を、テスト用の符号化器で確かめて読む

Status: accepted-pending

## 文脈

[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md) は、可逆の JPEG（SOF3 と SOF11）を読むと決めた。
受けいれ条件 `A2` は、確かめに使う JPEG を libjpeg-turbo 3.0 以降の `cjpeg` で作ると定めた。
しかし、libjpeg-turbo 3.2.0 の `cjpeg -lossless -arithmetic` は `arithmetic coding is not implemented` で止まり、SOF11 を作れない（ロードマップの記録）。
そのため、SOF11 は今も `unsupported JPEG SOF11` のエラーになり、[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md) は `accepted-pending` に留まっている。

この ADR は、SOF11 を確かめる手段を決め、SOF11 を読む。
確かめの手段は二つである。
一つは、テストのコードの中に書く SOF11 の符号化器で、libjpeg の CLI で作れない形の SOF11 も作れる。
もう一つは、別の実装（thorfdbg/libjpeg）で作った SOF11 のファイルで、shem の符号化器と復号器が同じ読み違いをしていないことを確かめる。

## 調査した事項

確かめたのは main の 7417124 である。

### shem の今の JPEG の復号器

- SOF11 は `parse_frame` で `unsupported("SOF11")` にしている（[src/jpeg.rs L492-L493](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg.rs#L492-L493)）。
- 可逆のフレームは、標本化の係数が 1 でない成分を拒む（[src/jpeg.rs L549-L550](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg.rs#L549-L550)）。
- 可逆の走査は、Huffman か算術符号かを分けずに `lossless::decode_scan` に振っている（[src/jpeg.rs L1243-L1249](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg.rs#L1243-L1249)）。
- SOF3 の走査は、リスタートの間隔が幅の倍数でなければ拒み、走査の最初の予測値を `1 << (精度 − Pt − 1)` とする（[src/jpeg/lossless.rs L44-L55](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg/lossless.rs#L44-L55)）。
- 公開の `decode` が返す標本は、どの精度でも 8 ビットに変えたものである（[src/jpeg.rs L42](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg.rs#L42)、[L1470](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg.rs#L1470)）。
- 算術符号の QM の復号器 `Decoder`、確率の表 `TABLE`（非公開の `const`）、DAC の条件付けの読み `Conditioning::read` は、SOF9 と SOF10 のために `src/jpeg/arith.rs` にある（[L17](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg/arith.rs#L17)、[L162-L293](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg/arith.rs#L162-L293)）。
  DAC の読みは `L > U` を拒む。
  DC の差分の文脈 `Statistics` は表ごとに 64 個の bin で、大きさの符号化（`dc_magnitude`）は bin の位置を固定している（[L299-L349](https://github.com/tett23/shem/blob/74171246d247feded37b11896b5c053655ab08e8/src/jpeg/arith.rs#L299-L349)）。
- shem は、どの算術符号の符号化器も持たない。
- JPEG のテストは `src/jpeg/tests.rs` の一つのファイルにある。
  子のモジュールを `tests/` に置く先例は `src/font/tests.rs` の `mod metrics;` である。

### 可逆の算術符号の文脈のモデル

thorfdbg/libjpeg（commit `c719010a26ce0c666e98b2acf924ad5fc24b4f5d`）の `codestream/aclosslessscan.cpp` と `aclosslessscan.hpp` を読んだ。
以下の行番号は、この commit のものである。
ISO/IEC 10918-1（ITU-T T.81）の付録 H の本文は、読んでいない。

1. 標本ごとに、予測との差分 `v`（16 ビットの符号付き）を符号化する。
   文脈と DAC の値は、成分の DC の表の番号 `Td`（0〜3）ごとに一組を持ち、同じ `Td` の成分は文脈を共有する（cpp L156、L239）。
2. 差分 `D` を、DAC の `L` と `U` で五つに分ける（hpp L159-L179）。
   `|D| ≦ (1 << L) >> 1` なら 0、`|D| ≦ 1 << U` なら符号に応じて ±1、それより大きければ ±2 とする。
3. 符号とゼロの文脈は、`Da`（同じ行の一つ左の差分）と `Db`（一つ上の行の同じ列の差分）の分類の組の 25 通りである（hpp L143-L146、cpp L258、L348）。
   一つの文脈は、`S0`、`SS`、`SP`、`SN` の 4 個の bin を持つ。
4. 符号化は、`S0` に `v ≠ 0`、`SS` に符号、`SP`（`v > 0`）か `SN`（`v < 0`）に `|v| − 1 ≧ 1` を符号化する（cpp L261-L295）。
5. `sz = |v| − 1 ≧ 1` のとき、`X` の bin の連鎖で大きさの段を、終端の段の `M` の bin で下位のビットを上から符号化する（cpp L276-L290）。
   `X` の 15 個目が 1 になればエラーにする（cpp L362、`MagnitudeContexts` は 15）。
   したがって、`X` の連鎖は最大 14 個である。
6. `X` と `M` の組（各 15 個）は、`|Db| > 1 << U` なら「大」の組、ほかは「小」の組を使う（hpp L149-L156）。
7. `Da` は行の終わりごとに、`Db` は走査の始めに 0 にする（cpp L155、L437-L439）。
8. DAC の `Tc = 0` の値の下位 4 ビットが `L`、上位 4 ビットが `U` で、DAC が無ければ `L = 0`、`U = 1` とする（cpp L146-L153）。
9. リスタートでは、`Da` と `Db` と全部の文脈を初期化し、QM の復号器を開き直し、予測を走査の始めと同じにする（cpp L533-L552）。
10. 複数の成分を交互に置く走査では、成分ごとに `H × V` 個の標本を行の順に並べる（cpp L249-L306）。
    `H = V = 1` なら、標本を走査の成分の順に一つずつ並べる。

差分 `+32768` は 16 ビットの符号付きに無く、`−32768` だけを許すという注釈がある（cpp L299-L300）。
予測子（1〜7）と点変換の式は、SOF3 と同じである（`predictor.hpp` L85-L133）。
QM の符号化器と復号器は、逐次の算術符号と同じものを使う。

### 走査の最初の予測値の食い違い

- libjpeg（c719010a）は、走査の最初の予測値を `(1 << 精度) >> 1` とし、点変換 `Pt` を引かない（`predictivescan.cpp` L108）。
  128 の一定の 8 × 4 の画像を `Pt` 1 で符号化すると、最初の差分が 0 にならないことを、出力のバイト列で確かめた。
- libjpeg-turbo（commit `4b393201fb3e576ef401a903a5cceafa1a8e65c1`）は、`1 << (精度 − Al − 1)` とする（`src/jdlossls.c` L40、`src/jclossls.c` L44）。
- shem の SOF3 は、libjpeg-turbo と同じ式である。
- どちらが付録 H のとおりかは、規格の本文を読んでいないので確かめていない。

### libjpeg で作れる SOF11

- libjpeg（c719010a）は、`./configure` の後、`touch` で生成物の時刻をそろえてから `make` でビルドできた。
- `jpeg -p -a -c 入力 出力` で SOF11 を書く（`-p` は可逆、`-a` は算術符号、`-c` は色の変換をしない）。
  `-z <数>` でリスタートの間隔を決められる。
- 予測子と点変換を選ぶオプションは無く、予測子はいつも 4、点変換はいつも 0 である（`marker/scan.cpp` L636-L639 の `m_ucScanStart` と `m_ucLowBit`）。
  作業用の写しで、この二つの値を環境変数から読むように変えると、予測子 1〜7 と点変換 1〜3 の SOF11 を作れた。
- 37 × 29 の乱数の画像（8 ビットのグレー、16 ビットのグレー、8 ビットの 3 成分）から、予測子 1〜7 で作った 21 本と、8 ビットのグレーを予測子 2、111 標本（3 行）ごとのリスタートで作った 1 本は、どれも libjpeg 自身で元の画像に戻った。
- DAC の `L` と `U` は、いつも既定の `L = 0`、`U = 1` を書く。
  走査はいつも一つで、標本化の係数の違う成分は試していない。
- リスタートの間隔がちょうど幅のときは、どの行も走査の最初の行になり、予測子が効かない。
- libjpeg のライセンスは、同梱の `README.license.gpl`（GPL）と `README.license.itu` に書かれている。

### ITU-T T.83 の試験のデータ

- `https://www.itu.int/wftp3/Public/t/testsignal/SpeImage/T83/v1994_11/T83_data_files.zip`（3,924,283 バイト、SHA-256 `9f5ed0a74a3087c6c93f4cbb0bd5128c2a87b128e4f59f5b6649e32941da7069`）の `T83_process15/P1.JPG` と `P2.JPG` は SOF11 である。
- P1 と P2 は、標本化の係数が 1 でない成分を持つ。
  P2 は、リスタートの間隔（170）が幅（255）の倍数でない。
  どちらも shem の今の可逆の制限に当たる。
- zip の `Readme.txt` には、再配布を許す文が無い。

## 実装すること

### アルゴリズム（SOF11 の復号）

- `parse_frame` の SOF11 の拒否を除き、SOF11 を SOF3 と同じ範囲で読む。
  標本化の係数が 1 でない成分と、幅の倍数でないリスタートの間隔は、SOF3 と同じエラーにする。
- 可逆の走査の振り分けで、算術符号のフレームを新しい関数 `arith::decode_lossless_scan` に振る。
  関数は `src/jpeg/arith.rs` に置く。
- 差分は、「調査した事項」の文脈のモデル 1〜9 と、10 の `H = V = 1` の場合のとおりに復号する。
- 文脈は、新しい構造体に `Td` ごとに持つ。
  一つの `Td` は、符号とゼロの 25 × 4 = 100 個と、`X` と `M` の大小の 2 組 × 30 個 = 60 個の、160 個の bin を持つ。
- 大きさの復号は、SOF11 のための関数を別に書く。
  SOF9 と SOF10 の `dc_magnitude` と `magnitude_bits` は変えない。
- QM の復号器 `Decoder`、確率の表 `TABLE`、DAC の読み `Conditioning::read` は、今のものを使う。
- 予測、点変換、2^16 を法とする標本、8 ビットへの変換は、SOF3 と同じ関数を使う。
  走査の最初の予測値は、SOF3 と同じく `1 << (精度 − Pt − 1)` とする。
- `X` の 15 個目が 1 なら、SOF9 と同じエラー（`magnitude_overflow` の `magnitude of an arithmetic-coded value over 2^15`）にする。

### テストのための入口

- 8 ビットに変える前の、精度のままの標本（成分ごとの面）を返す関数を、`#[cfg(test)]` で `src/jpeg.rs` に置く。
  `I1` と `I2` は、この標本で比べる。

### テスト用の符号化器

- SOF11 の符号化器を `src/jpeg/tests/sof11_encoder.rs` に書き、`src/jpeg/tests.rs` に `mod sof11_encoder;` を足す。
  shem のライブラリと CLI には入らない。
  この ADR のテストも、同じファイルに置く。
- 符号化器は、ISO/IEC 10918-1 の付録 D の QM の符号化器と、「調査した事項」の文脈のモデルを、shem の復号器のコードを使わずに書く。
  確率の表だけは、復号器の `TABLE` を使うために `pub(super)` にする。
- 符号化器は、次を選べる。
  - 精度 2〜16、成分 1〜4（標本化の係数はどれも 1）。
  - 予測子 1〜7、点変換 0〜（精度 − 1）。
  - リスタートの間隔（0 か、幅の倍数で 65535 以下）。
  - 成分ごとの `Td`（0〜3）と、`Td` ごとの DAC の `(L, U)`（`L ≦ U ≦ 15`）。
  - 一つの走査にまとめるか、成分ごとの走査に分けるか。
- 出力は、SOI、SOF11、DAC、（リスタートがあれば）DRI、SOS とエントロピーの符号、EOI を持つ JPEG のバイト列とする。

### 別の実装で作った試験のファイル

- libjpeg（c719010a）で作った SOF11 を、`tests/fixtures/jpeg/` に置く。
  - 元の画像は、37 × 29 の `sof11-g8.pgm`（8 ビットのグレー）、`sof11-g16.pgm`（16 ビットのグレー）、`sof11-rgb8.ppm`（8 ビットの 3 成分）とする。
  - 予測子 1〜7 で作った 21 本を、`sof11-g8-p<予測子>.jpg`、`sof11-g16-p<予測子>.jpg`、`sof11-rgb8-p<予測子>.jpg` とする。
  - `sof11-g8.pgm` を予測子 2、111 標本（3 行）ごとのリスタートで作った 1 本を、`sof11-g8-p2-r3.jpg` とする。
- 点変換が 0 でない SOF11 は置かない。
  走査の最初の予測値の式が、libjpeg と shem で違うためである（「調査した事項」）。
- 作り方を `tests/fixtures/README.md` に書く。
  書くのは、libjpeg の commit、ビルドの手順、`marker/scan.cpp` の予測子と点変換の既定値を変えたこと（変えた変数の名前だけで、差分は書かない）、コマンド、元の画像の作り方である。
  libjpeg のソース、その差分、作るためのスクリプトはコミットしない。
- 新しい `.jpg` は [ADR 0081](0081-coverage-guided-fuzzing.md) の `jpeg` の種に、新しい `.ppm` は `image` の種に、[ADR 0081](0081-coverage-guided-fuzzing.md) の決まりのとおりに入る。

### 文書

- 仕様書の JPEG の節の「SOF11 は `unsupported`」を、SOF11 を SOF3 と同じ範囲で読む、と直し、この ADR にリンクする。
- ロードマップの SOF11 の項目を消し、画像の項の「残るのは、JPEG の算術符号の可逆（SOF11）と階層の符号化である。」から SOF11 を除く。

### ステータス

- 採択の後に、[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md) のステータスを `superseded-pending [{"part":"受けいれ条件 A2 の SOF11","by":["docs/adr/0085-decode-jpeg-sof11-with-a-test-encoder.md"],"kind":"replace"}]` にする。
- 実装のプルリクエストで `A1` と `A2` を満たしたら、この ADR を `accepted` にする。
- 同じプルリクエストで、[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md) のほかの受けいれ条件と実装することが満たされているかを確かめる。
  満たされていれば、[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md) を `superseded`（配列は同じ）にする。
  満たされていなければ、残る項目をプルリクエストに書き、`superseded-pending` のままにする。

## 実装しないこと

- 標本化の係数が 1 でない可逆のフレームと、幅の倍数でないリスタートの間隔（SOF3 と同じ制限）。
  そのため、ITU-T T.83 の P1 と P2 は読めず、試験に使わない。
- 符号化器を、shem のライブラリや CLI の機能として出すこと。
- 走査の最初の予測値の式を、規格の本文で確かめること。
  確かめて shem の式が違っていれば、SOF3 と SOF11 をあわせて直す ADR を書く。
- 階層の符号化（SOF5〜7、SOF13〜15）。

## 型とデータ構造

差分の分類ごとに算術符号の状態を保持する。

```text
Bin = {state: Nat, mps: Bool}
Context = {S0: Bin, SS: Bin, SP: Bin, SN: Bin}
ConditioningTable = {contexts: [Context; 25], magnitude: [[Bin; 30]; 2]}
```

## 不変条件

- I1: テスト用の符号化器が作ったどの SOF11 も、shem で復号した精度のままの標本が、符号化した画像の `(標本 >> Pt) << Pt` と等しい。
- I2: libjpeg で作った 22 本は、shem で復号した精度のままの標本が、元の画像と等しい。
- I3: SOF9 と SOF10 の今のテストの出力は、変わらない。
- I4: 標本化の係数が 1 でない成分を持つ SOF11 は `unsupported JPEG lossless frame with sampling factors over 1`、幅の倍数でないリスタートの間隔の SOF11 は `unsupported JPEG lossless restart interval that is not a number of rows` のエラーになる。
- I5: 壊れた SOF11 は、panic せずにエラーか画像を返す。
  `X` の 15 個目が 1 の SOF11 は、`magnitude of an arithmetic-coded value over 2^15` のエラーになる。
- I6: libjpeg の 22 本のそれぞれについて、同じ元の画像、予測子、リスタートの間隔、DAC（既定）、`Td` 0 で符号化器が作った JPEG の、SOS の後から EOI の前までのバイト列は、libjpeg のものと等しい。

境界の表の「符号化器」は、行の SOF11 をテスト用の符号化器で作ることを、「手で組む」は、符号化器の出力のバイトを書き換えて作ることを指す。
特に書かない行は、予測子 1、点変換 0、DAC 既定、`Td` 0、リスタート無しである。

| 入力 | 期待 | 不変条件 |
|---|---|---|
| 符号化器、1 × 1、精度 2 | 等しい | `I1` |
| 符号化器、1 × 1、精度 16、標本 0（最初の差分 −32768） | 等しい | `I1` |
| 符号化器、1 × 1、精度 16、標本 65535（最初の差分 +32767） | 等しい | `I1` |
| 符号化器、37 × 29、精度 8、予測子 1〜7 のそれぞれ | 等しい | `I1` |
| 符号化器、精度 12、点変換 0、1、11 | 等しい | `I1` |
| 符号化器、3 成分、一つの走査と成分ごとの三つの走査 | 等しい | `I1` |
| 符号化器、3 成分、`Td` を 0 で共有するものと、0、1、2 に分けるもの | 等しい | `I1` |
| 符号化器、DAC の `(L, U)` が `(0, 0)`、`(0, 1)`、`(2, 3)`、`(15, 15)` | 等しい | `I1` |
| 符号化器、`(L, U) = (2, 3)`、左の差分が 2 と 3（零の分類の境界）の後の差分 | 等しい | `I1` |
| 符号化器、`U = 3`、上の差分が 8 と 9（大小の組の境界）の下の差分 | 等しい | `I1` |
| 符号化器、精度 16、`U = 1`、差分が ±1、±2、±3、±32767 と −32768 | 等しい | `I1` |
| 符号化器、リスタートの間隔が幅、幅の 2 倍、幅 × 高さ（65535 以下） | 等しい | `I1` |
| libjpeg の 22 本 | 元の画像と等しい | `I2` |
| libjpeg の 22 本と同じ条件の符号化器の出力 | エントロピーの符号のバイト列が等しい | `I6` |
| `tests/fixtures/jpeg/arithmetic*.jpg` | 今と同じ出力 | `I3` |
| 手で組む、標本化の係数 2 × 1 の SOF11 | `unsupported` のエラー | `I4` |
| 符号化器、幅 4、リスタートの間隔 3 の SOF11 | `unsupported` のエラー | `I4` |
| 手で組む、エントロピーの符号の最後の 1 バイトを除いた SOF11 | エラーか画像 | `I5` |
| 手で組む、`X` の 15 個目が 1 になる SOF11 | `magnitude_overflow` のエラー | `I5` |

符号化器は 16 ビットの差分しか作らないので、`+32768` の差分と、15 個の `X` の連鎖は作れない。
そのため、最後の行は手で組む。
幅 4、リスタートの間隔 3 の行は、符号化器のリスタートの間隔の制限を、テストのときだけ外して作る。

## 受けいれ条件

- A1: 表のテストが、CI のすべてのジョブで通る。
- A2: [ADR 0081](0081-coverage-guided-fuzzing.md) の `jpeg` のターゲットを、libjpeg の 22 本を加えた種で 10 分走らせ、何も見つからない。

## テスト設計

- テストの名前は `adr0085_i<番号>_…` の形とし、`src/jpeg/tests/sof11_encoder.rs` に置く。
- 実装の前に、`I1`、`I2`、`I6` のテストを書き、`I1` と `I2` が `unsupported JPEG SOF11` で落ちることを確かめる。
  `I6` は符号化器だけで確かめられるので、復号器の実装の前に通す。
- I6: 符号化器が libjpeg と同じ読みをしていることを、復号器を使わずに確かめる。
  `I6` が通らなければ、エントロピーの符号のどこから違うかを調べ、どちらの読みが付録 H に合うかをプルリクエストに書き、実装を止めて報告する。
- I1: `I6` と `I2` が通った後に、符号化器と復号器の読みが一致していることを確かめる。
  libjpeg のファイルに無い形（DAC の値、複数の走査、点変換、精度 2〜16）は、`I1` だけが確かめる。
- I3: 今ある SOF9 と SOF10 のテストを変えずに通すことで確かめる。
- A2: 手で走らせ、結果をプルリクエストに書く。

## トレードオフ

- 符号化器をテストに書くので、テストのコードが増える（数百行の見込み）。
  そのかわり、libjpeg の CLI で作れない形（DAC の値、複数の走査、点変換、精度 2〜16 のすべて）を確かめられる。
- 符号化器と復号器を同じ読みで書くと、同じ読み違いを見逃す。
  libjpeg のファイル（`I2`）と、エントロピーの符号のバイト列の一致（`I6`）で、これを減らす。
  ただし、libjpeg のファイルは DAC の既定の値と点変換 0 だけを含むので、それ以外の形は符号化器と復号器の読みが一致していることしか確かめない。
- GPL の libjpeg で作った出力をコミットする。
  コミットするのは、shem のテストのために作った画像を符号化した出力だけで、libjpeg のソースとその差分は含まない。
- 走査の最初の予測値の食い違いを残したまま、点変換が 0 でない SOF11 を読む。
  点変換を使う SOF11 は、libjpeg で作ったものを、最初の行の標本が違って読む可能性がある。

## 参考文献

- ISO/IEC 10918-1 | ITU-T T.81、付録 D（算術符号）、付録 H（可逆の符号化）
- thorfdbg/libjpeg（commit `c719010a26ce0c666e98b2acf924ad5fc24b4f5d`） https://github.com/thorfdbg/libjpeg/tree/c719010a26ce0c666e98b2acf924ad5fc24b4f5d
- libjpeg-turbo（commit `4b393201fb3e576ef401a903a5cceafa1a8e65c1`） https://github.com/libjpeg-turbo/libjpeg-turbo/blob/4b393201fb3e576ef401a903a5cceafa1a8e65c1/src/jdlossls.c#L40
- ITU-T T.83 の試験のデータ https://www.itu.int/wftp3/Public/t/testsignal/SpeImage/T83/v1994_11/
- [ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)、[ADR 0081](0081-coverage-guided-fuzzing.md)
