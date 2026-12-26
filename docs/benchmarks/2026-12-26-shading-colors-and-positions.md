# シェーディングの色と座標の計測（[ADR 0143](../adr/0143-speed-up-shading-colors-and-positions.md)）

2026-12-26 に、[Shem ADR 0143](../adr/0143-speed-up-shading-colors-and-positions.md) の実装を、[変更前の Shem](https://github.com/tett23/shem/tree/447665ad4e834866b27763897fd4ccc9da260dac) と同じ Mac で比較した。
環境は macOS 27.0 の arm64 で、二つのバイナリは Rust 1.99.1 の `cargo build --release --locked --bin shem` で作った。
実装のコミットは [`7406bec`](https://github.com/tett23/shem/tree/7406bec41cc9904cca912cba6d82b5f020ce7710) である。

## 入力とコマンド

三冊の PDF は [Golem `76e1772ca`](https://github.com/tett23/golem/tree/76e1772ca) を使った[プレビューの調査](https://github.com/tett23/golem/blob/main/docs/research/2026-12-26-preview-speed-investigation.md)で組んだものを再利用した。
元のプロジェクトで `golem build --target pdf --format json --no-notices --source-map` を使った。

| プロジェクト | ページ数 | PDF の SHA-256 |
| --- | ---: | --- |
| `samples/golem-suite-slides` | 33 | `9a348a19b52daad99ef0030ea2a3d2ac28e1efa485fa86e4c0b6b118f9479c01` |
| `manual` | 626 | `fe6f7c7fde1e4904e02b380772268f9a6972557c07f955161e4dbe1f25134143` |
| `samples/math/logic` | 116 | `c2b44239e2798f2d5e7acb6fd8617a88497eacb54d691252d36e563aaec7af19` |

両方のバイナリで次のコマンドを動かし、`instructions retired` を読んだ。
出力の相対パスと各ファイルの SHA-256 も比べた。

```sh
/usr/bin/time -l "$shem" render --jobs 1 --dpi 156 --format ppm "$pdf" "$out"
```

## 命令数と出力

| 入力 | 変更前の命令数 | 実装後の命令数 | 実装後 ÷ 変更前 |
| --- | ---: | ---: | ---: |
| スライド | 559,690,048,746 | 55,269,295,835 | 0.0988 |
| マニュアル、3回の中央値 | 31,617,946,316 | 31,368,057,624 | 0.9921 |
| 数理論理学、3回の中央値 | 5,889,390,967 | 5,938,197,468 | 1.0083 |

スライドの命令数は変更前の約 10 分の 1 であり、A3 の 8 分の 1 以下を満たした。
他の二冊の中央値は変更前の 1.02 倍以下で、A4 を満たした。
この三冊では、どの回も出力の相対パスと各ページの SHA-256 がそろった。

| 入力 | 回 | 変更前の命令数 | 実装後の命令数 |
| --- | ---: | ---: | ---: |
| マニュアル | 1 | 31,981,725,413 | 31,574,747,263 |
| マニュアル | 2 | 31,617,946,316 | 31,368,057,624 |
| マニュアル | 3 | 31,368,115,935 | 31,360,586,816 |
| 数理論理学 | 1 | 5,896,468,639 | 5,948,292,560 |
| 数理論理学 | 2 | 5,889,390,967 | 5,938,197,468 |
| 数理論理学 | 3 | 5,888,928,663 | 5,933,094,445 |

## 合成した入力と分版

合成 PDF は、ADR の試作の計測に使った入力を使った。
通常のページは 200 pt 四方で、Device の3色空間、ICC の4プロファイル、Separation の2色空間、DeviceN の10通りを、各シェーディングに組み合わせた。
軸方向は水平と斜め、放射状は同心円と異なる中心を含めた。
その他に、型1、型4〜7のメッシュ、型0、2、3、4の PDF 関数を使うグラデーション、クリップ、パターン、多数の小さいグラデーションを生成した。
40ページの入力では、1000 pt 四方に、4種の関数と10色空間を組み合わせた。関数は4区分または32区分の補間、指数2.2、狭い区間で色が往復する補間である。

合成 PDF と `tests/fixtures/` の PDF は 156 dpi の PPM に描いた。40ページの入力とエラー用の入力は 72 dpi にした。
分版用には、DeviceCMYK、Separation、DeviceN とオーバープリント、クリップを組み合わせた26ページの PDF/X-4 を使った。
`shem separate --dpi "$dpi" plates.pdf "$out"` と `shem rip plates.pdf --plates plates.json --job "job$dpi.json" --output "$out"` を、72、156、300 dpi で動かした。

| 比較 | 実行組数 | SHA-256 が一致した出力ファイル数 |
| --- | ---: | ---: |
| 合成 PDF の RGB 描画 | 18 | 202 |
| リポジトリの PDF フィクスチャの RGB 描画 | 22 | 212 |
| 分版と製版 | 6 | 753 |

エラーの比較では、0での割り算、0の負のべき乗、負のべき乗を含む区分、範囲の桁あふれ、広い成分範囲を用意した。
それぞれを DeviceRGB、ICC の RGB、Separation と、クリップなし、三角形、右下の矩形の各条件と組み合わせた。
Separation の15例は分版も行った。
60組のうち36組は両方が同じ終了コードと診断を返し、残り24組は両方が成功し、出力をバイト単位で比べて一致した。
