# ADR 0121: check_pages とページ一覧取得のアロケーションを削減する

Status: accepted-pending

## 文脈

[プロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md) によると、`Session::render_pages` はワークスペース再利用により `kanikosen.pdf`（129 ページ、144 dpi）を 2,716 回（3.08 MiB）のアロケーションで描画できる一方、`Session::check_pages` は同条件で 66,234 回（18.64 MiB）、`complex-vertical.pdf`（26 ページ）で 52,234 回（9.28 MiB）のアロケーションを発生させている。
また、`Document::pages` 自体も `kanikosen.pdf` で 8,944 回（8.95 MiB）を確保しており、CLI から `Session::with_jobs` を呼ぶ経路でページ木を重複して走査している場合がある。
既存の検査結果と描画結果を一切変えずに、`check_pages` とページ取得経路のアロケーション回数を削減する。

## 調査した事項

1. [Session::check_with](../../src/render.rs#L3165-L3196) では、`Pages::Borrowed` 経路において毎ページ `let mut ops = Vec::new();` を初期容量 0 で確保し、`interpret_ops` 内で `content::parse` の結果を追加している。
2. `Session::render_pages` がキャッシュ済みの `PreparedPage` を再利用して 2,716 回まで確保を抑えられているのに対し、`check_pages` は全ページの初回パースと命令列構築を一括で担うため、`content::parse` や `Vec::new()` の成長時 `realloc`（`kanikosen` で 833 回、`complex-vertical` で 691 回）が集中している。
3. [CLI の render 経路](../../src/cli.rs) ではページ数を知るための取得と `Session` 構築でページ情報が重複走査される箇所がある。

## 実装すること

既存の診断メッセージ、エラー報告の順序（最初のエラーページの決定性）、および描画画素列を変えずに、以下の 2 点を実装する。

1. **`check_with` と `content::parse` 経路の事前容量確保と一時バッファ再利用**:
   `page.contents.len()` に基づいて `ops` ベクタの初期容量を合理的に予約し、`content::parse` 等の内部一時ベクタ（被演算子スタック等）を `Workspace` に持たせてスレッド内で再利用する。
   また、`Pages::Owned` 経路で `ops` を保持しない場合も、`Workspace` の `ops` バッファを再利用する。
2. **ページ一覧の重複取得の解消**:
   `Session` が既に解決済みのページ一覧またはページ数を参照するメソッドを提供し、CLI 側が `Document::pages` を二重に呼び出す経路をなくす。

## 実装しないこと

- `check_pages` が返す診断、ページ単位のエラー順序、または全ページ事前検査の仕様変更。
- `PreparedPage` に保持するキャッシュの省略（`render_pages` 側の再パースを防ぐため維持する）。

## 不変条件

- I1: 任意の入力 PDF に対して、`check_pages` の成否、エラーメッセージ、警告順序、および後続の `render_pages` の出力画素列が変わらない。
- I2: `kanikosen.pdf`（129 ページ）および `complex-vertical.pdf`（26 ページ）における `Session::check_pages` の `alloc` 回数と `realloc` 回数が実装前より減少する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 正常 PDF と不正演算子を含む複数ページ PDF | 成否、最初のエラーページ、警告順序が実装前と一致する | I1 |
| `kanikosen.pdf` と `complex-vertical.pdf` | `check_pages` の `alloc` と `realloc` が減少する | I2 |

## 受けいれ条件

- A1: 既存の全テスト（`rip`、`cli_and_pdf`、`fixtures`、`limits` を含む）がすべて合格する。
- A2: `GlobalAlloc` カウンタによる計測で、`kanikosen.pdf` と `complex-vertical.pdf` の `check_pages` の確保回数および `realloc` 回数の減少を `docs/benchmarks/` に記録する。

## テスト設計

- `adr0121_i1_check_and_render_unchanged`: 正常 PDF、警告付き PDF、複数ページにまたがる不正 PDF に対して、`check_pages` の結果と `render_pages` の画素列が従来どおりであることを確認する。
- A2 は実装前後の `GlobalAlloc` 計測結果（`allocs`, `reallocs`, `bytes`）を `docs/benchmarks/` に記録して確認する。

## トレードオフ

`Workspace` にパース用の一時ベクタを持たせることでスレッドあたりの常駐メモリは数 KiB 増えるが、ページ数に比例して繰り返されていた小規模 `Vec` の `alloc` と `realloc` を抑えられ、特にマルチスレッド実行時のアロケータ負荷を軽減できる。

## 参考文献

- [shem のさらなる高速化余地に関するプロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md)。
- [ADR 0013](0013-bound-allocations-per-page.md)。
