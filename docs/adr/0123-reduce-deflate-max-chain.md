# ADR 0123: Deflate のハッシュ連鎖探索上限を 128 から 4 へ引き下げる

Status: accepted-pending

## 文脈

[グリフキャッシュ、PNG エンコード、ラスタライズの試作検証と 300 dpi プロファイル調査](../research/2026-12-17-glyph-raster-png-experiments.md) により、コミット `9cd6f7e` 時点の最大ホットスポットは Deflate 圧縮であることが分かった。
[ADR 0120](0120-optimize-png-filter-and-adler32.md)、[ADR 0121](0121-reduce-check-pages-allocations.md)、[ADR 0122](0122-optimize-raster-row-piece-and-flatten.md) を適用した後も、`kanikosen.pdf`（129 ページ）の PNG 出力では `png::encode_png` が 144 dpi で CPU サンプルの 51.9%、300 dpi で 66.2% を占めている。
そのうち `png::zlib` 単体が 144 dpi で 42.7%、300 dpi で 49.9% を消費している。

一方、出力バイト完全一致の制約を保った最適化の余地はすでに乏しい。
同調査で試作した 3 種類のバイト一致維持最適化（厳密サブピクセル位相のグリフキャッシュ、`png::encode_png` 内部最適化、`Canvas::fill` 内部最適化）は、いずれも明確な実測短縮を示せず棄却された。
また、[ADR 0001](0001-scope-golem-contract-and-determinism.md) の方針により `[dependencies]` へ外部クレートを追加することは避け、自前実装のまま高速化する必要がある。

しかし、[ADR 0007](0007-png-output-resolution-and-cli.md) は版をまたいだ PNG バイト列の更新を許容している。
[ADR 0007](0007-png-output-resolution-and-cli.md) が定めたとおり、同じ版および同じ入力に対して決定性が保たれていれば、圧縮手順の変更によって版間で PNG バイト列が変わることは仕様の範囲内である。
過去に [ADR 0016](0016-options-past-byte-identical-speed.md) で検討された `MAX_CHAIN` の短縮案は、当時は描画やフィルタの比重が大きく棄却されたが、PNG 圧縮が全体の約半分から 3 分の 2 を占める現在では最も効果の高い選択肢となった。

そのため、依存ライブラリを増やさず自前 Deflate 実装のまま、`MAX_CHAIN` を `128` から `4` へ引き下げることを提案する。
[ADR 0016](0016-options-past-byte-identical-speed.md) の計測では、`MAX_CHAIN = 4` は `128` に比べて 20 ページの PNG 書き出し時間を 99.5 ms から 75.5 ms（-24.1%）へ短縮しつつ、ファイルサイズの増加を 3,887,183 B から 4,015,296 B（+3.3%）に抑えている。

## 調査した事項

[Cargo.toml](../../Cargo.toml) では `[dependencies]` が空であり、外部ライブラリへの依存は存在しない。
自前の Deflate 実装は [src/png.rs](../../src/png.rs) と参照実装の [src/png/reference.rs](../../src/png/reference.rs) に分かれて置かれている。

