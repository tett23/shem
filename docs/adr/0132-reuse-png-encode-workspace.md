# ADR 0132: PNG エンコードの作業領域を再利用し、全クリアを省いて一時確保を削減する

Status: accepted-pending

## 文脈

組み込みプロファイラ（`--profile json`）による計測の結果、PNG 出力時はページごとの一時ヒープ確保が総確保バイト数と `realloc` 回数を大きく押し上げていることが分かった。
`origin/docs/research-builtin-profiler-findings` ブランチの調査記録（`docs/research/2026-12-18-builtin-profiler-findings.md`）によると、`kanikosen.pdf`（129 ページ、`--jobs 4`）において PPM 出力（144 dpi）の総確保量が 125.8 MB であるのに対し、PNG 出力は **144 dpi で +500.3 MB（計 626.1 MB）**、**300 dpi で +1.85 GiB（計 1,973.5 MB）**、`reallocCount` は **+902 回**（4,186 回から 5,088 回）に達する。
[前回のプロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md) でも、`encode_png` 単体（144 dpi、`kanikosen.pdf` 129 ページ）が `alloc` 1,032 回、`realloc` 903 回、430.13 MiB（出力 PNG 合計 21.16 MiB の約 20 倍）を消費していた。

一方で、過去の試作では単純なバッファ再利用がかえって実効速度を悪化させた。
[前回のプロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md) で検証された試作 `PngWorkspace` は、確保量を 430.13 MiB から 2.95 MiB（-99.3%）へ削減したものの、Apple M1 Max 上の CLI 実測時間が 144 dpi `--jobs 4` で +6.1%、300 dpi `--jobs 4` で +18.9% 悪化した。
同調査が示したとおり、その主因は試作版が毎ページ実行していた `raw` の `resize(..., 0)` によるゼロ埋めと、ハッシュ表 `head`・連鎖表 `prev` に対する `fill(NONE)` の全クリアコストである。

したがって、外部クレートを追加せず（[ADR 0001](0001-scope-golem-contract-and-determinism.md)）出力 PNG のバイト列を 1 バイトも変えずに（[ADR 0011](0011-speed-up-without-changing-bytes.md)）、ページ単位の巨大バッファとハッシュ表を再利用しつつ、毎ページのゼロ初期化および `fill(NONE)` を構造的に回避する設計を導入する。

## 調査した事項

[Cargo.toml](../../Cargo.toml) の `[dependencies]` は空であり、PNG エンコードと Deflate 圧縮はすべて標準ライブラリのみを用いた自前実装（[src/png.rs](../../src/png.rs)）である。

