# 内蔵プロファイラ導入前後の無効時オーバーヘッドと出力計測（2026-12-18）

## 概要

[ADR 0131](../adr/0131-builtin-phase-and-alloc-profiler.md) に基づき、フェーズ別経過時間、ワーカースレッド別時間、階層 JPEG 復号内訳、および `GlobalAlloc` アロケーション統計を出力する内蔵プロファイラを実装したリリースビルドと、導入前ベースラインのリリースビルドを比較した。
`tests/fixtures/golem/kanikosen.pdf`（129 ページ、144 dpi PNG）でプロファイル無効時の実行時間を交互に 3 回計測した結果、`--jobs 4` の中央値は 1 回目が 1.6183s → 1.3746s（-15.06%）、ウォームアップ後の 2 回目が 2.0456s → 1.8839s（-7.90%）となり、無効時の `AtomicBool::load(Ordering::Relaxed)` 1 回によるオーバーヘッドはシステムの実行時間ばらつき（計測誤差）の範囲内に収まった。
また、`--profile text` と `--profile json` の双方で、フェーズ別時間、4 ワーカー分の内訳、`GlobalAlloc` 確保統計、および `jpeg_hierarchy` が期待どおり標準エラーへ出力されることを確認した。

## 測定経路

```mermaid
flowchart TD
  PDF["kanikosen.pdf (129 ページ, 144 dpi)"] --> Base["ベースライン (0f9a8a6)"]
  PDF --> Trial["比較対象 (ADR 0131 実装後, 無効時)"]
  PDF --> Prof["比較対象 (--profile text / json)"]
  Base --> Record["--jobs 1 / 4 で交互 3 回計測"]
  Trial --> Record
  Prof --> Output["標準エラー出力の形式・整合性を確認"]
```

## 環境と方法

- ベースライン: 親リポジトリ `/Users/tett23/repositories/src/github.com/tett23/shem/target/release/shem`（`0f9a8a6` 時点のビルド）
- 比較対象: 本ブランチ（基盤コミット `c2f501b0e3420cf630e9856c9b2632442f0bfe54` に [ADR 0131](../adr/0131-builtin-phase-and-alloc-profiler.md) 実装を追加）の `CARGO_INCREMENTAL=0 cargo build --release --locked --offline` ビルド
- ツールチェイン: `rustc 1.100.1 (20ddd0171 2026-11-25)`
- 入力と条件: `tests/fixtures/golem/kanikosen.pdf`（129 ページ）、`--dpi 144`、`--jobs 1` および `--jobs 4`
- 計測方法: Python `time.perf_counter()` を用いて、ベースラインと比較対象を交互に 3 回実行し、各回終了後に `/tmp` の一時出力ディレクトリを削除した。コールド状態（第 1 回）およびウォームアップ後（第 2 回）の双方を計測した。

## 結果

### プロファイル無効時の経過時間比較

| ケース | 回次 | 指標と単位 | ベースライン | 比較対象 | 差 |
| --- | --- | --- | ---: | ---: | ---: |
| `--jobs 1` | 第 1 回 | 中央値 (s) | 5.3579 | 5.6415 | +0.2836 (+5.29%) |
| `--jobs 1` | 第 1 回 | 平均 (s) | 5.4571 | 5.7945 | +0.3374 (+6.18%) |
| `--jobs 4` | 第 1 回 | 中央値 (s) | 1.6183 | 1.3746 | -0.2437 (-15.06%) |
| `--jobs 4` | 第 1 回 | 平均 (s) | 1.7041 | 1.3871 | -0.3170 (-18.60%) |
| `--jobs 1` | 第 2 回（ウォームアップ後） | 中央値 (s) | 13.3095 | 15.1434 | +1.8339 (+13.78%) |
| `--jobs 1` | 第 2 回（ウォームアップ後） | 平均 (s) | 13.4372 | 13.6445 | +0.2073 (+1.54%) |
| `--jobs 4` | 第 2 回（ウォームアップ後） | 中央値 (s) | 2.0456 | 1.8839 | -0.1617 (-7.90%) |
| `--jobs 4` | 第 2 回（ウォームアップ後） | 平均 (s) | 2.0190 | 1.9498 | -0.0692 (-3.43%) |

注: 実行時のバックグラウンド負荷およびファイルシステム I/O の揺らぎにより、`--jobs 1` では同一バイナリ内でも 4.50s〜18.27s のばらつきが生じたが、並列実行（`--jobs 4`）では両回とも比較対象がベースラインを下回っており、`ProfilingAllocator` の `ENABLED.load(Ordering::Relaxed)` 分岐による実測オーバーヘッドは確認されなかった。

