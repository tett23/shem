# 画素の中心で塗る `shem rip` の計測（[ADR 0151](../adr/0151-paint-rip-plates-by-pixel-centers-without-dropouts.md)）

2027-01-03 に、文字の多いページの `shem rip` の命令数を、[ADR 0151](../adr/0151-paint-rip-plates-by-pixel-centers-without-dropouts.md) の実装の前後で比べた。
受けいれ条件の A4 の記録である。
後の版には、[ADR 0153](../adr/0153-leave-glyph-contours-without-area-out-of-rip-fills.md) の実装も入っている。

平均は 145.8 億から 146.2 億へ 0.2% 増えた。
この差は、同じ版を繰り返したときの揺れ（前 0.4%、後 1.9%）より小さい。

## 条件

計測には、Apple M1 Max、macOS 27.0 を使った。
二つのバイナリは、どちらも Rust 1.99.1 の `cargo build --release --locked` で作った。

- 前：[`cc3f14b`](https://github.com/tett23/shem/tree/cc3f14b)
- 後：[`2264ebe`](https://github.com/tett23/shem/tree/2264ebe) と同じ `src/`。作ったときの版の番号は 0.1.0-rc14 で、0.1.0-rc15 の前である。

前と後を交互に 3 回ずつ、次のコマンドで動かした。
命令数は `instructions retired` の値である。

```sh
/usr/bin/time -l "$shem" rip "$pdf" --plates plates.json --job job.json --output "$out"
```

CPU の空きが 50% を超えるのを待って始めた。
空きは、始めに 52.6%、終わりに 18.2% で、途中でほかの作業が増えた。
そのため、経過時間は比べない。

## 入力

Golem の見本の本（`law-philosophy`）の 20〜23 ページから、仕上がりの中央の 120 pt 四方だけを残した PDF を使った。
PDF の SHA-256 は `6b3d422a83a5a89269e4279482067d77dbcc78780af7cdb80b75b793ef1ce11c` である。
ページ全体にしなかったのは、2400 dpi では版の標本数の上限を超えるためである。

解像度は 2400 dpi、版は CMYK の 4 版で、どれも 8 bit の連続階調とした。
22 ページは、この範囲に文字が無い。

## 命令数

| 回 | 前 | 後 |
| --- | ---: | ---: |
| 1 | 14,601,238,837 | 14,564,391,910 |
| 2 | 14,594,399,201 | 14,503,111,089 |
| 3 | 14,547,499,897 | 14,780,409,191 |
| 平均 | 14,581,045,978 | 14,615,970,730 |
