# ADR 0133: 内蔵プロファイラのタイマー粒度とアロケーション加算のオーバーヘッドを削減する

Status: accepted-pending

## 文脈

`ADR 0131` の内蔵プロファイラ（`--profile json`）による実測調査（`origin/docs/research-builtin-profiler-findings:docs/research/2026-12-18-builtin-profiler-findings.md`）で、`--profile` 有効時の壁時計時間が通常実行から大きく膨らむ現象が確認された。
具体的には、`tests/fixtures/golem/kanikosen.pdf`（129 ページ、144 dpi PNG、`--jobs 4`）において、プロファイル無効時の経過時間は約 1〜2 秒（`origin/impl/0131-builtin-profiler:docs/benchmarks/2026-12-18-builtin-profiler.md` では第 1 回中央値 `1.3746 s`、第 2 回中央値 `1.8839 s`）であるのに対し、`--profile json` 有効時の `totalUs` は `4.62 s` に達した。

経過時間が膨らむ主因は、描画ループ内の高頻度タイマー計測と `GlobalAlloc` におけるプロセス共有の原子加算にある。
同じ `kanikosen.pdf` の計測では、129 ページ分の文字グリフ描画などで `Canvas::fill` が約 6.5 万回呼ばれ、そのつど `Instant::now()` と経過時間加算が走った結果、`canvasFillUs` の 4 ワーカー累計が `4.28 s`（`renderToWorkspaceUs` 累計 `8.01 s` の過半）を占めた。
さらに、`GlobalAlloc` フックでは約 8 万回の確保（`allocCount = 79,590`、`reallocCount = 5,088`）と対になる解放のすべてで、共有の `AtomicU64` カウンタへ毎回原子演算を発行している。

計測対象とほぼ同じかそれ以上の時間をプロファイラ自身が消費すると、壁時計時間とフェーズ比率に計測歪みが生じ、並列スケーリングや高速化効果の判断を誤らせる。
そのため、出力画像バイト列と既存の `--profile` スキーマ互換性を保ったまま、既定の `--profile` ではタイマー計測をフェーズ・ページ単位へ留め、細粒度タイマーを `--profile-detail` へ分離し、`GlobalAlloc` 集計もワーカー単位の非原子累積へ切り替える。

## 調査した事項

`origin/impl/0131-builtin-profiler:src/raster.rs` のラスタライズ経路では、[src/raster.rs](../../src/raster.rs) の `Canvas::fill`、`Canvas::fill_within`、および `Capture::fill` の 3 箇所すべての先頭に `PhaseGuard::enter(Phase::CanvasFill)` が置かれている。
`Canvas::fill` 系メソッドは 3 つとも呼び出し元から `scratch: &mut Scratch` を受け取り、[src/render.rs](../../src/render.rs) の `Workspace` はワーカーごとに 1 つの `Scratch` を保持してページをまたいで再利用する（[ADR 0014](0014-thread-workspaces-and-faster-check-and-fill.md)）。

`origin/impl/0131-builtin-profiler:src/profile.rs` のタイマー実装では、`PhaseGuard::enter` が `is_enabled()` を確認したうえで `Instant::now()` を呼び出し、`Drop` 時に `start.elapsed().as_nanos()` と `LOCAL.with(...)` によるスレッドローカルへの加算を行っている。
同じファイル内の `JpegScanGuard`、`JpegFrameGuard`、`JpegSubGuard` も同様に、`is_enabled()` が `true` のあいだ毎フレーム・毎スキャンで `Instant::now()` と `LOCAL.with(...)` を実行する。

`origin/impl/0131-builtin-profiler:src/main.rs` の `ProfilingAllocator` は、`alloc`、`alloc_zeroed`、`realloc`、`dealloc` のたびに `profile::record_alloc`、`record_realloc_enter`、`record_realloc_exit`、`record_dealloc` を呼び出す。
`origin/impl/0131-builtin-profiler:src/profile.rs` では、これら 4 つの関数が `ENABLED.load(Ordering::Relaxed)` の後にプロセス全体で共有される 6 個の `static AtomicU64`（`ALLOC_COUNT`、`REALLOC_COUNT`、`DEALLOC_COUNT`、`ALLOC_BYTES`、`LIVE_BYTES`、`PEAK_BYTES`）へ直接 `fetch_add`、`fetch_max`、および `try_update` を行うため、`--jobs 4` の並列実行ではワーカー間で同一キャッシュラインの奪い合いが生じる。