現在の [src/png.rs](../../src/png.rs#L860-L888) では、`encode_png` がページごとに次のバッファを新規確保し、直後に破棄している。

1. `rows`: `Vec<&[u8]>`（全行スライスのポインタ配列）。
2. `raw`: `vec![0u8; (stride + 1) * rows.len()]`（フィルタ済み全行バッファ、300 dpi では 1 ページあたり十数 MiB に達する）。
3. `best_row` と `cand_row`: 各 `vec![0u8; stride]`（[choose_filter_into](../../src/png.rs#L802-L837) が使用する 2 本の行作業バッファ）。
4. `head` と `prev`: [deflate_with](../../src/png.rs#L479-L633) 内で毎回 `vec![NONE; 1 << HASH_BITS]`（`HASH_BITS = 15`、32 Ki 要素 = 128 KiB）および `vec![NONE; WINDOW]`（`WINDOW = 32768`、32 Ki 要素 = 128 KiB）の計 64 Ki 要素（256 KiB）を確保し、`NONE`（`u32::MAX`）で初期化している。
5. `BitWriter::bytes`・`zlib`・`out`: [BitWriter](../../src/png.rs#L79-L105) が `Vec::with_capacity(data.len() / 8 + 16)` を確保したうえで、[zlib](../../src/png.rs#L647-L652) が `vec![0x78, 0x01]` を `extend` で再確保し、さらに `encode_png` の `out`（初期容量 8 バイト）へ `IHDR` と `IDAT` を書き込むため、1 ページあたり約 7 回の `realloc`（`kanikosen.pdf` 129 ページで +902 回）が生じる。

また、`origin/impl/0124-0128` ブランチの `src/png.rs`（`deflate_with` のハッシュ更新簡素化と同一行フィルタ高速パスを含む）では、直前行と一致した行（`prev == Some(row)`）で `out[1..]` へのコピーを省き、`raw` が事前にゼロ初期化されている前提に依存している箇所がある。
`raw` をゼロ初期化せずに再利用する場合は、その種のスキップ箇所も含めて `out[1..]` の全バイトを必ず上書きする設計にしなければならない。

呼び出し側の [src/render.rs](../../src/render.rs#L3341-L3360) では、`Session::render_pages` が [src/parallel.rs](../../src/parallel.rs#L26-L78) の `parallel::run_with` を通じてワーカーごとに 1 つの [Workspace](../../src/render.rs#L2686-L2709) を生成し、スレッド完了まで使い回している。
しかし、[src/cli.rs](../../src/cli.rs#L332-L342) の `render` は `render_pages` のコールバック内で毎回 `encode_png(canvas)` を呼んでおり、ワーカー間で PNG エンコード用の作業領域を保持する経路がない。

## 実装すること

既存の `encode_png` および `zlib` の出力バイト列を 1 バイトも変えず、かつ [Cargo.toml](../../Cargo.toml) のゼロ依存を維持したまま、以下の 4 点を実装する。

### 1. `PngWorkspace` の導入と `Workspace` / ワーカー毎の再利用経路

[src/png.rs](../../src/png.rs) に再利用可能な作業領域構造体 `PngWorkspace` と、そのバッファに書き出して出力スライスを返す `pub fn encode_png_with<'w>(canvas: &Canvas, ws: &'w mut PngWorkspace) -> &'w [u8]`（および内部用の `zlib_into` / `deflate_into`）を追加する。
既存の公開関数 `pub fn encode_png(canvas: &Canvas) -> Vec<u8>` と `pub fn zlib(data: &[u8]) -> Vec<u8>` のシグネチャと振る舞いは維持し、内部で `PngWorkspace` を用いた共通経路へ委譲する。

[src/render.rs](../../src/render.rs) の `Workspace`（または [src/cli.rs](../../src/cli.rs) の `render` が用いるワーカーローカルな `PngScratch` / `PngWorkspace`）に PNG 作業領域を持たせ、`Session::render_pages` の公開シグネチャを壊さずに全ページで使い回せる経路（`Session` の内部/ワーカー専用メソッドまたはワーカーごとの `PngWorkspace` 受け渡し）を追加する。
さらに、`PngWorkspace` のハッシュ表（`head` と `prev`）は `Default` 構築時にはヒープ確保を行わず、最初の `encode_png_with` 呼び出し時にのみ遅延確保することで、`--format ppm` や `check_pages` のメモリ使用量を増やさない。

### 2. `raw`, `best_row`, `cand_row` の部分拡張と全上書きによるゼロ初期化回避

`raw`、`best_row`、`cand_row` はページ開始時に `clear()` したうえで `resize(..., 0)` を呼ばず、必要長 `need` に対して長さが足りない場合のみ増分を伸ばし、既存長以上の場合は `truncate(need)`（または先頭スライス `&mut buf[..need]` の利用）で長さを合わせる。
これにより、同解像度または縮小サイズの連続ページでは既存領域へのゼロ埋め（`memset`）が一切発生しない。

再利用する `raw` には前ページの値が残るため、各行の出力ループでは `out[0]`（フィルタ種別）と `out[1..]`（フィルタ済み画素）の全バイトを必ず上書きする。
将来または他ブランチの `prev == Some(row)` 高速パスと併用する場合も、`raw` のゼロ初期化に依存したコピー省略を行わず `out[1..].fill(0)` で明示的に埋める。
あわせて、`rows: Vec<&[u8]>` の毎ページ確保をやめ、`canvas.pixels` のスライス走査と直前行参照で直接処理する。

### 3. `deflate_out` と `png_out` の O(1) クリアと直接書き込み

`BitWriter` は独自の `Vec<u8>` を確保せず、`PngWorkspace` 内の `deflate_out: Vec<u8>` へ直接書き込む構造に改める。
`zlib_into` は `deflate_out.clear()`（O(1)、容量保持）のあと `deflate_out.reserve(data.len() / 8 + 22)` で必要容量を事前予約し、先頭に `0x78, 0x01`、続いて Deflate ビット列、末尾に `adler32(data).to_be_bytes()` を同一バッファへ連続出力する。

同様に `encode_png_with` は `png_out.clear()` のあと、`png_out.reserve(deflate_out.len() + 64)` 相当の予約を行ってから PNG シグネチャ、`IHDR`、`IDAT`（`&ws.deflate_out`）、`IEND` を書き込む。
これによって `zlib` 内の中間コピーと `realloc` の連鎖を解消する。

### 4. 世代オフセットなしの `u32` 世代番号ハッシュ表と `prev` の書換時のみ更新

過去の試作で速度悪化を招いた毎ページの `head.fill(NONE)` と `prev.fill(NONE)`（計 64 Ki 要素 = 256 KiB の全クリア）を避けるため、位置にページ間オフセットを加算しないまま全クリアを省く方式を採る。
なお、ページ間で累積位置オフセットを加算し続ける方式は `u32` の 4 GiB 境界でのオフセット再計算と探索ループ内の減算（`candidate >= base` と `candidate - base`）を伴うため採用しない。

ハッシュ表 `head`（`1 << HASH_BITS` = 32,768 要素）には、`u32` 世代番号と `u32` 位置を 1 要素に組にした `Box<[u64; 1 << HASH_BITS]>`（`u32` 換算 64 Ki 要素・256 KiB、上位 32 bit が世代番号 `gen`、下位 32 bit がページ内位置 `pos`；または同容量の `head_pos` + `head_gen` 各 32 Ki 要素）と、現在の世代番号 `gen: u32`（初期値 `1`）を持たせる。
ページ開始時は `gen` を 1 増やすだけであり、1 キャッシュライン内の `u64` ロード 1 回で「上位 32 bit が `self.gen` と一致するか」を判定して、不一致なら `NONE`、一致なら下位 32 bit を候補位置として読む。
`gen` が `u32::MAX` から一周して `0` に戻った場合のみ `head.fill(0)` と `gen = 1` を行う（約 42.9 億ページに 1 回のため償却コストは実質ゼロである）。

一方、連鎖表 `prev`（`WINDOW` = 32,768 要素）は毎ページの `fill(NONE)` を一切行わず、ハッシュ登録の書換時のみ更新する。
現ページ内で有効な候補 `c`（`head` の世代が `self.gen` と一致した位置 `c < i`）は、現ページで `head` に登録された瞬間に `prev[c % WINDOW]` が必ず現ページの値（直前ヘッドが別世代なら `NONE`、同世代なら `< c`）で上書きされている。
さらに探索ループは `i - c <= WINDOW` の範囲内でのみ `prev[c % WINDOW]` を参照するため、同じページの後の位置 `k`（`c < k < i`）が `k - c >= WINDOW` となってスロット `c % WINDOW` を上書き済みであるケースでは、`i - c > k - c >= WINDOW` により必ず先にウィンドウ外として打ち切られる。
（現行の `run_group` が残る経路でも、ラン途中位置 `last` が `prev[last % WINDOW]` を読むのは `last == i - WINDOW` の場合に限られ、続く反復の単調性検査 `next >= last` またはウィンドウ外判定 `i - next > WINDOW` で確実に終了する。）
したがって、`prev` の全クリアを省いても探索結果と出力バイト列は 1 バイトも変わらない。

## 実装しないこと

- 外部クレート（`flate2`、`zlib-rs`、カスタムアロケータ等）の追加（[Cargo.toml](../../Cargo.toml) は変更しない）。
- PNG の行フィルタ選択規則、Deflate 圧縮パラメータ（`WINDOW`、`MAX_CHAIN`、`MAX_MATCH`）、および出力バイト列の変更。
- 公開ライブラリ API である `Session::render_pages` や `encode_png(&Canvas) -> Vec<u8>` のシグネチャ変更・削除。
- `unsafe` コード（`MaybeUninit` による未初期化バッファ参照など）の導入（安全な Rust の `resize` / `truncate` / `clear` のみで実現する）。

## 型とデータ構造

[src/png.rs](../../src/png.rs) に追加する `PngWorkspace` の構造は次のとおりである（全フィールドは非公開とし、外部からは `Default` と `encode_png_with` を通じて利用する）。

```rust
/// Reusable scratch buffers and generational hash tables for PNG encoding.
#[derive(Default)]
pub struct PngWorkspace {
    raw: Vec<u8>,
    best_row: Vec<u8>,
    cand_row: Vec<u8>,
    deflate_out: Vec<u8>,
    png_out: Vec<u8>,
    /// Lazy-allocated Deflate tables:
    /// - `head`: `(gen << 32) | pos` for `1 << HASH_BITS` (32 Ki) buckets.
    /// - `prev`: `WINDOW` (32 Ki) chain entries, updated only on insertion.
    tables: Option<DeflateTables>,
    gen: u32,
}

struct DeflateTables {
    head: Box<[u64; 1 << HASH_BITS]>,
    prev: Box<[u32; WINDOW]>,
}
```

`BitWriter` は出力先バッファを借用する形に変更し、`finish` 時に末尾の端数バイトを書き出して残ビットを確定させる。

```rust
struct BitWriter<'a> {
    bytes: &'a mut Vec<u8>,
    acc: u64,
    count: u32,
}
```

呼び出し側は、`src/render.rs` の `Workspace`（`png: PngWorkspace` フィールド、または `Session` のワーカー毎状態 `(Workspace, PngWorkspace)`）に保持し、`render_pages` 相当のワーカー処理内で `encode_png_with(canvas, &mut ws.png)` の返却スライス `&[u8]` を直接 `write_file` へ渡す。

## 不変条件

- I1: 任意の入力 `Canvas`（幅 0、高さ 0、1×1、同一行連続、ウィンドウ境界 32,768 を跨ぐ入力、サイズ増減を伴う連続呼び出し、世代番号 `u32::MAX` ラップ境界を含む）に対して、使い回された `PngWorkspace` を渡す `encode_png_with` の出力バイト列は、既存の `encode_png`（および [src/png/reference.rs](../../src/png/reference.rs)）の出力バイト列と 1 バイトも違わない。
- I2: 同一の `PngWorkspace` に対して最大寸法以下の `Canvas` を連続して `encode_png_with` で処理するとき、ウォームアップ完了後の定常状態では `GlobalAlloc` による追加のヒープ確保（`alloc`）および再確保（`realloc`）が発生せず 0 回に抑えられる（ページ数に比例した確保が起きない）。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空および最小寸法（`0×0`、`0×4`、`4×0`、`1×1` の `Canvas`） | 使い回し状態でも既存 `encode_png` と出力バイト列が完全一致する | I1 |
| 前ページで非ゼロ画素が書かれた後の全ゼロ行・同一行連続 `Canvas` | `raw`・`best_row` の残留値に影響されず既存 `encode_png` と完全一致する | I1 |
| 小 `Canvas` → 大 `Canvas` → 小 `Canvas` の連続呼び出し（64×64 → 512×512 → 32×32） | バッファ伸長と縮小後も全出力が既存 `encode_png` と完全一致する | I1 |
| `WINDOW`（32,768 B）超の周期・擬似乱数 `Canvas` と世代番号 `u32::MAX` ラップ境界 | 前ページのハッシュ残留や世代一周による誤一致を起こさず完全一致する | I1 |
| 同一サイズ（または縮小サイズ）`Canvas` の連続 10 回呼び出し（初回ウォームアップ後） | 2 回目以降の `alloc` および `realloc` 回数が 0 回である | I2 |

## 受けいれ条件

- A1: リリースビルドの `--profile json` 計測（`kanikosen.pdf` 129 ページ、144 dpi および 300 dpi、`--jobs 4`）で `allocBytes` と `reallocCount` が実装前から大幅に削減されることを確認し、あわせて `--profile` 無効時の通常ベンチマーク（144 dpi と 300 dpi、`--jobs 1` と `--jobs 4`、ベースラインと交互 3 回以上の中央値）で壁時計時間が悪化しない（同等または短縮）ことを確認して `docs/benchmarks/` に記録する。
- A2: `tests/golden/*.png` および `tests/fixtures/golem/*.sha256` を一切変更しない状態で、`cargo test --locked --offline`（`adr0132_i1_...`、`adr0132_i2_...`、`png::`、`golden`、`limits` を含む全テスト）がすべて合格する。

## テスト設計

- `adr0132_i1_workspace_matches_encode_png_on_boundary_and_mixed_sizes`: 単一の `PngWorkspace` に対し、`0×0`、`0×4`、`4×0`、`1×1`、均一・全ゼロ・同一行連続（`prev == Some(row)` 相当を含む）、32,768 B ウィンドウ境界を超える `256×256` 擬似乱数/周期画像、`64×64 → 512×512 → 32×32` のサイズ変動列、および全ゴールデン画像を順に `encode_png_with` へ渡し、すべての出力が単独の `encode_png`（および `reference::encode_png`）とバイト単位で一致することを検証する（`I1`）。
- `adr0132_i1_generation_wrap_resets_hash_table_cleanly`: `PngWorkspace` の世代カウンタ `gen` を `u32::MAX - 1` へ設定した状態で連続 4 ページ（ラップ前・`u32::MAX`・ラップ後 `0→1`・その次のページ）を `encode_png_with` で処理し、前世代のハッシュ値が誤参照されず `encode_png` と完全一致することを検証する（`I1`）。
- `adr0132_i2_steady_state_png_encode_has_zero_alloc_and_realloc`: [tests/limits.rs](../../tests/limits.rs) の `TrackingAllocator` 配下の統合テストとして、1 つの `PngWorkspace` で最初の 1 枚（例: `128×128` 擬似乱数/実画像）をウォームアップしたのち、同サイズおよびより小さいサイズ（`64×64`）の `Canvas` を連続 10 回 `encode_png_with` でエンコードし、2 回目以降の `alloc` / `realloc` 合計回数が `0` であることを検証する（`I2`）。
- A1 の確認手順: 実装前後のリリースビルドで `shem render --profile json --dpi 144 --format png --jobs 4` と `--dpi 300 --format png --jobs 4` を `tests/fixtures/golem/kanikosen.pdf` に対して実行し、`allocBytes` と `reallocCount` の削減量を記録する。さらに `--profile` を外した同一条件（144 dpi と 300 dpi、`--jobs 1` と `--jobs 4`）で交互 3 回以上の壁時計時間中央値を比較し、悪化がないことと `diff -rq` による全 129 ページ出力一致を `docs/benchmarks/` に記録する（`A1`）。
- A2 の確認手順: `git status` で `tests/golden/` と `tests/fixtures/golem/*.sha256` に変更がないことを確認し、`cargo test --locked --offline` を実行して全件合格を確認する（`A2`）。

## トレードオフ

ワーカースレッドごとに `PngWorkspace` を保持するため、スレッド 1 本あたりハッシュ表と連鎖表（`head` 256 KiB と `prev` 128 KiB の計 384 KiB）および最大ページ分の `raw`・`deflate_out`・`png_out`（300 dpi では合計十数 MiB）がスレッド終了まで常駐する。
しかし、[src/parallel.rs](../../src/parallel.rs#L45-L69) の `parallel::run_with` は `std::thread::scope` でスレッドを生成・終了するため、`render` 完了時にこれらの作業領域は確実に解放される。

また、`head` に `u32` 世代番号を組み込むことで、従来の `Box<[u32; 32768]>`（128 KiB）から `Box<[u64; 32768]>`（256 KiB）へテーブルサイズが倍増する。
その代わり、ページ毎の 256 KiB 全クリア（`fill(NONE)`）を完全に省きつつ、オフセット加算方式で生じる探索ループ内の境界判定と 4 GiB 毎の調整を不要にできる。
もしベンチマーク（`A1`）においてテーブル容量増（L2 キャッシュ圧迫）が逆効果になった場合は、`head_gen` を `u16` や `u8` にして 128 KiB〜192 KiB へ縮める選択肢を残せる。

## 参考文献

- [shem のさらなる高速化余地に関するプロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md)
- `origin/docs/research-builtin-profiler-findings` ブランチ `docs/research/2026-12-18-builtin-profiler-findings.md`（組み込みプロファイラによる PNG エンコードの確保量実測）
- [src/png.rs](../../src/png.rs)、[src/png/reference.rs](../../src/png/reference.rs)、[src/render.rs](../../src/render.rs)、[src/cli.rs](../../src/cli.rs)、[src/parallel.rs](../../src/parallel.rs)、[tests/limits.rs](../../tests/limits.rs)
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0011: 出力のバイト列を変えない高速化（フォントの使い回しなど）](0011-speed-up-without-changing-bytes.md)
- [ADR 0013: 細かいメモリ割り当てを減らし、musl の配布物でもスレッドで速くする](0013-fewer-allocations-for-musl-threads.md)
- [ADR 0120: PNG フィルタ選択の 1 パス化と Adler-32 計算を高速化する](0120-optimize-png-filter-and-adler32.md)
- [ADR 0121: check_pages とページ一覧取得のアロケーションを削減する](0121-reduce-check-pages-allocations.md)
- [ADR 0123: Deflate のハッシュ連鎖探索上限を 128 から 4 へ引き下げる](0123-reduce-deflate-max-chain.md)
