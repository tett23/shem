# `check_pages` のアロケーション削減計測（[ADR 0121](../adr/0121-reduce-check-pages-allocations.md)）

[ADR 0121](../adr/0121-reduce-check-pages-allocations.md) の受けいれ条件 A2 に基づき、変更前（`523be3b`）と変更後の `Session::check_pages` における `GlobalAlloc` 計測結果（`allocs`, `reallocs`, `bytes`）を記録する。2026-12-17 に作成し、コミット後は変更しない。

## 対象と環境

- PDF 1: `tests/fixtures/golem/kanikosen.pdf`（129 ページ、SHA-256: `6dc0d3fdff93f89c436a3764be91e0385993d740c5b2c3198e6ced5918fc192c`）
- PDF 2: `tests/fixtures/golem/complex-vertical.pdf`（26 ページ、SHA-256: `040f529b1856b7b8112f6fa7d0068106671fcf4f36af23598945fef72ef61cc`）
- 条件: `144 dpi`、`jobs = 1`、release ビルド（`CARGO_INCREMENTAL=0 cargo run --release --locked --offline --example alloc_0121`）
- 計測対象: `Session::from_pages`（`Pages::Borrowed` 経路）および `Session::with_jobs`（`Pages::Owned` 経路）に対する `Session::check_pages`

## 計測結果

| 試料 | 経路 | 指標 | 変更前 | 変更後 | 増減 |
| --- | --- | --- | ---: | ---: | ---: |
| `kanikosen.pdf` (129p) | `Pages::Borrowed` (`from_pages`) | `allocs` | 66,491 | 66,235 | -256 (-0.4%) |
| `kanikosen.pdf` (129p) | `Pages::Borrowed` (`from_pages`) | `reallocs` | 2,086 | 822 | -1,264 (-60.6%) |
| `kanikosen.pdf` (129p) | `Pages::Borrowed` (`from_pages`) | `bytes` | 98,646,460 | 98,336,540 | -309,920 (-0.3%) |
| `kanikosen.pdf` (129p) | `Pages::Owned` (`with_jobs`) | `allocs` | 66,234 | 65,978 | -256 (-0.4%) |
| `kanikosen.pdf` (129p) | `Pages::Owned` (`with_jobs`) | `reallocs` | 833 | 696 | -137 (-16.4%) |
| `kanikosen.pdf` (129p) | `Pages::Owned` (`with_jobs`) | `bytes` | 23,067,004 | 22,809,324 | -257,680 (-1.1%) |
| `complex-vertical.pdf` (26p) | `Pages::Borrowed` (`from_pages`) | `allocs` | 52,284 | 52,236 | -48 (-0.1%) |
| `complex-vertical.pdf` (26p) | `Pages::Borrowed` (`from_pages`) | `reallocs` | 883 | 651 | -232 (-26.3%) |
| `complex-vertical.pdf` (26p) | `Pages::Borrowed` (`from_pages`) | `bytes` | 16,876,336 | 14,717,936 | -2,158,400 (-12.8%) |
| `complex-vertical.pdf` (26p) | `Pages::Owned` (`with_jobs`) | `allocs` | 52,213 | 52,165 | -48 (-0.1%) |
| `complex-vertical.pdf` (26p) | `Pages::Owned` (`with_jobs`) | `reallocs` | 655 | 610 | -45 (-6.9%) |
| `complex-vertical.pdf` (26p) | `Pages::Owned` (`with_jobs`) | `bytes` | 11,606,920 | 11,366,680 | -240,240 (-2.1%) |

## 所見

- `Pages::Borrowed` 経路では `page.contents.len()` に基づく `ops` の事前容量確保（`estimated_ops`）により、`kanikosen.pdf` の `reallocs` が 60.6%、`complex-vertical.pdf` の `reallocs` が 26.3% 減少した。
- `Pages::Owned` 経路でも `Workspace` 内の `ParseScratch`（`operands` と `scopes`）の再利用により、`allocs`・`reallocs`・確保バイト数のすべてが減少した。