`origin/impl/0131-builtin-profiler:src/cli.rs`、`src/cli/cover_preview.rs`、`src/cli/rip.rs` は、`--profile [text|json]` および環境変数 `SHEM_PROFILE` を解釈して `SessionGuard::start` と `SessionGuard::finish` を呼ぶ。
また、[Cargo.toml](../../Cargo.toml) の `[dependencies]` は空であり、プロファイラ改善でも外部クレートは追加できない（[ADR 0001](0001-scope-golem-contract-and-determinism.md)）。

## 実装すること

1. **細粒度タイマーの既定無効化と `--profile-detail` / `SHEM_PROFILE_DETAIL=1` への分離**:
   `src/profile.rs` に詳細計測フラグ `DETAIL_ENABLED: AtomicBool`（既定値 `false`）と `is_detail_enabled()` を追加する。
   既定の `--profile`（`DETAIL_ENABLED == false`）では、`Instant::now()` の呼び出しをセッション、ワーカー、およびフェーズ/ページ単位（`PdfParse`、`CheckPages`、`RenderToWorkspace`、`EncodePng`、`WriteFile`、`Rip`、`CoverPreview`、および階層 JPEG 画像単位 `record_jpeg_hierarchy_image`）に留める。
   `Canvas::fill`、`Canvas::fill_within`、`Capture::fill` の `Phase::CanvasFill` 計測、および階層 JPEG のフレーム・スキャン単位タイマー（`JpegFrameGuard`、`JpegScanGuard`、`JpegSubGuard`）は、`DETAIL_ENABLED == true` の場合のみ有効化する。
   既定モードでは `canvas_fill_us` および階層 JPEG のサブフェーズ時間（`dhp_us`、`exp_us`、`frame_us`、`scan_us`、`reconstruct_us`、マーカー時間）を `0` として報告し、`render_to_workspace_us >= canvas_fill_us` の包含関係を保つ。

2. **詳細モードにおける `Scratch` / `Workspace` 単位の `Canvas::fill` 累積**:
   詳細計測有効時（`--profile-detail` または `SHEM_PROFILE_DETAIL=1`）でも、グリフ約 6.5 万回ごとの `LOCAL.with(...)` 呼び出しを避けるため、[src/raster.rs](../../src/raster.rs) の `Scratch`（[src/render.rs](../../src/render.rs) の `Workspace` がワーカーごとに保有）にページ内累積用の `canvas_fill_ns: u64`（または専用の補助フィールド）を持たせる。
   `Canvas::fill`、`Canvas::fill_within`、`Capture::fill` は `DETAIL_ENABLED == true` のときだけ経過時間を `scratch` へ通常加算し、`render_to_workspace` 終了時（ページ単位）に 1 回だけ `profile::add_canvas_fill_ns` 経由でワーカー集計へ移す。

3. **スレッドローカル非原子累積による `GlobalAlloc` 原子加算のワーカー終了時 1 回集約**:
   `src/profile.rs` にスレッドローカルの固定長構造体 `AllocAccum`（`Cell<AllocAccum>` および `Cell<bool>` の再入防止ガード）を導入し、`record_alloc`、`record_realloc_enter`、`record_realloc_exit`、`record_dealloc` は毎回共有の `AtomicU64` を叩く代わりにスレッドローカルの通常整数演算のみを実行する。
   スレッドローカルの累積値は、ワーカースレッド終了時（`WorkerGuard::drop`）およびセッション終了時（`SessionGuard::finish`）に 1 回だけグローバル統計へ原子加算・集約する（これにより 4 ワーカー実行時の共有原子操作を十数万回から数回へ減らす）。
   スレッドをまたぐ解放（あるスレッドで確保し別スレッドで解放する場合）によりスレッドローカルの `live_bytes` 差分が負になり得るため、グローバルの現在生存バイト数は符号付き `AtomicI64` で合算し、読み出し時に `0` 以上へ丸め、`peak_bytes` は各ワーカーの局所ピーク合算値と終端 `live_bytes` の大きい方を `alloc_bytes` 以下へクランプして `alloc_bytes >= peak_bytes >= live_bytes` を保証する。
   なお、`--profile-detail` 有効時は必要に応じて従来どおりのグローバル原子追跡または詳細タイミング計測を選択できるよう `DetailMode` を明示する。

