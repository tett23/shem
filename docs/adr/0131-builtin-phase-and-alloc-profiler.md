# ADR 0131: フェーズ別とスレッド別とアロケーションの計測を内蔵するプロファイラを追加する

Status: accepted-pending

## 文脈

現在の `shem` には、製品バイナリ上で処理段階ごとの経過時間、スレッド別稼働時間、および `GlobalAlloc` によるヒープ確保統計をワンショットで出力する内蔵プロファイラがない。
そのため、ボトルネック調査のたびに macOS 専用の `xcrun xctrace` と一時的な計測コード改変を組み合わせており、Linux 環境や Wasm プレビュー（`shem_render`、RGBA 転送、WebGL2 準備、DOM 描画）の定常計測ができない。

[プロファイルとアロケーション調査](../research/2026-12-17-further-speedup-opportunities.md) や [ADR 0123 後の調査](../research/2026-12-18-post-adr0123-speedup-opportunities.md) では、`xctrace` によるサンプリングに加えて、`GlobalAlloc` カウンタをテストバイナリや一時バイナリへ都度埋め込んで計測していた。
しかし、サンプリングと一時改変に頼る運用では、PDF 解析、`check_pages`、`render_to_workspace`、`Canvas::fill`、`encode_png`、`write_file`、`rip`、`cover-preview`、および階層 JPEG（`SOF5` に加えて将来対応する `SOF6`、`SOF7`、`SOF13`〜`SOF15`）の復号段を同一条件で反復比較しにくい。

そこで、外部クレートを追加せず（[ADR 0001](0001-scope-golem-contract-and-determinism.md)）、無効時のオーバーヘッドと出力バイト列への影響を最小に保ったまま、CLI と Wasm プレビューの双方に軽量な内蔵プロファイラを追加する。

## 調査した事項

[Cargo.toml](../../Cargo.toml) の `[dependencies]` は空であり、すべての機能は Rust 標準ライブラリのみで構成されている。
また、[src/json.rs](../../src/json.rs) に外部依存なしの JSON シリアライザ（`Value` と `write`）がすでに存在する。

