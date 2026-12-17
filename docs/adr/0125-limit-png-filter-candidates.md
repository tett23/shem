# ADR 0125: PNG 行フィルタ選択の候補から Paeth を除外する

Status: accepted-pending

## 文脈

[ADR 0123 反映後のさらなる高速化余地調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md)により、`MAX_CHAIN` を `4` へ引き下げた後も、300 dpi の PNG 出力では `png::encode_png` が CPU サンプルの 62.2% を占めることが分かった。
特に `choose_filter_into` は、144 dpi の 7.3% から 300 dpi の 13.9% へと相対比重が上昇し、Deflate（43.7%）に次ぐ第 2 のホットスポットになっている。

一方、[ADR 0001](0001-scope-golem-contract-and-determinism.md) のゼロ依存方針により外部ライブラリは追加せず、[Cargo.toml](../../Cargo.toml) の `[dependencies]` は空のまま維持する必要がある。
しかし、[ADR 0007](0007-png-output-resolution-and-cli.md) は同一版内の決定性を保った上で版間の PNG バイト列の変化を許容しており、行フィルタの候補を見直して高速化を図る余地がある。

そのため、`choose_filter_into` の候補から最も計算負荷の高い `Paeth`（種別 `4`）を外し、先行行がある場合の評価候補を `[1, 2, 3]`（種別 `0` と合わせて `{0, 1, 2, 3}`）へ限定することを提案する。
これにより、ゼロ依存のまま 300 dpi PNG 書き出しのフィルタ選択負荷を削減しつつ、水平、垂直、および平均の各予測を残してファイルサイズ増加を抑える。

## 調査した事項