4. **CLI・環境変数・ヘルプ・仕様書の更新**:
   `--profile` を解釈する全サブコマンド（`render`、`cover-preview`、`rip`）にブールフラグ `--profile-detail` および環境変数 `SHEM_PROFILE_DETAIL`（`1` / `true` で有効、`0` / `false` / 空で無効、それ以外は使い方エラー）を追加する。
   `ProfileReport` に `detail: bool`（既定 `false`）を追加し、`--profile json`（`detail` フィールド）と `--profile text`（ヘッダ行の `detail=false|true`）へ反映する。
   あわせて [src/cli.rs](../../src/cli.rs)、[src/cli/cover_preview.rs](../../src/cli/cover_preview.rs)、[src/cli/rip.rs](../../src/cli/rip.rs) のヘルプと、[docs/specifications.md](../specifications.md) の `--profile` 記述を更新する。

## 実装しないこと

- `ADR 0131` の JSON スキーマ版（`schemaVersion: 1`）の破壊的変更や既存フィールド名（`canvasFillUs`、`alloc`、`jpegHierarchy` 等）の削除。
- `ProfilingAllocator`（`#[global_allocator]`）自体の撤去（プロファイル無効時の `ENABLED.load(Ordering::Relaxed)` 1 分岐による即時委譲は維持する）。
- `--profile` 以外のサブコマンド（`diff`、`text`、`rip-check`）への新規プロファイル対応。
- 外部プロファイリングクレートの追加（[Cargo.toml](../../Cargo.toml) は変更しない）。
- 出力画像（PNG、PPM、TIFF）、`stdout` 出力、および終了コードの変更。

## 型とデータ構造

`src/profile.rs` の `ProfileReport` とスレッドローカル用 `AllocAccum` を次のように定義・拡張する。
`schemaVersion` は `1` のまま維持し、`detail: bool` を追加することで既存の JSON パーサとの後方互換性を保つ。

```rust
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileReport {
    pub schema_version: u32, // 1
    pub detail: bool,        // false: 既定の粗粒度、true: --profile-detail
    pub command: String,
    pub jobs: usize,
    pub pages: usize,
    pub exit_code: i32,
    pub total_us: u64,
    pub phases: PhaseTotals,
    pub workers: Vec<WorkerProfile>,
    pub alloc: AllocProfile,
    pub jpeg_hierarchy: HierarchicalJpegProfile,
}

#[derive(Clone, Copy, Default)]
struct AllocAccum {
    alloc_count: u64,
    realloc_count: u64,
    dealloc_count: u64,
    alloc_bytes: u64,
    live_delta_bytes: i128,
    peak_bytes: u64,
}
```

[src/raster.rs](../../src/raster.rs) の `Scratch` には詳細計測時のみ用いる `canvas_fill_ns: u64` を追加し、`render_to_workspace` 終了時に取り出してゼロクリアする。
スレッドローカル `AllocAccum` はアロケータフック内部で一切のヒープ確保を行わない固定サイズ `Copy` 値とし、`IN_ALLOC_HOOK: Cell<bool>` による再入防止ガードでスレッドローカル初期化時の再帰呼出しを防ぐ。

## CLI の呼び出しとヘルプ

### 呼び出し構文と実行例

```sh
shem render [--dpi <N>] [--format png|ppm] [--pages <range>] [--jobs <N>]
            [--box media|crop|bleed|trim|art] [--on-unsupported mark]
            [--password <password>] [--profile [text|json]] [--profile-detail]
            <input.pdf> <output directory>
shem cover-preview --finishing FILE [--box trim|bleed] [--dpi N] [--guides] [--pp]
                   [--profile [text|json]] [--profile-detail] INPUT.pdf OUTPUT.png
shem rip INPUT.pdf --plates FILE --job FILE --output DIR
         [--profile [text|json]] [--profile-detail]
```

`--profile-detail` は `--profile` または `SHEM_PROFILE` と併用して細粒度計測（`Canvas::fill` および階層 JPEG フレーム・スキャン計測）を有効化する。
`--profile` も `SHEM_PROFILE` も有効でない状態で `--profile-detail` を単独指定した場合は使い方エラー（終了コード 64）とし、`SHEM_PROFILE_DETAIL=1` のみが設定されて `--profile` が無効な場合は `ADR 0131` の無効時ゼロオーバーヘッド原則に従って計装を行わない。

```sh
$ shem render --jobs 4 --profile json input.pdf out 2> profile.json
$ shem render --jobs 4 --profile json --profile-detail input.pdf out 2> detail.json
$ SHEM_PROFILE=text SHEM_PROFILE_DETAIL=1 shem render --jobs 4 input.pdf out
```

### ヘルプ文面の変更

[src/cli.rs](../../src/cli.rs) の `HELP`（`options of render:`）に次を追加する。

```text
  --profile-detail   also measure per-fill Canvas::fill and JPEG scan timings
                     when profiling is enabled (default: SHEM_PROFILE_DETAIL=1,
                     else disabled)
```