CLI の入口は [src/main.rs](../../src/main.rs) にあり、[src/cli.rs](../../src/cli.rs#L543-L593) の `run` がサブコマンドを振り分けている。
主要な描画と出力の経路は、[src/cli.rs](../../src/cli.rs#L282-L357) の `render`、[src/cli/cover_preview.rs](../../src/cli/cover_preview.rs#L118-L159) の `preview`、および [src/cli/rip.rs](../../src/cli/rip.rs#L92-L113) の `produce`（[src/rip/pdf.rs](../../src/rip/pdf.rs#L47-L64) の `TiffJob::render_pdf`）である。

描画と並列実行の実装では、[src/pdf.rs](../../src/pdf.rs#L284) の `Document::parse_with_password` と [701 行目](../../src/pdf.rs#L701) の `pages_with_box` が PDF 解析を担い、[src/render.rs](../../src/render.rs#L3282-L3360) の `Session::check_pages`、`check_pages_mark`、`render_pages` が [src/parallel.rs](../../src/parallel.rs#L26-L78) の `parallel::run_with` を通じて最大 `jobs` 本のワーカースレッドを実行する。
各ページ描画では [src/render.rs](../../src/render.rs#L3249-L3277) の `render_to_workspace` が [src/raster.rs](../../src/raster.rs#L1910) と [2035 行目](../../src/raster.rs#L2035) の `Canvas::fill` を呼び出し、その後 [src/png.rs](../../src/png.rs#L860) の `encode_png` と [src/cli.rs](../../src/cli.rs#L262-L280) の `write_file`（または `write_file_with`）で書き出す。

JPEG 復号では、[src/jpeg.rs](../../src/jpeg.rs#L1234-L1325) の `parse` と [src/jpeg/hierarchy.rs](../../src/jpeg/hierarchy.rs#L12-L227) の `Hierarchy` が `DHP`（`0xDE`）、`EXP`（`0xDF`）、`SOF5`（`0xC5`）の階層復号（[ADR 0106](0106-decode-hierarchical-jpeg.md)、[ADR 0115](0115-decode-multicomponent-hierarchical-jpeg.md)）を実装している。
一方、`SOF6`、`SOF7`、`SOF13`〜`SOF15`（`0xC6..=0xC7` と `0xCD..=0xCF`）は [src/jpeg.rs](../../src/jpeg.rs#L1216-L1218) で現在 `unsupported` を返す経路にある。

`GlobalAlloc` の先例として、[tests/limits.rs](../../tests/limits.rs#L15-L68) に `std::alloc::System` を包む `TrackingAllocator` が存在する。
なお、Rust では `#[global_allocator]` をライブラリクレート（`src/lib.rs`）に置くと、独自の `#[global_allocator]` を持つ統合テストバイナリ（[tests/limits.rs](../../tests/limits.rs#L67-L68) 等）とシンボルが衝突する。
そのため、バイナリ用の `#[global_allocator]` は [src/main.rs](../../src/main.rs) 側へ置き、ライブラリ内の計測モジュール（`crate::profile`）が保持する原子フラグと原子カウンタを操作する構造にする必要がある。

Wasm プレビュー側では、[wasm/book-pdf.ts](../../wasm/book-pdf.ts#L58-L158) の `openBookPreviewPdf` が `wasm.shem_render`、RGBA バッファの `slice()` と `putImageData` 転送、および [wasm/proof.ts](../../wasm/proof.ts#L195-L207) の `preparePaperProofCanvas` を経由する WebGL2 準備を実行している。
また、[wasm/book-view.ts](../../wasm/book-view.ts#L143-L563) の `mountBookPreview` がレイアウト計算と DOM 描画（`draw`）を担っている。
両ファイルとも `class` 構文を用いず、クロージャとプレーンなオブジェクトリテラルだけで状態と公開関数を構成している。

## 実装すること

外部依存を一切増やさず（`Cargo.toml` の `[dependencies]` は空のまま）、次の 4 点を実装する。

1. **CLI オプション `--profile` と環境変数 `SHEM_PROFILE` の追加**:
   `shem render`、`shem rip`、`shem cover-preview` の各サブコマンドに `--profile [text|json]` オプションを追加する。
   省略時および無効時は環境変数 `SHEM_PROFILE`（`text`、`json`、または空文字列で無効）を参照し、CLI の `--profile` が環境変数より優先される。
   `--profile` に続けて `text` または `json` が指定された場合はその形式を採用し、値が省略された場合（末尾または次の引数が位置引数や別オプションである場合）は `text` とみなす。
   `--profile=<値>` 形式も受け付け、`text` と `json` 以外の値、重複指定、または不正な `SHEM_PROFILE` 値は終了コード `64` の構文エラーとする。
   プロファイル結果はコマンド終了直前に標準エラー（`err: &mut dyn Write`）へ 1 回で書き出し、標準出力（`stdout`）および生成ファイルには書き込まない。

2. **フェーズ別とスレッド別と階層 JPEG 復号の計測（`crate::profile` モジュール）**:
   [src/lib.rs](../../src/lib.rs) 配下に依存ゼロの `profile` モジュールを新設し、経過時間を `std::time::Instant` によるマイクロ秒（`u64`）で集計する。
   計測対象は、`pdf_parse`（ファイル読込、`Document::parse_with_password`、`pages_with_box`）、`check_pages`（`check_pages`、`check_pages_mark`、および `rip` / `cover-preview` の事前検証）、`render_to_workspace`、`canvas_fill`（`Canvas::fill`）、`encode_png`（PNG 符号化または PPM 書き出し前の画素変換）、`write_file`（一時ファイル作成からリネームまで）、`rip`（`TiffJob::render_pdf` の分版、網点、および TIFF 生成）、`cover_preview`（`render_geometry_v1` と `overlay::apply`）、および `jpeg_hierarchy`（[src/jpeg.rs](../../src/jpeg.rs) と [src/jpeg/hierarchy.rs](../../src/jpeg/hierarchy.rs) における `DHP`、`EXP`、フレーム復号、スキャン復号、再構成、ならびに `SOF5` / `SOF6` / `SOF7` / `SOF13`〜`SOF15` 等のマーカー別内訳）とする。
   [src/parallel.rs](../../src/parallel.rs) の `parallel::run_with` で起動する各ワーカースレッド（`worker_id: 0..threads`）にはスレッドローカル集計器を持たせ、終了時に統合してワーカー別処理時間とページ数を記録する。
   コマンドがエラー（終了コード `1`）で途中終了した場合も、終了時点までに計測されたフェーズとワーカーの集計結果を標準エラーへ出力する。

3. **`GlobalAlloc` アロケーション集計と無効時低オーバーヘッド制御**:
   [src/main.rs](../../src/main.rs) に `std::alloc::System` をラップする `#[global_allocator]`（`ProfilingAllocator`）を定義し、`crate::profile::ENABLED: AtomicBool` が `true` のときだけ `alloc_count`（`alloc` と `alloc_zeroed`）、`realloc_count`、`dealloc_count`、`alloc_bytes`、`live_bytes`、`peak_bytes` を更新する。
   `realloc` 時は旧ブロック解放前に新ブロックを確保する実挙動に合わせて、先に `new_size` を加算してピークを更新した後に旧サイズを減算する（[tests/limits.rs](../../tests/limits.rs#L52-L59) と同等の規則）。
   プロファイル無効時は `ENABLED.load(Ordering::Relaxed)` の 1 回の分岐のみで即座に `System` へ委譲し、フェーズ計測スコープにも入らない。
   なお、`tests/limits.rs` 等のテストクレートで `shem::profile` の集計機能を単体検証するときは、テストクレート側の `TrackingAllocator` から `shem::profile::record_alloc` 等の公開フックを呼ぶか、専用テストバイナリで検証することで `#[global_allocator]` の二重定義を防ぐ。

4. **Wasm プレビュー側（`wasm/book-pdf.ts`, `wasm/book-view.ts`）の計測と取得 API**:
   [wasm/book-pdf.ts](../../wasm/book-pdf.ts) の `openBookPreviewPdf` に第 5 引数 `options?: { profile?: boolean }` を追加し、返却オブジェクトに `profile(): BookPdfProfile | undefined` メソッドを追加する。
   有効時は `performance.now()` を用いて、ページ描画ごとの `shemRenderMs`（`wasm.shem_render`）、`rgbaTransferMs`（`Uint8ClampedArray.slice()`、`new ImageData`、`putImageData`）、`webgl2PrepareMs`（WebGL2 コンテキスト取得、`preparePaperProofCanvas` 実行、2D Canvas 転写）をミリ秒単位で記録する。
   [wasm/book-view.ts](../../wasm/book-view.ts) の `BookPreviewInput` に `profile?: boolean` を追加し、返却オブジェクトに `profile(): BookViewProfile | undefined` を追加して、`draw` ごとの `domDrawMs`（レイアウト更新、`closedBook` / `flatCover` / `spreadView` 生成、`scene.replaceChildren`）を記録する。
   両モジュールとも `class` 構文は使わず、`profile` が未指定または `false` のときは `performance.now()` を呼ばず配列への記録も行わず、`profile()` は `undefined` を返す。

## 実装しないこと

- 外部のプロファイリングクレート、JSON ライブラリ（`serde` 等）、または計測用バイナリ依存の追加。
- `--profile` 指定時の出力画像バイト列（PNG、PPM、TIFF）および `stdout` 出力の形式や内容の変更。
- `shem diff`、`shem text`、`shem rip-check` への `--profile` 対応（本 ADR の対象は `render`、`rip`、`cover-preview` および Wasm プレビューに限定する）。
- OS 固有のハードウェアカウンタ（`perf_event_open` や `kperf`）やコールスタックの定期サンプリング。
- `SOF6`、`SOF7`、`SOF13`〜`SOF15` 自体の JPEG 復号実装（本 ADR では現行の `SOF5` 経路および将来の `SOF6` / `SOF7` / `SOF13`〜`SOF15` 拡張が共用する `src/jpeg.rs` と `src/jpeg/hierarchy.rs` の計測フックとマーカー分類のみを実装する）。

## 型とデータ構造

### Rust 側（`src/profile.rs`）

CLI オプションとレポート構造を次のように定義する。
`ProfileReport` は [src/json.rs](../../src/json.rs) の `Value` へ変換し、`json::write` を用いて JSON 文字列化する。

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFormat {
    Text,
    Json,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileReport {
    pub schema_version: u32, // 1
    pub command: String,     // "render" | "rip" | "cover-preview"
    pub jobs: usize,
    pub pages: usize,
    pub exit_code: i32,
    pub total_us: u64,
    pub phases: PhaseTotals,
    pub workers: Vec<WorkerProfile>,
    pub alloc: AllocProfile,
    pub jpeg_hierarchy: HierarchicalJpegProfile,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhaseTotals {
    pub pdf_parse_us: u64,
    pub check_pages_us: u64,
    pub render_to_workspace_us: u64,
    pub canvas_fill_us: u64,
    pub encode_png_us: u64,
    pub write_file_us: u64,
    pub rip_us: u64,
    pub cover_preview_us: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerProfile {
    pub worker_id: usize,
    pub pages: usize,
    pub elapsed_us: u64,
    pub check_pages_us: u64,
    pub render_to_workspace_us: u64,
    pub canvas_fill_us: u64,
    pub encode_png_us: u64,
    pub write_file_us: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocProfile {
    pub alloc_count: u64,
    pub realloc_count: u64,
    pub dealloc_count: u64,
    pub alloc_bytes: u64,
    pub live_bytes: u64,
    pub peak_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HierarchicalJpegProfile {
    pub images: u64,
    pub frames: u64,
    pub scans: u64,
    pub dhp_us: u64,
    pub exp_us: u64,
    pub frame_us: u64,
    pub scan_us: u64,
    pub reconstruct_us: u64,
    pub marker_breakdown: Vec<JpegMarkerProfile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JpegMarkerProfile {
    pub marker: String, // "SOF0" | "SOF1" | "SOF5" | "SOF6" | "SOF7" | "SOF13" | "SOF14" | "SOF15" など
    pub frames: u64,
    pub scans: u64,
    pub frame_us: u64,
    pub scan_us: u64,
}
```

フェーズ時間の包含関係は次の規則に従う。
`pdf_parse_us`、`check_pages_us`、`render_to_workspace_us`、`encode_png_us`、`write_file_us`、`rip_us`、`cover_preview_us` は互いに重ならない実行段階として計測し、`canvas_fill_us` は `render_to_workspace_us` の内側部分時間、`jpeg_hierarchy` の各時間は呼び出し元フェーズ（`check_pages_us`、`render_to_workspace_us`、`rip_us`、または `cover_preview_us`）の内側部分時間として計測する。
`--jobs 1` で `render` を実行したときは `total_us >= pdf_parse_us + check_pages_us + render_to_workspace_us + encode_png_us + write_file_us` が成り立つ。
`--jobs N`（`N > 1`）では `phases` に全ワーカーの累計時間を合算し、`workers` 配列の各要素に `worker_id` 昇順でワーカーごとの内訳を格納する。

### JSON スキーマ（`--profile json` 出力例）

`--profile json` 指定時、標準エラー末尾へ 1 行の JSON オブジェクト（末尾改行付き）を出力する。

```json
{
  "schemaVersion": 1,
  "command": "render",
  "jobs": 4,
  "pages": 12,
  "exitCode": 0,
  "totalUs": 184210,
  "phases": {
    "pdfParseUs": 14200,
    "checkPagesUs": 38900,
    "renderToWorkspaceUs": 195400,
    "canvasFillUs": 42110,
    "encodePngUs": 210300,
    "writeFileUs": 12800,
    "ripUs": 0,
    "coverPreviewUs": 0
  },
  "workers": [
    {
      "workerId": 0,
      "pages": 3,
      "elapsedUs": 115200,
      "checkPagesUs": 9800,
      "renderToWorkspaceUs": 48100,
      "canvasFillUs": 10400,
      "encodePngUs": 52300,
      "writeFileUs": 3200
    }
  ],
  "alloc": {
    "allocCount": 68120,
    "reallocCount": 1042,
    "deallocCount": 67980,
    "allocBytes": 31457280,
    "liveBytes": 4096,
    "peakBytes": 4194304
  },
  "jpegHierarchy": {
    "images": 1,
    "frames": 2,
    "scans": 2,
    "dhpUs": 45,
    "expUs": 18,
    "frameUs": 820,
    "scanUs": 610,
    "reconstructUs": 110,
    "markerBreakdown": [
      { "marker": "SOF0", "frames": 1, "scans": 1, "frameUs": 390, "scanUs": 300 },
      { "marker": "SOF5", "frames": 1, "scans": 1, "frameUs": 430, "scanUs": 310 }
    ]
  }
}
```

### TypeScript 側（`wasm/book-pdf.ts`, `wasm/book-view.ts`）

```ts
export type BookPdfProfileEntry = Readonly<{
  page: number;
  mode: "2d" | "webgl2";
  shemRenderMs: number;
  rgbaTransferMs: number;
  webgl2PrepareMs: number;
  totalMs: number;
}>;

export type BookPdfProfile = Readonly<{
  entries: readonly BookPdfProfileEntry[];
  totalShemRenderMs: number;
  totalRgbaTransferMs: number;
  totalWebgl2PrepareMs: number;
}>;

export type BookPdfOptions = Readonly<{
  profile?: boolean;
}>;
```

`openBookPreviewPdf` のシグネチャは `openBookPreviewPdf(wasm: BookPdfExports, pdf: Uint8Array, dpi: number, proof?: BookPaperProof, options?: BookPdfOptions)` とし、返却型は `{ pages: readonly PreviewPage[]; close(): void; profile(): BookPdfProfile | undefined }` とする。

```ts
export type BookViewProfileEntry = Readonly<{
  generation: number;
  view: "closed" | "open" | "cover" | "spread";
  domDrawMs: number;
  totalMs: number;
}>;

export type BookViewProfile = Readonly<{
  entries: readonly BookViewProfileEntry[];
  totalDomDrawMs: number;
}>;
```

`BookPreviewInput` に `profile?: boolean` を追加し、`mountBookPreview` の返却オブジェクトに `profile(): BookViewProfile | undefined` を追加する。

## CLI の呼び出しとヘルプ

### 呼び出し構文と実行例

```sh
shem render [--dpi <N>] [--format png|ppm] [--pages <range>] [--jobs <N>]
            [--box media|crop|bleed|trim|art] [--on-unsupported mark]
            [--password <password>] [--profile [text|json]] <input.pdf> <output directory>
shem cover-preview --finishing FILE [--box trim|bleed] [--dpi N] [--guides] [--pp]
                   [--profile [text|json]] INPUT.pdf OUTPUT.png
shem rip INPUT.pdf --plates FILE --job FILE --output DIR [--profile [text|json]]
```

実行例は次のとおりである。

```sh
$ shem render --jobs 4 --profile text input.pdf out
$ shem render --profile=json input.pdf out 2> profile.json
$ SHEM_PROFILE=json shem rip book.pdf --plates plates.json --job job.json --output plates 2> rip-profile.json
$ shem cover-preview --finishing finishing.json --profile json jacket.pdf preview.png 2> cover-profile.json
```

`--profile text` の標準エラー出力例は次のとおりである。

```text
shem profile: command=render jobs=4 pages=12 exit=0 total_us=184210
phases (us): pdf_parse=14200 check_pages=38900 render_to_workspace=195400 canvas_fill=42110 encode_png=210300 write_file=12800 rip=0 cover_preview=0
workers:
  worker[0]: pages=3 elapsed_us=115200 check_pages=9800 render_to_workspace=48100 canvas_fill=10400 encode_png=52300 write_file=3200
alloc: allocs=68120 reallocs=1042 deallocs=67980 alloc_bytes=31457280 live_bytes=4096 peak_bytes=4194304
jpeg_hierarchy: images=1 frames=2 scans=2 dhp_us=45 exp_us=18 frame_us=820 scan_us=610 reconstruct_us=110
```

### ヘルプ文面の変更

`shem --help` の出力（[src/cli.rs](../../src/cli.rs#L24-L114)）の `usage:` および `options of render:` に次を追加する。

```text
usage:
  shem render [--dpi <N>] [--format png|ppm] [--pages <range>] [--jobs <N>]
              [--box media|crop|bleed|trim|art] [--on-unsupported mark]
              [--password <password>] [--profile [text|json]] <input.pdf> <output directory>
  ...
  shem cover-preview --finishing FILE [--box trim|bleed] [--dpi N] [--guides] [--pp]
                     [--profile [text|json]] INPUT.pdf OUTPUT.png
  shem rip INPUT.pdf --plates FILE --job FILE --output DIR [--profile [text|json]]

options of render:
  ...
  --profile [text|json]
                     write phase timings, worker timings and allocation counts to
                     standard error in text (default) or json format (default: the
                     environment variable SHEM_PROFILE, else disabled)
```

`shem cover-preview --help`（[src/cli/cover_preview.rs](../../src/cli/cover_preview.rs#L16-L25)）および `shem rip --help`（[src/cli/rip.rs](../../src/cli/rip.rs#L10-L19)）にも同様に `--profile [text|json]` の行を追加する。

```text
  --profile [text|json]  フェーズ別時間と確保統計を標準エラーに出力する（既定 SHEM_PROFILE、省略時は text）
```

## 不変条件

- `I1`: 任意の有効な入力に対して、`render`（PNG と PPM）、`rip`（TIFF）、`cover-preview`（PNG）の生成ファイルバイト列、終了コード、および `stdout` 出力は、プロファイル無効時、`--profile text` 指定時、`--profile json` 指定時のいずれでも 1 バイトも変わらない。
- `I2`: プロファイル有効時のすべての時間値（µs と ms）および確保カウンタ値は非負の整数または有限数値であり、`--jobs 1` 実行時は `total_us >= sum_phases`（重ならない主段階の総和）、包含フェーズについて `render_to_workspace_us >= canvas_fill_us`、各ワーカーについて `worker.elapsed_us >= worker.check_pages_us + worker.render_to_workspace_us + worker.encode_png_us + worker.write_file_us`、確保統計について `alloc_bytes >= peak_bytes >= live_bytes` が常に成り立ち、`--profile json` 出力は有効な JSON として必須フィールドをすべて持つ。
- `I3`: プロファイル無効時（`--profile` 未指定かつ `SHEM_PROFILE` 未設定または空）、`ProfilingAllocator` は `ENABLED.load(Ordering::Relaxed)` の単一分岐で集計をスキップして `std::alloc::System` へ直接委譲し、計測スコープに入らず、Wasm プレビュー側も `profile` 無効時は計測配列と `performance.now()` 記録を一切行わず `profile()` が `undefined` を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空 PDF（0 ページ PDF）を `render` と `rip` へ渡す | `render` は出力なし（`pages == 0`）で正常終了し（`total_us >= pdf_parse_us`）、`rip` は従来どおりエラー終了し、`--profile` 有無で出力と終了コードが一致する | I1, I2 |
| 複数ページ PDF を `--jobs 4` で `render` する | `workers.len() <= 4` かつ `sum(workers.pages) == pages` となり、各ワーカーの段階総和が `worker.elapsed_us` 以下で、出力画像のバイト列がプロファイル無効時と一致する | I1, I2 |
| 階層 JPEG（`SOF5` を含む PDF、および `SOF6` / `SOF7` / `SOF13`〜`SOF15` を含む未対応 PDF）を `render` する | `SOF5` PDF では `jpeg_hierarchy.images >= 1` とフレームおよびスキャン内訳が記録され、`SOF6`〜`SOF15` PDF では従来どおりエラー終了（コード 1）した上で途中までの集計と標準エラー報告が出力される | I1, I2 |
| 不正 PDF、存在しないページ指定、または不正な `--profile=yaml` / `SHEM_PROFILE=xml` | 引数エラーは終了コード 64 で即座に終了し、実行時エラーは終了コード 1 で終了しつつ有効範囲のレポートを出力し、無効時と終了コードおよびエラー本文が一致する | I1, I2 |
| Wasm プレビュー（`openBookPreviewPdf` と `mountBookPreview`）で `profile: false`/省略 と `profile: true`（2D と WebGL2 両経路）を実行する | 無効時は `profile()` が `undefined` かつ `performance.now()` 未呼出となり、有効時は `shemRenderMs` / `rgbaTransferMs` / `webgl2PrepareMs` / `domDrawMs` に非負値が記録され、描画 Canvas 内容が一致する | I1, I2, I3 |

## 受けいれ条件

- `A1`: `cargo test --locked --offline`（新規追加する `adr0131_i1_*`〜`adr0131_i3_*` を含む全ユニットテストと統合テスト）および `deno test`（`wasm/` 配下の Wasm プレビューテスト）がすべて合格する。
- `A2`: リリースビルド（`cargo build --release --locked --offline`）の `shem render` で `tests/fixtures/golem/kanikosen.pdf`（129 ページ、144 dpi PNG、`--jobs 1` と `--jobs 4`）を計測し、導入前ベンチマークと比較してプロファイル無効時の実行時間オーバーヘッドが計測誤差または +1% 以内に収まること、および `--profile text` と `--profile json` でフェーズ別時間、ワーカー別時間、アロケーション集計、および階層 JPEG 内訳が出力されることを `docs/benchmarks/` に記録する。

## テスト設計

- `adr0131_i1_profile_does_not_change_output_bytes_or_exit_code`: `render`（PNG と PPM）、`rip`、`cover-preview` について、空 PDF、複数ページ PDF、階層 JPEG 含む PDF、およびエラー終了ケースをプロファイル無効、`--profile text`、`--profile json`、`SHEM_PROFILE=json` で実行し、出力ファイル全バイト、`stdout`、終了コードの完全一致を検証する（`I1`）。
- `adr0131_i2_profile_totals_and_json_schema_consistent`: `--jobs 1` と `--jobs 4` の `render`、`rip`、`cover-preview`、および `SOF5` 階層 JPEG 入力について、`--profile json` 出力を [src/json.rs](../../src/json.rs) で構文解析し、全必須フィールドの存在、非負性、`total_us >= sum_phases`、`render_to_workspace_us >= canvas_fill_us`、ワーカー別整合性、`alloc_bytes >= peak_bytes >= live_bytes`、および `jpeg_hierarchy` の内訳記録を検証する（`I2`）。
- `adr0131_i2_hierarchical_jpeg_sof_markers_and_errors`: `SOF5` 階層 JPEG（`DHP` + `EXP` + 差分フレーム）と未対応 `SOF6` / `SOF7` / `SOF13`〜`SOF15` 入力について、マーカー別集計とエラー終了時の計測整合性を検証する（`I2`）。
- `adr0131_i3_disabled_profiler_skips_tracking_and_overhead`: プロファイル無効時は `profile::is_enabled()` が `false` のまま保たれ、集計カウンタが変化しないこと、またテスト用モックアロケータ経路で無効時に原子カウントが増えないことを検証する（`I3`）。
- `adr0131_i1_i2_i3_wasm_preview_profiler`（`wasm/book_test.ts` または `wasm/book_browser_test.ts`）: `openBookPreviewPdf` と `mountBookPreview` の `profile: false`/省略 と `profile: true`（2D 経路および WebGL2 モック/ブラウザ経路）を実行し、無効時は `profile()` が `undefined` かつ `performance.now()` が呼ばれないこと、有効時は `shemRenderMs`、`rgbaTransferMs`、`webgl2PrepareMs`、`domDrawMs` が非負の有限値として取得でき描画結果が不変であることを検証する（`I1`, `I2`, `I3`）。
- `A1` と `A2` の確認: 全テストスイート実行後、リリースビルドで `kanikosen.pdf`（144 dpi、`--jobs 1` と `--jobs 4`）の無効時オーバーヘッドと `--profile` 出力結果を `docs/benchmarks/` に記録する。

## トレードオフ

`#[global_allocator]` を [src/main.rs](../../src/main.rs) に常設することで、プロファイル無効時でもすべてのヒープ確保に `AtomicBool::load(Ordering::Relaxed)` の 1 分岐が追加される。
しかし、この分岐は予測されやすい単一の静的負荷であり、実時間への影響は無視できるほど小さい一方、別バイナリの再ビルドなしに同じ製品バイナリで即座に `--profile` を有効化できる利点が得られる。

また、各フェーズの計測単位を関数境界（`pdf_parse`、`check_pages`、`render_to_workspace`、`Canvas::fill`、`encode_png`、`write_file`、`rip`、`cover_preview`、および階層 JPEG 復号段）に限定し、行単位やピクセル単位のループ内部には計測を置かない。
これにより、プロファイル有効時でも `Instant::now()` 呼び出しによる歪みを抑え、実処理比率に近い内訳を Linux と macOS の双方で定常的に取得できる。

## 参考文献

- [プロファイルとアロケーション調査（2026-12-17）](../research/2026-12-17-further-speedup-opportunities.md)
- [ADR 0123 後の高速化余地調査（2026-12-18）](../research/2026-12-18-post-adr0123-speedup-opportunities.md)
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0007: PNG の書き出し、解像度、CLI の形](0007-png-output-resolution-and-cli.md)
- [ADR 0013: musl スレッドのためのアロケーション削減](0013-fewer-allocations-for-musl-threads.md)
- [ADR 0063: パスワード付き暗号化 PDF の読み込み](0063-read-encrypted-pdf-with-passwords.md)
- [ADR 0090: GPU RIP プレビューと製版出力](0090-gpu-rip-preview.md)
- [ADR 0106: 階層 JPEG の復号](0106-decode-hierarchical-jpeg.md)
- [ADR 0111: 3D 製本プレビューで背とノドを確認する](0111-preview-book-spine-and-gutter.md)
- [ADR 0112: Golem 表紙加工プレビュー](0112-preview-golem-cover-finishing.md)
- [ADR 0115: 多成分階層 JPEG の復号](0115-decode-multicomponent-hierarchical-jpeg.md)
