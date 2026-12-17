# ADR 0124: Deflate の一致区間におけるハッシュ更新を先頭位置のみに限定する

Status: accepted-pending

## 文脈

[ADR 0123](0123-reduce-deflate-max-chain.md) によって Deflate のハッシュ連鎖探索上限を `4` へ引き下げた後も、依然として `png::zlib` が PNG 書き出し時間の大部分を占めている。
[ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md) によれば、`kanikosen.pdf`（129 ページ、`--jobs 1`）の計測において、`png::encode_png` は 144 dpi で CPU サンプルの 46.9%、300 dpi で 62.2% を占めている。
そのうち `png::zlib` 単体が 144 dpi で 36.2%、300 dpi で 43.7% を消費している一方、一致長の比較を行う `match_length` の比重は 144 dpi で 3.4%、300 dpi で 3.3% にとどまる。

この結果から、`png::zlib` の大半の負荷は候補の比較そのものではなく、一致が成立した区間に対するハッシュ計算と連鎖の更新にある。
現行実装では、一致が見つかるたびに一致区間 `i..i+best_len` 内のすべての 3 バイトウィンドウについて `hash3` を計算し、`head` と `prev` の更新および同一バイト連続の検出を繰り返している。
一方、出力バイト列については、[ADR 0007](0007-png-output-resolution-and-cli.md) が同一版内での決定性を保った上での版をまたぐ PNG バイト列の変更を許容しており、画素単位の一致比較には PPM 出力を利用できる。
また、[ADR 0001](0001-scope-golem-contract-and-determinism.md) の方針により `[dependencies]` へ外部クレートを追加せず自前実装のまま高速化する必要がある。

そのため、依存ライブラリを増やさず自前 Deflate 実装のまま、一致成立時のハッシュ登録を一致開始位置 `i` の 1 箇所のみに限定し、一致区間内部の 3 バイトウィンドウに対する `hash3` と `head`、`prev` の更新を省略することを提案する。
あわせて、一致区間内部の連鎖登録を前提としていた連続バイトのまとめ処理を外し、探索と登録の実装を単純化する。

## 調査した事項