[src/cli/cover_preview.rs](../../src/cli/cover_preview.rs) および [src/cli/rip.rs](../../src/cli/rip.rs) のヘルプにも同様に `--profile-detail` の説明を追加する。

```text
  --profile-detail       --profile 有効時に Canvas::fill 等も細粒度計測する（既定 SHEM_PROFILE_DETAIL）
```

## 不変条件

- `I1`: 任意の有効な入力に対して、`render`（PNG と PPM）、`rip`（TIFF）、`cover-preview`（PNG）の出力ファイル全バイト列、標準出力（`stdout`）、および終了コードは、プロファイル無効時、既定の `--profile`（`text` / `json`）有効時、および `--profile-detail`（または `SHEM_PROFILE_DETAIL=1`）有効時のいずれでも 1 バイトも変わらない。
- `I2`: プロファイル有効時（既定モードおよび詳細モードの双方）のすべての時間値（µs）と確保カウンタ値は非負整数であり、`--jobs 1` 実行時は `total_us >= pdf_parse_us + check_pages_us + render_to_workspace_us + encode_png_us + write_file_us`、包含関係について `render_to_workspace_us >= canvas_fill_us`（既定モードでは `canvas_fill_us == 0`）、各ワーカーについて `worker.elapsed_us >= worker.check_pages_us + worker.render_to_workspace_us + worker.encode_png_us + worker.write_file_us`、確保統計について `alloc_bytes >= peak_bytes >= live_bytes` が常に成り立ち、`--profile json` 出力は `schemaVersion == 1` の有効な JSON として `detail` を含む全必須フィールドを持つ。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空 PDF（0 ページ PDF）をプロファイル無効、`--profile json`、`--profile json --profile-detail` で `render` する | 出力ファイルは生成されず終了コード 0 で一致し、有効時は `pages == 0`、`canvasFillUs == 0`、`totalUs >= pdfParseUs` が成り立つ | I1, I2 |
| 1 ページ PDF（単一描画）を `--jobs 1` でプロファイル無効、`--profile json`、`--profile json --profile-detail` で実行する | 出力画像バイト列と終了コード 0 が一致し、`totalUs >= sum_phases`、既定は `detail == false` かつ `canvasFillUs == 0`、詳細は `detail == true` かつ `renderToWorkspaceUs >= canvasFillUs`、および `allocBytes >= peakBytes >= liveBytes` を満たす | I1, I2 |
| 多数のグリフ（数万回の `Canvas::fill`）を含む複数ページ PDF を `--jobs 4` でプロファイル無効、`--profile json`、`--profile json --profile-detail` で実行する | 出力画像バイト列と終了コード 0 が一致し、既定では `canvasFillUs == 0`、詳細では `renderToWorkspaceUs >= canvasFillUs` となり、`sum(workers.pages) == pages` と `allocBytes >= peakBytes >= liveBytes` を満たす | I1, I2 |
| 不正 PDF、存在しないページ指定、`--profile` 無効時の `--profile-detail` 単独指定、または不正な `SHEM_PROFILE_DETAIL=2` | 引数・環境変数エラーは終了コード 64 で即座に終了し、実行時エラーは終了コード 1 で終了しつつ有効時はレポートを標準エラーへ出力し、各モード間で出力と終了コードが一致する | I1, I2 |

## 受けいれ条件

- `A1`: リリースビルド（`cargo build --release --locked --offline`）の `shem render` で `tests/fixtures/golem/kanikosen.pdf`（129 ページ、144 dpi PNG、`--jobs 4`）をプロファイル無効、既定の `--profile json`、および `--profile json --profile-detail` で交互 3 回以上計測し、既定の `--profile` 有効時の経過時間中央値が改善前の `4.62 s` 比で大幅に短縮されて通常実行（プロファイル無効時）に近づくこと、ならびに `--profile-detail` 指定時に `canvasFillUs` が計測されることを `docs/benchmarks/` に記録する。
- `A2`: `cargo test --locked --offline`（新規追加する `adr0133_i1_*`、`adr0133_i2_*` および既存の `adr0131_*` を含む全ユニットテスト・統合テスト）がすべて合格する。

## テスト設計