[src/png.rs](../../src/png.rs#L802-L837) の `choose_filter_into` は、最初に種別 `0`（None）の符号付き絶対値和を求め、コストが `0` であれば即座に `0` を返す。
コストが `0` でない場合、先行行 `prev` が `Some` のときは `kinds` として `&[1, 2, 3, 4]` を、先頭行（`prev` が `None`）のときは `&[1, 3]` を順に試し、各候補のフィルタ計算とコスト合算を `filter_row_and_cost` で実行する。

[src/png.rs](../../src/png.rs#L655-L669) の `paeth` および `with_filtered!` マクロの種別 `4` 経路（[src/png.rs](../../src/png.rs#L724-L732)）は、他のフィルタ種別と異なり 1 バイトごとに `l`、`u`、`ul` の 3 入力を用いた `i16` 加減算、3 回の絶対値計算、および 2 回の条件分岐を伴う。
これに対し、種別 `1`（Sub）、種別 `2`（Up）、および種別 `3`（Average）は単純な差分または 2 バイト平均の計算だけで構成され、スライス走査として自動ベクトル化しやすい。

なお、`pub fn paeth` 自体は PNG 出力専用ではなく、PDF の予測子復号（[src/pdf/filter.rs](../../src/pdf/filter.rs#L683)）およびテスト用 PNG 復号（[src/image.rs](../../src/image.rs#L135)）でも使用されている。
したがって、PNG 出力のフィルタ候補から種別 `4` を外しても、`paeth` 関数自体は公開 API および復号処理のために削除せず残す必要がある。

参照実装とテストでは、[src/png/reference.rs](../../src/png/reference.rs#L255-L286) の `choose_filter` および [src/png/tests.rs](../../src/png/tests.rs#L257-L290) の `reference_choose_filter` が `0..5u8` の全 5 種別から最小コストを選んでいる。
また、[src/png/tests.rs](../../src/png/tests.rs#L313) と [src/png/reference_tests.rs](../../src/png/reference_tests.rs#L100) は本実装と参照実装の `choose_filter` の一致を検証しており、ゴールデン期待値は [tests/common/images.rs](../../tests/common/images.rs) によって `tests/golden/*.png` と `tests/fixtures/golem/*.sha256` で管理されている。
なお、PPM のバイト列は画素のみで決まるため（[ADR 0007](0007-png-output-resolution-and-cli.md)）、フィルタ候補を変更しても `.sha256` 内の PPM 期待値は変化しない。

ただし、[ADR 0123 反映後のさらなる高速化余地調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md) の時点で、`Paeth` 除外による実時間短縮幅および PNG ファイルサイズ増減率の試作計測は未実施である。

## 候補の比較とアルゴリズム変更

フィルタ候補の限定については、`Paeth` のみを除外する案に加え、候補数をさらに削減する案を比較した。

| 候補案 | 先行行ありの候補 | 先行行なしの候補 | 計算負荷の削減根拠 | PNG サイズへの影響と採用判断 |
| --- | --- | --- | --- | --- |
| 現行（5 種） | `[0, 1, 2, 3, 4]` | `[0, 1, 3]` | 基準（300 dpi で `choose_filter_into` が CPU サンプルの 13.9%） | 基準（現行） |
| `Paeth` 除外（採用案） | `[0, 1, 2, 3]` | `[0, 1, 3]` | 最重量の 3 入力分岐予測 `paeth` を完全に外し、先頭行の規則を変えない | `Sub`、`Up`、`Average` が残るため増加は最小限に収まる見込み（未計測、採用） |
| `Sub` と `Up` 限定 | `[0, 1, 2]` | `[0, 1]` | `Paeth` に加え `Average`（種別 `3`）も省き評価回数を 1 回減らす | 縦横平均で残差が小さくなる文字縁や階調でサイズ増の懸念があり、`Average` 除外の根拠が不足（不採用） |
| 白紙行以外 `Up` 固定 | `{0, 2}` | `{0}` | 複数候補のコスト比較自体をほぼ省く | 横方向連続や先頭行で圧縮が効かずサイズ増大の恐れがある（不採用） |

比較の結果、最も根拠が明確な `Paeth` 除外（`[1, 2, 3]`）を採用案とする。
`choose_filter_into` の中で 3 入力の演算と条件分岐が集中する種別 `4` のみを取り除くため、先頭行（`prev` が `None`）の振る舞いを変える必要がなく、水平、垂直、および平均の 3 予測が残ることで PNG サイズへの影響を最小限に抑えられる。

変更後のアルゴリズムでは、各行 `row` と直前行 `prev` に対し、まず種別 `0`（None）の符号付き絶対値和を計算し、合計が `0` なら `0` を返す。
合計が `0` より大きい場合は、`prev` が `Some` なら `[1, 2, 3]`、`prev` が `None` なら `[1, 3]` を順に評価し、厳密に小さいコストが得られたときだけ最良候補とバッファを更新して、合計が `0` に達したら打ち切る。
同点時は番号の小さい種別が優先され、`prev` が `None` のときに種別 `2` は種別 `0` と同一となるため、この手順は候補 `{0, 1, 2, 3}` 全体から最小コスト（同点時は最小種別）を選ぶことと等価である。

## 実装すること

1. **`choose_filter_into` と参照実装の候補限定**:
   [Cargo.toml](../../Cargo.toml) は変更せず、[src/png.rs](../../src/png.rs#L820-L824) の `choose_filter_into` において `prev.is_some()` の候補スライスを `&[1, 2, 3, 4]` から `&[1, 2, 3]` に変更する（`prev.is_none()` の `&[1, 3]` と同点時最小種別優先の規則は維持する）。
   あわせて、[src/png/reference.rs](../../src/png/reference.rs#L277-L286) の `choose_filter` および [src/png/tests.rs](../../src/png/tests.rs#L286-L289) の `reference_choose_filter` の評価範囲を `0..5u8` から `0..4u8` へ更新する。
   なお、`pub fn paeth`（[src/png.rs](../../src/png.rs#L655-L669)）は [src/pdf/filter.rs](../../src/pdf/filter.rs#L683) および [src/image.rs](../../src/image.rs#L135) で使用するため残す。
2. **仕様書および関連 ADR の更新**:
   [docs/specifications.md](../specifications.md#L57) の PNG 行フィルタ規則を「四つの型（None、Sub、Up、Average の種別 `0`〜`3`）のうち、フィルタ後のバイトを符号つきとみなした絶対値の和が最も小さいもの（同じなら番号の小さいもの）を選ぶ」へ更新し、本 ADR へのリンクを付ける。
   あわせて、[docs/specifications.md](../specifications.md#L1393) の 5 種類を試す記述を更新し、[ADR 0007](0007-png-output-resolution-and-cli.md) の `Status` 行に本 ADR による部分置き換え（PNG 行フィルタ候補）を記録する。
3. **ゴールデン PNG と SHA-256 一覧の更新および版管理**:
   [ADR 0007](0007-png-output-resolution-and-cli.md) に従い、`SHEM_UPDATE_GOLDEN=1` で `tests/golden/*.png` および `tests/fixtures/golem/kanikosen.sha256`、`complex-horizontal.sha256`、`complex-vertical.sha256` の PNG 期待値を再生成する。
   再生成後は、`.sha256` 内の PPM エントリ（`*-ppm/`）に変化がないことを差分で確認する。
   本変更を含むリリースでは [ADR 0007](0007-png-output-resolution-and-cli.md) に従いパッチバージョンを上げ、リリースノートに PNG バイト列の変更を明記する。

## 実装しないこと

- 外部 PNG エンコーダまたは外部圧縮ライブラリの追加（[Cargo.toml](../../Cargo.toml) は変更しない）。
- `Average`（種別 `3`）の除外（`[1, 2]` 限定）、`Up` 固定、またはコスト `0` 以外の閾値による早期打ち切りの導入。
- `src/png.rs` の `paeth` 関数の削除、および PDF 予測子や PNG デコーダの挙動変更。
- Deflate の `MAX_CHAIN`、Huffman 符号化、Adler-32、CRC-32、および PPM 出力形式の変更。

## 不変条件

- I1: 任意の `Canvas` および行入力（`row`、`prev`）に対して、同一版内のすべての実行で `choose_filter_into`、`choose_filter`、および `encode_png` は常に同一のフィルタ種別、フィルタ済み行、および PNG バイト列を返す。
- I2: 任意の行入力（`row`、`prev`）に対して、`choose_filter_into` および `choose_filter` は候補集合 `{0, 1, 2, 3}` の中から符号付き絶対値和が最小となるフィルタ種別（同点時は最小種別）と対応するフィルタ済み行を選択し、種別 `4`（Paeth）を返さない。
- I3: 任意の `Canvas` に対して、`encode_png` が出力する PNG バイト列は `IHDR`、`IDAT`、`IEND` のチャンク順と正しい CRC-32 を持ち、`IDAT` を zlib 復号して行フィルタを逆変換した画素列が元の `Canvas` の画素列と完全に一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `0×0` の `Canvas` および長さ `0` バイトの行 | 常に同一の出力を返し、種別 `0` が選ばれ、復号および逆変換後も空画素に一致する | I1, I2, I3 |
| `1×1` の `Canvas`（1 画素 `3` バイト） | 常に同一の出力を返し、候補 `{0, 1, 2, 3}` 内の最小コスト種別が選ばれ、種別 `4` は選ばれず、復号後に元の 1 画素に一致する | I1, I2, I3 |
| 白紙行（全バイト `0` の行、および幅 `2` 画素以上の全バイト `255` の行） | 全バイト `0` は種別 `0` がコスト `0` で選ばれ、全バイト `255` は先頭行で種別 `1`、2 行目以降で種別 `2` が選ばれ、復号後に元画素に一致する | I1, I2, I3 |
| 直前行と同一行（`prev == Some(row)` かつ非ゼロを含む行） | 種別 `0` のコストが正のとき種別 `2`（Up）がコスト `0` で選ばれ、復号後に元行に一致する | I1, I2, I3 |
| グラデーション行（`Paeth` が 5 種中の最小コストとなりうる斜め階調および連続増分パターン） | 種別 `4` は選ばれず候補 `{0, 1, 2, 3}` 内の最小コスト種別（同点時は最小種別）が選ばれ、復号後に元画素に一致する | I1, I2, I3 |

## 受けいれ条件

- A1: `tests/fixtures/golem/kanikosen.pdf`（129 ページ）の 300 dpi PNG 出力（`--jobs 1` および `--jobs 4`）をリリースビルドで変更前後交互 3 回以上計測し、経過時間の中央値が変更前より短縮され、かつ全ページ PNG 合計サイズの増加が +5% 以内であることを確認して `docs/benchmarks/` に記録する（参考値として 144 dpi の同条件も併せて計測および記録する）。
- A2: ゴールデン PNG と SHA-256 一覧を更新した状態で、`cargo test --locked --offline`（`png::`、`golden`、`fixtures` を含む全テスト）がすべて合格し、`tests/fixtures/golem/*.sha256` 内の PPM 期待値が不変であることを確認する。

## テスト設計

- `adr0125_i1_filter_and_png_deterministic_on_boundary_inputs`: `0×0`、`1×1`、全ゼロ行、全 `255` の白紙行、直前行と同一行、グラデーション行、および擬似乱数行を含む境界 `Canvas` 群に対して `choose_filter` と `encode_png` を複数回実行し、返却値が常に同一であることを検証する（`I1`）。
- `adr0125_i2_choose_filter_selects_min_cost_in_kinds_0_to_3`: 上記境界行群（`prev = Some` で 5 種中 `Paeth` が最小コストになる斜め階調行を含む）および 2,000 行の擬似乱数入力（`prev = None` と `Some`）について、`choose_filter` の結果が候補 `{0, 1, 2, 3}` の総当たり最小コスト種別（同点時は最小種別）と一致し、返却種別が `<= 3` であることを検証する（`I2`）。
- `adr0125_i3_encode_png_round_trip_matches_canvas_pixels`: `0×0`、`1×1`、白紙ページ、同一行反復ページ、グラデーション画像、および擬似乱数画像の `Canvas` 群に対して、`encode_png` のチャンク構造（`IHDR`、`IDAT`、`IEND`）と CRC-32 を検証し、`inflate_zlib` と行フィルタ逆変換で復元した画素列が元の `Canvas::pixels` と一致することを検証する（`I3`）。
- A1 のベンチマーク確認手順: リリースビルドの `shem render` を用い、`kanikosen.pdf` の 300 dpi および 144 dpi（`--jobs 1` と `--jobs 4`）で変更前と変更後を交互 3 回以上計測し、経過時間の中央値と全ページ PNG 合計バイト数の増減率（+5% 以内）を `docs/benchmarks/` に記録する（`A1`）。
- A2 の確認手順: `SHEM_UPDATE_GOLDEN=1` でゴールデン PNG と `.sha256` ファイルを更新したのち、`git diff` で `*-ppm/` の SHA-256 行に変化がないことを確認し、`cargo test --locked --offline` を全件実行して合格を確かめる（`A2`）。

## トレードオフ

`Paeth`（種別 `4`）を候補から除外することで、300 dpi PNG 書き出しにおける 3 入力予測計算と条件分岐の負荷を削減でき、実装変更も候補スライスと参照テストの小さな修正に留められる。

一方で、斜め方向の連続的な階調変化を多く含む画像領域では、種別 `4` を選ぶ場合に比べて残差が増え、PNG ファイルサイズが増加しうる。
ただし、[ADR 0007](0007-png-output-resolution-and-cli.md) のもとで画素比較用には影響を受けない PPM 出力が提供されており、実際の速度改善幅とサイズ増（+5% 以内）は採択後のベンチマーク（`A1`）で確かめる。

## 参考文献

- [ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md)
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0007: PNG の書き出し、解像度、CLI の形](0007-png-output-resolution-and-cli.md)
- [ADR 0015: PNG の書き出し、描画、Flate の展開を、バイト列を変えずに速くする](0015-faster-png-render-and-decoding.md)
- [ADR 0120: PNG フィルタ選択の 1 パス化と Adler-32 計算を高速化する](0120-optimize-png-filter-and-adler32.md)
- [ADR 0123: Deflate のハッシュ連鎖探索上限を 128 から 4 へ引き下げる](0123-reduce-deflate-max-chain.md)
- PNG Specification (Third Edition), 9 Filtering (https://www.w3.org/TR/png-3/#9Filters)
