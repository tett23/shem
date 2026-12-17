# ADR 0126: 直前行と一致する行で PNG フィルタ種別 2 を即決する

Status: accepted-pending

## 文脈

[ADR 0123](0123-reduce-deflate-max-chain.md) によって Deflate のハッシュ連鎖探索上限が 128 から 4 へ引き下げられた結果、PNG エンコードにおけるフィルタ選択の相対比重が上昇した。
[ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md) の `xctrace` 計測では、`kanikosen.pdf`（129 ページ、`--format png --jobs 1`）に対する `choose_filter_into` の CPU サンプル比率が、144 dpi で 6.1% から 7.3% へ、300 dpi で 11.3% から 13.9% へ上がっている。

一方、[グリフキャッシュ、PNG エンコード、ラスタライズの試作検証と 300 dpi プロファイル調査](../research/2026-12-17-glyph-raster-png-experiments.md) で試作した `exp/png-cpu` ブランチでは、直前行一致時の種別 2 即決を Deflate や Adler-32 の変更と混在させたため、単独の効果を測れていない。
`exp/png-cpu` 全体は、世代タグ付き配列のオフセット計算や行単位の Adler-32 計算によるオーバーヘッドで `--jobs 4` の user CPU 時間が悪化し、一括で棄却された。

しかし、文書ページや背景の余白では同じ内容の走査線が連続するため、直前行と完全一致する行だけで種別 2（Up）を即決する高速パスは、他の変更を切り離せば追加オーバーヘッドが小さく済む見込みがある。
したがって、[ADR 0001](0001-scope-golem-contract-and-determinism.md) と [ADR 0011](0011-speed-up-without-changing-bytes.md) が定める出力バイト完全一致の制約を守ったまま、`choose_filter_into` と `encode_png` における直前行一致時の種別 2 即決を単独で切り出して検証および導入する。

## 調査した事項

### 現在のフィルタ選択と PNG 出力経路