- `adr0133_i1_output_bytes_and_exit_code_unchanged_across_profile_modes`: 空 PDF、1 ページ PDF、複数ページ文字主体 PDF、および実行時エラー終了ケースについて、プロファイル無効、`--profile text`、`--profile json`、`--profile json --profile-detail`、`SHEM_PROFILE=json SHEM_PROFILE_DETAIL=1` で `render`（PNG と PPM）、`rip`、`cover-preview` を実行し、出力ファイル全バイト、`stdout`、および終了コードが完全に一致することを検証する（`I1`）。
- `adr0133_i2_default_and_detail_profile_consistency`: `--jobs 1` と `--jobs 4` について、既定の `--profile json` では `detail == false` かつ `canvasFillUs == 0` となること、`--profile-detail` および `SHEM_PROFILE_DETAIL=1` では `detail == true` かつ描画を含む入力で `renderToWorkspaceUs >= canvasFillUs`（`canvasFillUs > 0`）となること、`totalUs >= sum_phases`（`--jobs 1`）、ワーカー別整合性、および `allocBytes >= peakBytes >= liveBytes` が成り立つことを検証する（`I2`）。
- `adr0133_i1_i2_profile_detail_flag_and_env_validation`: `--profile` 未指定かつ `SHEM_PROFILE` 未設定での `--profile-detail` 単独指定と不正な `SHEM_PROFILE_DETAIL=2` が終了コード 64 で失敗すること、ならびに `--profile` 無効時に `SHEM_PROFILE_DETAIL=1` のみ設定されていても計装が無効のまま出力と終了コードが変わらないことを検証する（`I1`, `I2`）。
- `adr0133_i2_thread_local_alloc_accum_flushes_at_worker_and_session_exit`: `src/profile.rs` の単体テストで、複数ワーカー相当のスレッドから `record_alloc` / `record_realloc_enter` / `record_realloc_exit` / `record_dealloc` を実行し、`WorkerGuard` と `SessionGuard` の終了時に `AllocProfile` へ過不足なく集約されて `alloc_bytes >= peak_bytes >= live_bytes` が成立すること、およびプロファイル無効時はスレッドローカルにも加算されないことを検証する（`I2`）。
- `A1` のベンチマーク確認手順: リリースビルドを用い、`tests/fixtures/golem/kanikosen.pdf`（129 ページ、144 dpi PNG、`--jobs 4`）でプロファイル無効、`--profile json`、`--profile json --profile-detail` を交互 3 回以上計測し、経過時間中央値と `totalUs`、`canvasFillUs`、`allocCount` を `docs/benchmarks/` へ記録する（`A1`）。
- `A2` のテスト確認手順: `cargo test --locked --offline` を全件実行して合格を確認する（`A2`）。

## トレードオフ

既定の `--profile` から `Canvas::fill` および階層 JPEG スキャン単位の `Instant::now()` 計測を外すことで、文字主体 PDF でも壁時計時間の歪みを最小限に抑え、並列実行時の真のフェーズ比率（`check_pages`、`render_to_workspace`、`encode_png`、`write_file`）と負荷分散を実時間に近い値で観測できるようになる。
一方で、`Canvas::fill` 自体の所要時間を知りたい場合は `--profile-detail`（または `SHEM_PROFILE_DETAIL=1`）を明示的に追加する手間が生じるが、日常的なボトルネック切り分けではフェーズ単位で十分であり、必要時のみ 1 フラグで詳細化できるため実用上の負担は小さい。

また、`GlobalAlloc` の集計をスレッドローカル `AllocAccum` へ蓄積してワーカー終了時に 1 回だけ共有カウンタへ反映する方式では、別スレッドで確保・解放がまたがる場合の瞬間ピーク値 `peak_bytes` は各ワーカー局所ピークの合算による近似値となる。
しかし、共有 `AtomicU64` に対する毎確保のキャッシュライン競合を排除できる利点が大きく、厳密な `alloc_count`、`realloc_count`、`dealloc_count`、`alloc_bytes`、および `alloc_bytes >= peak_bytes >= live_bytes` の整合性は維持される。

## 参考文献

- `origin/docs/research-builtin-profiler-findings:docs/research/2026-12-18-builtin-profiler-findings.md`（組み込みプロファイラによる実測ボトルネック調査、`totalUs = 4.62 s` 計測記録）
- `origin/impl/0131-builtin-profiler:docs/adr/0131-builtin-phase-and-alloc-profiler.md`（`ADR 0131`: 内蔵プロファイラの設計と不変条件）
- `origin/impl/0131-builtin-profiler:docs/benchmarks/2026-12-18-builtin-profiler.md`（`ADR 0131` 実装時の `--jobs 1` / `--jobs 4` 計測結果）
- [ADR 0001: 目的と版ごとの範囲、Golem との取り決め、決定性の約束](0001-scope-golem-contract-and-determinism.md)
- [ADR 0014: スレッドごとに作業場を持ち、検査と塗りを速くする](0014-thread-workspaces-and-faster-check-and-fill.md)