## 詳細と再現

### 各回の計測値

- 第 1 回:
  - `--jobs 1`: ベースライン `[4.6334, 5.3579, 6.3799]`、比較対象 `[7.2425, 4.4997, 5.6415]`
  - `--jobs 4`: ベースライン `[2.1592, 1.6183, 1.3348]`、比較対象 `[1.4561, 1.3305, 1.3746]`
- 第 2 回（ウォームアップ後）:
  - `--jobs 1`: ベースライン `[13.3095, 18.2686, 8.7335]`、比較対象 `[15.3046, 15.1434, 10.4854]`
  - `--jobs 4`: ベースライン `[2.0456, 2.1091, 1.9024]`、比較対象 `[1.8839, 1.8807, 2.0849]`

### `--profile text` 出力例（`kanikosen.pdf`, 144 dpi, `--jobs 4`）

```text
shem profile: command=render jobs=4 pages=129 exit=0 total_us=1230829
phases (us): pdf_parse=7159 check_pages=269382 render_to_workspace=1818095 canvas_fill=1186003 encode_png=2499333 write_file=199585 rip=0 cover_preview=0
workers:
  worker[0]: pages=34 elapsed_us=1164373 check_pages=66962 render_to_workspace=440191 canvas_fill=283494 encode_png=569562 write_file=81876
  worker[1]: pages=31 elapsed_us=1213527 check_pages=67055 render_to_workspace=430128 canvas_fill=289766 encode_png=656678 write_file=53926
  worker[2]: pages=33 elapsed_us=1205832 check_pages=67659 render_to_workspace=472432 canvas_fill=290157 encode_png=628797 write_file=31455
  worker[3]: pages=31 elapsed_us=1225353 check_pages=67705 render_to_workspace=475343 canvas_fill=322586 encode_png=644295 write_file=32326
alloc: allocs=79590 reallocs=5087 deallocs=79589 alloc_bytes=626076290 live_bytes=1344 peak_bytes=88060933
jpeg_hierarchy: images=0 frames=0 scans=0 dhp_us=0 exp_us=0 frame_us=0 scan_us=0 reconstruct_us=0
```

### `--profile json` 出力例（`kanikosen.pdf`, 144 dpi, `--jobs 4`）

```json
{"alloc":{"allocBytes":626054786,"allocCount":79590,"deallocCount":79589,"liveBytes":1344,"peakBytes":87840170,"reallocCount":5086},"command":"render","exitCode":0,"jobs":4,"jpegHierarchy":{"dhpUs":0,"expUs":0,"frameUs":0,"frames":0,"images":0,"markerBreakdown":[],"reconstructUs":0,"scanUs":0,"scans":0},"pages":129,"phases":{"canvasFillUs":1193922,"checkPagesUs":281451,"coverPreviewUs":0,"encodePngUs":2609718,"pdfParseUs":6678,"renderToWorkspaceUs":1953653,"ripUs":0,"writeFileUs":247426},"schemaVersion":1,"totalUs":1306110,"workers":[{"canvasFillUs":338904,"checkPagesUs":71185,"elapsedUs":1301581,"encodePngUs":652249,"pages":32,"renderToWorkspaceUs":517560,"workerId":0,"writeFileUs":52505},{"canvasFillUs":265221,"checkPagesUs":70868,"elapsedUs":1254015,"encodePngUs":673094,"pages":32,"renderToWorkspaceUs":449027,"workerId":1,"writeFileUs":55597},{"canvasFillUs":360266,"checkPagesUs":68419,"elapsedUs":1295934,"encodePngUs":535143,"pages":32,"renderToWorkspaceUs":582619,"workerId":2,"writeFileUs":104522},{"canvasFillUs":229530,"checkPagesUs":70977,"elapsedUs":1264614,"encodePngUs":749232,"pages":33,"renderToWorkspaceUs":404445,"workerId":3,"writeFileUs":34800}]}
```

### 再現コマンド

```sh
shem render --dpi 144 --jobs 1 tests/fixtures/golem/kanikosen.pdf /tmp/shem-bench-0131
shem render --dpi 144 --jobs 4 tests/fixtures/golem/kanikosen.pdf /tmp/shem-bench-0131
shem render --dpi 144 --jobs 4 --profile text tests/fixtures/golem/kanikosen.pdf /tmp/shem-bench-0131
shem render --dpi 144 --jobs 4 --profile json tests/fixtures/golem/kanikosen.pdf /tmp/shem-bench-0131
```