[src/png.rs](../../src/png.rs#L802-L837) の `choose_filter_into` は、まず種別 0（None）の費用 `best_cost` を計算し、`best_cost == 0` であれば即座に `0` を返す。
`best_cost > 0` かつ `prev.is_some()` の場合は、`&[1, 2, 3, 4]` の順に `filter_row_and_cost` を呼び、`sum < best_cost` を満たした種別を採用し、`best_cost == 0` に達した時点でループを打ち切る。

[src/png.rs](../../src/png.rs#L841-L850) の `choose_filter` と [src/png.rs](../../src/png.rs#L860-L888) の `encode_png` は、いずれも `choose_filter_into` を呼び出して各行のフィルタ種別と変換後バイト列を得ている。
`encode_png` は `raw` バッファを `vec![0u8; (stride + 1) * rows.len()]` でゼロ初期化して確保し、各行について `choose_filter_into` が返した `kind` を `out[0]` に書き、`kind == 0` なら元の `row` を、それ以外なら `best_row` を `out[1..]` へコピーする。
なお、`choose_filter_into` は `encode_png` から行ごとに `best_row` と `cand_row` を使い回して呼ばれるため、`best_row` には直前の行の結果が残っている可能性がある。

### `best_cost > 0` かつ `prev == Some(row)` で種別 2 が必ず勝つ数学的証明

行 `row`（長さ $n$、各バイトを $r_0, r_1, \dots, r_{n-1} \in [0, 255]$ とする）に対して、[src/png.rs](../../src/png.rs#L808) の費用関数 `cost(b)` は符号付き 8 ビット整数の絶対値 $|b|_{\text{signed}} = \min(b, 256 - b) \in [0, 128]$ を返す。
`cost(b)` は非負であり、`cost(b) == 0` が成り立つのは $b = 0$ のときに限られるため、あるフィルタ種別の総費用が $0$ になることと、そのフィルタ後の全バイトが $0$ であることは同値である。

前提として、`best_cost == 0` の場合（空行 $n = 0$ および全ゼロ行 $r_0 = \dots = r_{n-1} = 0$）は [src/png.rs](../../src/png.rs#L815-L817) で既に種別 0 が返り、後続の比較には進まない。
そのため、判定に到達する行は常に `best_cost > 0` であり、$n \ge 1$ かつ $r_{x_0} \ne 0$ となる最小の添字 $x_0 \in [0, n)$ が必ず存在する。

次に、`best_cost > 0` かつ `prev == Some(row)` のとき、各フィルタ種別の残差と費用は次のとおりになる。

1. **種別 0（None）**: 残差は `row` 自身であり、前提より総費用は `best_cost >= 1 > 0` である。
2. **種別 1（Sub）**: [src/png.rs](../../src/png.rs#L671) で `BPP = 3`、[src/png.rs](../../src/png.rs#L689-L693) で左隣の画素との差分を定義しているため、$x < \min(3, n)$ の残差は $r_x$、$x \ge \min(3, n)$ の残差は $r_x \text{ wrapping\_sub } r_{x-3}$ となる。特に $r_0 = \dots = r_{n-1} = c$（$c \ne 0$）の非ゼロ定数行では、最初の $\min(3, n)$ バイトが $c$、残りが $0$（すなわち $[c, c, c, 0, 0, \dots]$、$n < 3$ なら長さ $n$ の $[c, \dots]$）となり、総費用は $\min(3, n) \cdot |c|_{\text{signed}} > 0$ である。一般の行でも、非ゼロとなる最小の添字 $x_0$ において、$x_0 < \min(3, n)$ なら残差は $r_{x_0} \ne 0$ であり、$x_0 \ge \min(3, n)$ なら $r_{x_0 - 3} = 0$ より残差は $r_{x_0} \text{ wrapping\_sub } 0 = r_{x_0} \ne 0$ となるため、種別 1 の総費用は必ず $|r_{x_0}|_{\text{signed}} \ge 1 > 0$ になる。
3. **種別 2（Up）**: [src/png.rs](../../src/png.rs#L694-L700) より、すべての $x \in [0, n)$ で残差は $r_x \text{ wrapping\_sub } p_x$ となる。`prev == Some(row)` すなわち全 $x$ で $p_x = r_x$ であるため、`row[0]` や `BPP` の値によらず全バイトの残差が $0$ となり、総費用は $0$ である。
4. **種別 3（Average）と種別 4（Paeth）**: 費用は非負整数の和であるため $0$ 未満にはなり得ず、同点時は小さい種別が優先される（`sum < best_cost` のときのみ更新する）規則の下で費用 $0$ の種別 2 を上回ることはない。

以上より、`best_cost > 0` かつ `prev == Some(row)` が成り立つ任意の行では、種別 0 と種別 1 の費用は必ず $1$ 以上、種別 2 の費用は $0$ となるため、種別 2 が真に最小の費用 $0$ で一意に選ばれ、フィルタ後のバイト列は長さ $n$ の全ゼロ列になる。

## 実装すること

既存の PNG 出力バイト列を 1 バイトも変えずに、以下の 2 点を実装する。

1. **`choose_filter_into` における種別 2 の即決**:
   [src/png.rs](../../src/png.rs#L802-L837) の `choose_filter_into` で、`if best_cost == 0 { return 0; }` の直後かつ `kinds` のループに入る前に `if prev == Some(row)` を判定する。
   一致する場合は、`filter_row_and_cost` による種別 1、2、3、4 の計算をすべて省き、`best_row.fill(0)` で作業バッファをゼロ埋めして `2` を返す。
2. **`encode_png` における直前行一致の活用**:
   [src/png.rs](../../src/png.rs#L860-L888) の `encode_png` は `choose_filter_into` を通じて種別 2 の即決を受け取る。
   さらに、`encode_png` 側の `raw` は確保時に全要素が `0` で初期化されているため、直前行と一致し種別 `2` が選ばれた行では `out[0] = 2` のみを書き込み、`best_row` からのコピーを省略する形としてもよい。
   ただし、`choose_filter`（[src/png.rs](../../src/png.rs#L841-L850)）を含むすべての呼び出し元で一貫した戻り値を得るため、`choose_filter_into` 自体は種別 `2` を返す際に必ず `best_row` の全バイトを `0` に設定する。

## 実装しないこと

- フィルタ選択基準（符号付き絶対値和の最小化および同点時の最小種別優先）や `best_cost == 0` 時の種別 0 優先規則の変更。
- `Paeth` や `Average` の候補除外など、出力 PNG バイト列を変化させるフィルタ候補の限定。
- `Deflate`、`Adler-32`、`CRC-32`、または [src/png/reference.rs](../../src/png/reference.rs) の参照ロジックの変更。
- `tests/golden/` や `tests/fixtures/golem/*.sha256` のゴールデン期待値の変更。

## 不変条件

- I1: 任意のバイト列 `row` と直前行 `prev: Option<&[u8]>` に対して、変更後の `choose_filter(row, prev)` が返す `(kind, filtered_row)` は、[src/png/reference.rs](../../src/png/reference.rs#L255-L286) の参照実装および変更前の `choose_filter` と完全に一致する。
- I2: 任意の `Canvas`（幅 0、高さ 0、1×1、全黒、全白、非ゼロ定数行、連続同一行を含む画像、および全ゴールデン対象画像）に対して、変更後の `encode_png` が出力する PNG バイト列は変更前と 1 バイトも違わない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空行（`row = &[]`、`prev = None` または `prev = Some(&[])`） | `best_cost == 0` により種別 0 と空スライスを返し、参照実装と一致する | I1, I2 |
| 全ゼロ行（`row = [0; n]`、`prev = None` または `prev = Some(row)`） | `best_cost == 0` により種別 0 と全ゼロ列を返し、種別 2 に切り替わらない | I1, I2 |
| 非ゼロ定数行（`row = [c; n]`、$c \ne 0$、`prev = Some(row)`） | 種別 1 の費用 $\min(3, n) \cdot \|c\|_{\text{signed}} > 0$ に勝ち、種別 2 と全ゼロ列を返す | I1, I2 |
| 直前行と同一行（非ゼロの任意バイト列 `row`、`prev = Some(row)`、前の行が非ゼロの `best_row` を残した状態を含む） | 種別 1、3、4 の試算を省きつつ種別 2 と全ゼロ列を返し、参照実装と一致する | I1, I2 |
| 直前行と異なる行（`prev = None`、または `prev = Some(other)` かつ `other != row`） | 高速パスに入らず通常の種別比較を行い、参照実装と完全一致する | I1, I2 |

## 受けいれ条件

- A1: `kanikosen.pdf`（129 ページ）の 300 dpi と 144 dpi の PNG 出力（`--jobs 4`、必要に応じて `--jobs 1` を併記）をリリースビルドでベースラインと交互に 3 回以上計測し、経過時間および user CPU 時間の中央値が悪化しないこと（短縮または同等）を確認して `docs/benchmarks/` に記録する。
- A2: ゴールデン PNG（`tests/golden/*.png`）および `tests/fixtures/golem/*.sha256` を一切変更しない状態で、`cargo test --locked --offline`（`png::`、`golden`、`fixtures` を含む全テスト）がすべて合格する。

## テスト設計

- `adr0126_i1_choose_filter_matches_reference_on_boundaries`: 空行、全ゼロ行（`prev = None` と `prev = Some(row)`）、非ゼロ定数行（`c = 1, 127, 128, 255`、長さ 1、2、3、4、300 バイト）、直前行と同一の任意行、直前行と先頭や末尾のみ異なる行、および擬似乱数行に対して、`choose_filter` の戻り値が `reference::choose_filter` と一致することを確認する（`I1`）。
- `adr0126_i1_choose_filter_into_resets_dirty_best_row`: 事前の呼び出しで非ゼロ値が書き込まれた `best_row` を使い回した状態で `prev == Some(row)` かつ `best_cost > 0` の行を `choose_filter_into` に渡し、戻り値が `2` かつ `best_row` の全バイトが `0` に上書きされることを確認する（`I1`）。
- `adr0126_i2_encode_png_identical_on_equal_rows_and_golden`: 幅 0、高さ 0、連続同一非ゼロ行を含む合成 `Canvas`（全白、横帯、部分一致）および fixture 由来の描画 `Canvas` に対して、変更後の `encode_png` と `reference::encode_png`（または変更前実装）の出力バイト列が完全に一致することを確認する（`I2`）。
- A1 のベンチマーク確認: 変更前後それぞれのリリースビルドで `shem render --dpi 300 --format png --jobs 4` と `--dpi 144 --format png --jobs 4` を `tests/fixtures/golem/kanikosen.pdf` に対して交互 3 回以上計測し、時間の中央値と `diff -rq` による全 129 ページ出力バイト一致を `docs/benchmarks/` に記録する（`A1`）。
- A2 の確認: `git status` で `tests/golden/` と `tests/fixtures/golem/*.sha256` に変更がないことを確認した上で、`cargo test --locked --offline` を実行して全件合格を確かめる（`A2`）。

## トレードオフ

直前行と異なる行では、`prev == Some(row)` のスライス比較が 1 回追加される。
ただし、比較対象が同じ行と直前行で一致しない場合は最初の数バイトで不一致が確定するため比較コストは極めて小さく、一致する余白行や均一帯の行では種別 1、2、3、4 の 4 回のフィルタ計算と費用集計を丸ごと省ける。

また、直前行との比較によって行単位の分岐が一つ増えるものの、`exp/png-cpu` のような Deflate 状態表現の変更や Adler-32 の構造変更を伴わないため、実装と保守の複雑さは最小限に留まる。
単独ベンチマーク（`A1`）で悪化または無効果と判明した場合は、本 ADR の決定を見直して別の施策へ切り替える判断が容易である。

## 参考文献

- [ADR 0123 反映後のさらなる高速化余地に関するプロファイル調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md)
- [グリフキャッシュ、PNG エンコード、ラスタライズの試作検証と 300 dpi プロファイル調査](../research/2026-12-17-glyph-raster-png-experiments.md)
- [src/png.rs](../../src/png.rs#L671-L888) と [src/png/reference.rs](../../src/png/reference.rs#L255-L321)
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0011: 出力のバイト列を変えない高速化（フォントの使い回しなど）](0011-speed-up-without-changing-bytes.md)
- [ADR 0120: PNG フィルタ選択の 1 パス化と Adler-32 計算を高速化する](0120-optimize-png-filter-and-adler32.md)
- [ADR 0123: Deflate のハッシュ連鎖探索上限を 128 から 4 へ引き下げる](0123-reduce-deflate-max-chain.md)