[Cargo.toml](../../Cargo.toml#L10) では `[dependencies]` が空であり、外部ライブラリへの依存は存在しない。
自前の Deflate 実装は [src/png.rs](../../src/png.rs) と参照実装の [src/png/reference.rs](../../src/png/reference.rs) に置かれている。

現在の [src/png.rs](../../src/png.rs#L479-L630) の `deflate_with` は、位置 `i` の探索前に `h0 = hash(data, i)` を計算した上で（[504 行目](../../src/png.rs#L504)）、`best_len >= MIN_MATCH` の一致が成立すると [576 から 620 行目](../../src/png.rs#L576-L620) のループへ入る。
このループは `i..end`（`end = (i + best_len).min(last)`）のすべての 3 バイトウィンドウを走査し、非連続位置には `hash3` を計算して `prev` と `head` を書き換え、連続位置には `run_length` を呼んでまとまりの先頭と末尾を登録している。
参照実装の [src/png/reference.rs](../../src/png/reference.rs#L199-L202) も同じく `best_len >= MIN_MATCH` の分岐で `(i..i + best_len).for_each(|k| insert(&mut head, &mut prev, k));` を実行している。

しかし、一致区間内部（`i + 1 .. end`）の連鎖登録を省略すると、既存の `run_group`（[src/png.rs](../../src/png.rs#L322-L412)）が前提とする不変条件が成り立たなくなる。
[src/png.rs](../../src/png.rs#L315-L316) が記すとおり、`run_group` は同一バイト `b` の連続中の位置がすべて直前の位置へ連鎖されている前提で、`prev` をたどらず `run_back` により連続候補 `c - 1`、`c - 2` を一括計算する。
一致区間内部の登録を省いた場合、直前の一致が同一バイト `b` の連続の途中で終了すると、`c - 1` 以降が `prev` に登録されていないにもかかわらず `data[c - 1..c + 3] == [b; 4]` が成立し、`run_group` が未登録の候補を誤って探索して参照実装と出力が乖離する。

さらに、[ADR 0123](0123-reduce-deflate-max-chain.md) により `MAX_CHAIN` はすでに `4` へ引き下げられており、一致区間内部を登録しない構成では同一バイト連続の隣接位置が `prev` に並ぶ場面自体が最初の数バイトを除き生じない。
そのため、`run_group`（および補助関数の `run_length` と `run_back`、`run_at_i`）を削除して通常の `prev` 連鎖走査へ戻すことで、参照実装との構造的一致と探索ループの簡素化を同時に得られる。

一方、一致開始位置 `i` の 1 箇所を登録する場合と、`best_len` 全長を一切登録せずに飛ばす場合を比べると、開始位置 `i` の登録には 2 点の利点がある。
第一に、`h0` は [src/png.rs](../../src/png.rs#L504) の探索時点で計算済みであり、リテラル分岐（[624 から 627 行目](../../src/png.rs#L624-L627)）と同じく `prev[i % WINDOW] = head[h0]; head[h0] = i as u32;` の 2 回の配列書き込みだけで済むため、追加のハッシュ計算が不要である。
第二に、反復する走査線や同一バイト連続が 32 KiB のウィンドウを超える距離で再出現する場合でも、`i` を登録していれば直前の一致開始位置から長さ 258 の一致を連鎖的に引き継げる。
実際、[src/png/tests.rs](../../src/png/tests.rs#L49) の 100,000 バイト連続列でも、`i` を登録すれば一致距離が 258 に保たれて `zlib` 出力長は 1,000 バイト未満に収まる計算になり、32 KiB ごとにウィンドウ外へ落ちてリテラルへ戻る事態を防げる。

[src/png/reference_tests.rs](../../src/png/reference_tests.rs) には、[ADR 0015](0015-faster-png-render-and-decoding.md) および [ADR 0019](0019-faster-deflate-sweep-and-operands.md) 向けに `run_group`、`run_length`、`run_back` を直接呼ぶ単体テスト（[215 から 236 行目](../../src/png/reference_tests.rs#L215-L236) および [341 から 407 行目](../../src/png/reference_tests.rs#L341-L407)）が存在する。
それ以外の `zlib` 出力と `old::zlib`（[src/png/reference.rs](../../src/png/reference.rs)）の比較テスト群は、[src/png/reference.rs](../../src/png/reference.rs) の更新後にそのまま一致検証として機能する。

既存のゴールデン検査は [tests/common/images.rs](../../tests/common/images.rs) に集約されており、`tests/golden/*.png` と `tests/fixtures/golem/kanikosen.sha256`、`complex-horizontal.sha256`、`complex-vertical.sha256` を `SHEM_UPDATE_GOLDEN=1` で更新できる。
PPM のバイト列は画素のみで決まるため（[ADR 0007](0007-png-output-resolution-and-cli.md)）、Deflate のハッシュ登録変更によって変化しない。

## 実装すること

1. **`src/png.rs` の一致区間ハッシュ更新省略と連続まとめ処理の削除**:
   [Cargo.toml](../../Cargo.toml) を変更せず、[src/png.rs](../../src/png.rs#L569-L629) の `deflate_with` において、一致成立時（`best_len >= MIN_MATCH`）の `i..end` ループ（[576 から 620 行目](../../src/png.rs#L576-L620)）を廃止し、探索前に計算済みの `h0` を用いて一致開始位置 `i` の 1 箇所のみを `head` と `prev` に登録する。
   あわせて、一致区間内部の登録を前提とする `Group`、`run_group`、`run_length`、`run_back`（[302 から 467 行目](../../src/png.rs#L302-L467)）、探索ループ内の `run_at_i` と `run_group` 分岐（[506 行目](../../src/png.rs#L506) および [518 から 543 行目](../../src/png.rs#L518-L543)）、ならびに `deflate` の doc コメント（[469 から 471 行目](../../src/png.rs#L469-L471)）を更新する。
2. **参照実装とテスト群の更新**:
   [src/png/reference.rs](../../src/png/reference.rs#L199-L202) の一致分岐を `(i..i + best_len).for_each(|k| insert(&mut head, &mut prev, k));` から `insert(&mut head, &mut prev, i);` へ変更し、doc コメント（[152 から 154 行目](../../src/png/reference.rs#L152-L154)）を揃える。
   [src/png/reference_tests.rs](../../src/png/reference_tests.rs) から削除した `run_group`、`run_length`、`run_back` を直接呼ぶ検証を外し、`match_length` の検証と `zlib` 出力比較テストを維持する。
   [src/png/tests.rs](../../src/png/tests.rs) には、本 ADR の不変条件 `I1` から `I3` を検証するテストを追加する。
3. **仕様書と ADR 記録の更新**:
   [docs/specifications.md](../specifications.md#L58)（および [1394 行目](../specifications.md#L1394)、[1404 行目](../specifications.md#L1404)）の Deflate のハッシュ登録と連続処理に関する記述を、一致開始位置のみを連鎖へ登録する仕様へ更新する。
   本 ADR の採択時には、[ADR 0007](0007-png-output-resolution-and-cli.md)、[ADR 0015](0015-faster-png-render-and-decoding.md)、および [ADR 0019](0019-faster-deflate-sweep-and-operands.md) のステータス行に本 ADR による該当部分の置き換え記録を追加する。
4. **ゴールデン PNG と SHA-256 一覧の更新と版管理**:
   [ADR 0007](0007-png-output-resolution-and-cli.md) に従い、`SHEM_UPDATE_GOLDEN=1` を用いて `tests/golden/*.png` および `tests/fixtures/golem/*.sha256` の PNG 期待値を再生成し、PPM の SHA-256 行に変化がないことを差分で確認する。
   本変更を含むリリースでは [ADR 0007](0007-png-output-resolution-and-cli.md) に従いパッチバージョンを上げ、リリースノートに PNG バイト列の変更を明記する。

## 実装しないこと

- 外部 Deflate ライブラリまたは zlib ライブラリ（`flate2` や `zlib-rs` 等）の導入（[Cargo.toml](../../Cargo.toml) は変更しない）。
- 一致開始位置 `i` の登録まで完全に省く案（`best_len` 全長スキップ）、および一致長閾値やデータ長による条件分岐の導入。
- `MAX_CHAIN`（`4`）、ウィンドウサイズ（32 KiB）、固定 Huffman 符号、遅延一致なしの貪欲探索、PNG 行フィルタ選択規則、Adler-32 計算、CRC-32 計算、および PPM 出力形式の変更。

## 不変条件

- I1: 任意の入力バイト列および `Canvas`（空データ、1 バイト、同一バイト連続、一致が連続の途中で終わる列、周期データ、および非圧縮的データを含む）に対して、[src/png.rs](../../src/png.rs) の `zlib` および `encode_png` は同じ版内のすべての実行と対象環境で常に同一のバイト列を返す。
- I2: 任意の入力バイト列および `Canvas` に対して、[src/png.rs](../../src/png.rs) の `zlib` および `encode_png` の出力バイト列は、一致開始位置 `i` のみを登録する変更を適用した参照実装（[src/png/reference.rs](../../src/png/reference.rs)）の出力バイト列と 1 バイトも違わない。
- I3: 任意の入力バイト列および `Canvas` に対して、`encode_png` が出力する PNG は有効なチャンク順（`IHDR`、`IDAT`、`IEND`）と正しい CRC-32 を持ち、`IDAT` を `inflate_zlib` で復号して行フィルタを戻した画素列が元の `Canvas` と一致し、`zlib` 単体の出力も `inflate_zlib` で元の入力データへ完全復元できる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空データ（長さ 0 バイトのスライス、および 0×0 の `Canvas`） | 常に同一の出力を返し、`reference.rs` と完全一致し、空入力と空画像へ正しく復号できる | I1, I2, I3 |
| 1 バイト（長さ 1 バイトのスライス、および 1×1 の画素データ） | 常に同一の出力を返し、`reference.rs` と完全一致し、元の 1 バイトと 1 画素へ正しく復号できる | I1, I2, I3 |
| 一致長 3 および 4（長さ 3、4、5 バイトの繰り返しや一致終端が連続の途中に掛かる列） | 最小一致長 3 と 4 の開始位置のみ登録された状態で `reference.rs` と一致し、常に同一出力かつ正しく復号できる | I1, I2, I3 |
| 一致長 258 および 32,768（長さ 258、32,768、100,000 バイトの同一バイト連続、および均一色 `Canvas`） | `i` 登録により 258 バイトごとに連鎖が更新されてウィンドウ外へ落ちず、`reference.rs` と一致し、正しく復号できる | I1, I2, I3 |
| 距離 32,768 の一致と非圧縮列（距離 32,768 を含む繰り返し、周期データ、擬似乱数列、および全ゴールデン画像） | 一致探索の境界と非圧縮的データの双方で常に同一出力となり、`reference.rs` と一致し、正しく復号できる | I1, I2, I3 |

## 受けいれ条件

- A1: `kanikosen.pdf`（129 ページ）の 144 dpi および 300 dpi PNG 出力（`--jobs 1` と `--jobs 4`）をリリースビルドで交互 3 回以上計測し、経過時間の中央値が [ADR 0123](0123-reduce-deflate-max-chain.md) 実装比で短縮され、かつ全ページ PNG 合計サイズの増加が +5% 以内であることを確認し、計測結果を `docs/benchmarks/` に記録する。
- A2: ゴールデン PNG と SHA-256 一覧を更新した状態で、`cargo test --locked --offline`（`png::`、`golden`、`fixtures` を含む全テスト）がすべて合格し、PPM の期待値が不変であることを確認する。

## テスト設計

- `adr0124_i1_png_and_zlib_deterministic_on_boundary_inputs`: 空データ、1 バイト、一致長 3、4、5、258、32,768、100,000 の連続、一致終端が連続の途中に掛かる列、周期データ、および擬似乱数列に対して `zlib` と `encode_png` を複数回実行し、出力バイト列が常に同一であることを検証する（`I1`）。
- `adr0124_i2_zlib_and_png_match_reference_skipping_match_interior_hashes`: 上記境界入力群、各種 `Canvas`、および全ゴールデン画像から生成したフィルタ済み行について、[src/png.rs](../../src/png.rs) の出力が一致開始位置 `i` のみ登録する [src/png/reference.rs](../../src/png/reference.rs) の出力と完全に一致することを検証する（`I2`）。
- `adr0124_i3_png_and_zlib_round_trip_valid`: 上記境界入力群と各種 `Canvas` の出力について、`IHDR`、`IDAT`、`IEND` の順と各チャンクの CRC-32 を検証し、`inflate_zlib` とフィルタ逆変換によって元の入力データと画素列が完全復元されることを検証する（`I3`）。
- A1 の手動およびベンチマーク確認: リリースビルドの `shem render` を用い、`kanikosen.pdf` の 144 dpi と 300 dpi（`--jobs 1` および `--jobs 4`）で [ADR 0123](0123-reduce-deflate-max-chain.md) 実装と本変更を交互 3 回以上計測し、経過時間の中央値と出力 PNG 合計バイト数の増減率（+5% 以内）を `docs/benchmarks/` に記録する（`A1`）。
- A2 の確認: `SHEM_UPDATE_GOLDEN=1` でゴールデン PNG と `.sha256` ファイルを更新したのち、`git diff` で `*-ppm/` の SHA-256 行に差分がないことを確認し、`cargo test --locked --offline` を全件実行して合格を確かめる（`A2`）。

## トレードオフ

一致区間内部の 3 バイトウィンドウに対する `hash3`、`head`、`prev` の更新と `run_group` 処理を省くことで、`png::zlib` の大半を占めていたハッシュ計算と配列書き込みを削減し、144 dpi と 300 dpi の双方で PNG 書き出し時間の短縮を見込める。
さらに、探索前に計算済みの `h0` を流用して一致開始位置 `i` のみを登録するため、32 KiB ウィンドウをまたぐ反復パターンや長い同一バイト連続でも連鎖の維持が可能となり、`best_len` 全長を一切登録しない案と比べてファイルサイズ悪化のリスクを抑えられる。

その一方で、一致区間の途中に開始点を持つ部分列がハッシュ表へ登録されなくなるため、後続のデータで一部の短い一致やより近い一致を取り逃し、PNG ファイルサイズは増加する。
サイズ増加の正確な割合は本提案時点では未計測であり、採択後のベンチマーク（`A1`）で +5% 以内に収まることを実測で確認する。
また、版をまたいだ PNG バイト列の一致は失われるが、画素単位の一致比較には PPM 出力（[ADR 0007](0007-png-output-resolution-and-cli.md)）を利用できる。

## 参考文献

- [ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md)
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0007: PNG の書き出し、解像度、CLI の形](0007-png-output-resolution-and-cli.md)
- [ADR 0015: PNG の書き出し、描画、Flate の展開を、バイト列を変えずに速くする](0015-faster-png-render-and-decoding.md)
- [ADR 0019: Deflate の探索、密な格子の掃き出し、演算子の数を、バイト列を変えずに速くする](0019-faster-deflate-sweep-and-operands.md)
- [ADR 0123: Deflate のハッシュ連鎖探索上限を 128 から 4 へ引き下げる](0123-reduce-deflate-max-chain.md)