[src/png.rs](../../src/png.rs#L253) と [src/png/reference.rs](../../src/png/reference.rs#L124) の双方が `const MAX_CHAIN: usize = 128;` を定義している。
[src/png.rs](../../src/png.rs#L479-L568) の `deflate_with` および `run_group` は、`tries < MAX_CHAIN` を上限として 32 KiB ウィンドウ内のハッシュ連鎖をたどり、最長一致（同長なら最も近い位置）を選択している。
[src/png/reference.rs](../../src/png/reference.rs#L160-L211) の `deflate_with` も同じく `tries < MAX_CHAIN` を上限に探索を行う。

さらに、[src/png/reference_tests.rs](../../src/png/reference_tests.rs) および [src/png/tests.rs](../../src/png/tests.rs) が両実装の一致と復号可能性を検証している。
[src/png/reference_tests.rs](../../src/png/reference_tests.rs#L317) と [src/png/reference_tests.rs](../../src/png/reference_tests.rs#L379) は定数 `MAX_CHAIN` を直接参照しており、定数変更に追従する設計になっている。
一方、[src/png.rs](../../src/png.rs#L470) と [src/png/reference.rs](../../src/png/reference.rs#L153) の doc コメントには `128 candidates` の記述が残っている。

既存のゴールデン検査は [tests/common/images.rs](../../tests/common/images.rs) に集約されている。
`tests/golden/*.png` に加え、`tests/fixtures/golem/kanikosen.sha256`、`complex-horizontal.sha256`、`complex-vertical.sha256` が PNG と PPM の期待値を保持しており、`SHEM_UPDATE_GOLDEN` によって更新できる。
なお、PPM のバイト列は画素のみから決まるため（[ADR 0007](0007-png-output-resolution-and-cli.md)）、`MAX_CHAIN` の変更によって変化しない。

[ADR 0016](0016-options-past-byte-identical-speed.md) における `kanikosen` 11〜30 ページ（150 dpi、Apple M1 Max、5 回計測の中央値）の測定結果は次のとおりである。

| `MAX_CHAIN` | 時間（ミリ秒） | 大きさ（バイト） | `128` からの時間比 | `128` からのサイズ比 |
| --- | ---: | ---: | ---: | ---: |
| 128（現行） | 99.5 | 3,887,183 | 基準 | 基準 |
| 32 | 92.7 | 3,930,176 | -6.8% | +1.1% |
| 8 | 87.3 | 3,948,301 | -12.3% | +1.6% |
| 4 | 75.5 | 4,015,296 | -24.1% | +3.3% |
| 1 | 64.6 | 4,236,565 | -35.1% | +9.0% |

## 実装すること

1. **`MAX_CHAIN` 定数と doc コメントの更新**:
   [Cargo.toml](../../Cargo.toml) を変更せず、[src/png.rs](../../src/png.rs#L253) と [src/png/reference.rs](../../src/png/reference.rs#L124) の `MAX_CHAIN` を `128` から `4` へ変更する。
   あわせて、両ファイルにある `128 candidates` の doc コメントおよび [docs/specifications.md](../specifications.md#L58)（および [1394 行目](../specifications.md#L1394)）の「128 まで」の記述を `4` に更新し、[ADR 0007](0007-png-output-resolution-and-cli.md) の該当箇所のステータス更新記録を追加する。
2. **ゴールデン PNG と SHA-256 一覧の更新**:
   [ADR 0007](0007-png-output-resolution-and-cli.md) に従い、`SHEM_UPDATE_GOLDEN=1` を用いて `tests/golden/*.png` および `tests/fixtures/golem/*.sha256` の PNG 期待値を再生成する。
   PPM の SHA-256 行に変化がないことを差分で確認する。
3. **リリース時の版管理**:
   本変更を含むリリースでは [ADR 0007](0007-png-output-resolution-and-cli.md) に従いパッチバージョンを上げ、リリースノートに PNG バイト列の変更を明記する。

## 実装しないこと

- 外部 Deflate ライブラリまたは zlib ライブラリ（`flate2` や `zlib-rs` 等）の導入（[Cargo.toml](../../Cargo.toml) は変更しない）。
- 動的 Huffman 符号化、遅延一致（lazy matching）、ハッシュ連鎖の高速化やウィンドウサイズ変更など、Deflate アルゴリズム構造の変更。
- PNG 行フィルタの選択規則、Adler-32 計算、CRC-32 計算、および PPM 出力形式の変更。
- `MAX_CHAIN = 1` への引き下げ（サイズ増が +9.0% に達するため見送る）。

## 不変条件

- I1: 任意の入力バイト列および `Canvas`（空データ、1 バイト、同一バイト連続、周期データ、およびランダムまたは非圧縮的データを含む）に対して、`src/png.rs` の `zlib` および `encode_png` は同じ版内のすべての実行と対象環境で常に同一のバイト列を返す。
- I2: 任意の入力バイト列および `Canvas` に対して、`src/png.rs` の `zlib` および `encode_png` の出力バイト列は、`MAX_CHAIN = 4` を適用した参照実装（[src/png/reference.rs](../../src/png/reference.rs)）の出力バイト列と 1 バイトも違わない。
- I3: 任意の入力バイト列および `Canvas` に対して、`encode_png` が出力する PNG は有効なチャンク順（`IHDR`、`IDAT`、`IEND`）と正しい CRC-32 を持ち、`IDAT` を zlib 復号して行フィルタを戻した画素列が元の `Canvas` と一致し、`zlib` 単体の出力も `inflate_zlib` で元の入力データへ完全復元できる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空データ（長さ 0 バイトのスライス、および 0×0 の `Canvas`） | 常に同一の出力を返し、`reference.rs` と完全一致し、空入力と空画像へ正しく復号できる | I1, I2, I3 |
| 1 バイト（長さ 1 バイトのスライス、および 1×1 の画素データ） | 常に同一の出力を返し、`reference.rs` と完全一致し、元の 1 バイトと 1 画素へ正しく復号できる | I1, I2, I3 |
| 同一バイト連続（長さ 3、4、5、258、32,768、100,000 バイトの連続、および均一色 `Canvas`） | 探索上限 4 での最長一致と `run_group` が `reference.rs` と一致し、常に同一出力かつ正しく復号できる | I1, I2, I3 |
| ランダムまたは非圧縮的データ（擬似乱数列、距離 32,768 の一致を含む列、周期データ、および全ゴールデン画像） | 連鎖途切れや非圧縮データを含めて常に同一出力となり、`reference.rs` と一致し、正しく復号できる | I1, I2, I3 |

## 受けいれ条件

- A1: `kanikosen.pdf`（129 ページ）の 144 dpi および 300 dpi PNG 出力（`--jobs 1` と `--jobs 4`）をリリースビルドで交互 3 回以上計測し、経過時間の中央値が `MAX_CHAIN = 128` 比で短縮され、かつ全ページ PNG 合計サイズの増加が +5% 以内であることを確認し、計測結果を `docs/benchmarks/` に記録する。
- A2: ゴールデン PNG と SHA-256 一覧を更新した状態で、`cargo test --locked --offline`（`png::`、`golden`、`fixtures` を含む全テスト）がすべて合格し、PPM の期待値が不変であることを確認する。

## テスト設計

- `adr0123_i1_png_and_zlib_deterministic_on_boundary_inputs`: 空データ、1 バイト、同一バイト連続（長さ 3、4、5、258、32,768、100,000）、周期データ、および擬似乱数データに対して `zlib` と `encode_png` を複数回実行し、出力バイト列が常に同一であることを検証する（`I1`）。
- `adr0123_i2_zlib_and_png_match_reference_with_max_chain_4`: 上記境界入力群、ラン長境界データ、および全ゴールデン画像から生成したフィルタ済み行と `Canvas` について、`src/png.rs` の出力が `MAX_CHAIN = 4` の `src/png/reference.rs` の出力と完全に一致することを検証する（`I2`）。
- `adr0123_i3_png_and_zlib_round_trip_valid`: 上記境界入力群と各種 `Canvas` の出力について、`IHDR`、`IDAT`、`IEND` の順と各チャンクの CRC-32 を検証し、`inflate_zlib` とフィルタ逆変換によって元の入力データと画素列が完全復元されることを検証する（`I3`）。
- A1 の手動およびベンチマーク確認: リリースビルドの `shem render` を用い、`kanikosen.pdf` の 144 dpi と 300 dpi（`--jobs 1` および `--jobs 4`）で `MAX_CHAIN = 128` と `4` を交互 3 回以上計測し、時間の中央値と出力 PNG 合計バイト数の増減率（+5% 以内）を `docs/benchmarks/` に記録する（`A1`）。
- A2 の確認: `SHEM_UPDATE_GOLDEN=1` でゴールデン PNG と `.sha256` ファイルを更新したのち、`git diff` で `*-ppm/` の SHA-256 行に差分がないことを確認し、`cargo test --locked --offline` を全件実行して合格を確かめる（`A2`）。

## トレードオフ

`MAX_CHAIN` を `128` から `4` に下げることで、ハッシュ連鎖探索の打ち切りが早まり、300 dpi をはじめとする高解像度 PNG 出力で大きな高速化を見込める。
さらに、探索回数の上限を変更するだけであるため、実装変更が定数 2 箇所とコメント、文書、および期待値の更新に限られ、バグ混入や保守負荷の増加を最小限に抑えられる。

その一方で、長い一致を取り逃す場合が増えるため PNG ファイルサイズは増加する。
[ADR 0016](0016-options-past-byte-identical-speed.md) の実測では 150 dpi で +3.3% であり、+5% 以内に収まる見込みだが、300 dpi を含む実測値は採択後のベンチマーク（`A1`）で改めて確認する。
また、版をまたいだ PNG バイト列の一致は失われるが、画素単位の一致比較には PPM 出力（[ADR 0007](0007-png-output-resolution-and-cli.md)）を利用できる。

## 参考文献

- [グリフキャッシュ、PNG エンコード、ラスタライズの試作検証と 300 dpi プロファイル調査](../research/2026-12-17-glyph-raster-png-experiments.md)
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0007: PNG の書き出し、解像度、CLI の形](0007-png-output-resolution-and-cli.md)
- [ADR 0011: 出力のバイト列を変えない高速化（フォントの使い回しなど）](0011-speed-up-without-changing-bytes.md)
- [ADR 0015: PNG の書き出し、描画、Flate の展開を、バイト列を変えずに速くする](0015-faster-png-render-and-decoding.md)
- [ADR 0016: 出力のバイト列か振る舞いを変えてさらに速くする案](0016-options-past-byte-identical-speed.md)
- [ADR 0120: PNG フィルタ選択の 1 パス化と Adler-32 計算を高速化する](0120-optimize-png-filter-and-adler32.md)
- [ADR 0121: ページ検査時の PDF オブジェクト・フォントアロケーションを削減する](0121-reduce-check-pages-allocations.md)
- [ADR 0122: ラスタライズの微小線分処理と曲線平坦化を高速化する](0122-optimize-raster-row-piece-and-flatten.md)
