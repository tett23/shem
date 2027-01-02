# 分版の中断の計測（[ADR 0152](../adr/0152-stop-a-running-separation-from-the-host.md)）

2027-01-02 に、[ADR 0152](../adr/0152-stop-a-running-separation-from-the-host.md) の実装を変更前の `shem.wasm` と比べた。
受けいれ条件の A1 から A3 は、すべて満たした。

| 条件 | 結果 |
| --- | --- |
| A1：版の標本が一致する | 『Surface Works』の全 32 ページと、図録の 3 ページで一致 |
| A2：確認の間隔が 500 ミリ秒以下 | 最長 240 ミリ秒 |
| A3：命令数が変更前より 3% を超えて増えない | 15% 減った |

## 条件

計測には、Apple M1 Max と Node.js v26.15.0 を使った。
二つのモジュールは、どちらも Rust 1.99.1 の `cargo rustc --release --locked --lib --target wasm32-unknown-unknown --crate-type cdylib` で作った。

- 変更前：[`618c7bd`](https://github.com/tett23/shem/tree/618c7bd0682cffd431401cdbad7d6fb87cf841ad)
- 変更後：[ADR 0152](../adr/0152-stop-a-running-separation-from-the-host.md) の実装を、[`50d6633`](https://github.com/tett23/shem/tree/50d6633) の上に載せたもの

計測の間、同じ機械で別の作業が動いていた（ロードアベレージは約 100）。
経過時間は大きく揺れるので、A2 はプロセスの CPU 時間で、A3 は命令数で比べた。

## 入力

| 入力 | ページ数 | PDF の SHA-256 |
| --- | ---: | --- |
| 『Surface Works』 | 32 | `ed7cd5630d19310af08b3cefc5a97c22700c5cb17c05ea7d11b2fc3ce1a6ee1c` |
| 図録（`monet-catalog`、197 MB） | 54 | `6086289575b49614ae303c7b8123fe06fbcf8adf08d41005809ac49bef046c5e` |

どちらも 200 dpi で、PDF の出力インテントを使って分版した。

## A1 と A2：版の一致と確認の間隔

[`pages.ts`](2027-01-02-stop-separation/pages.ts) は、ページごとに、版の一覧と全版の標本の SHA-256、CPU 時間、ホストへの確認から次の確認までの最長の CPU 時間を出す。

```sh
node pages.ts "$wasm" "$pdf" <最初のページ> <間隔> <秒数の上限>
```

『Surface Works』は全ページ、図録は 2、10、18 ページ目を比べ、ハッシュはすべて一致した。

| 入力 | 文書を開いて最初のページ | 2 枚目からのページ |
| --- | ---: | ---: |
| 『Surface Works』（4 回に分けて計測） | 236〜240 ミリ秒 | 最長 75 ミリ秒 |
| 図録 | 85 ミリ秒 | 最長 18 ミリ秒 |

## A3：命令数

[`speed.ts`](2027-01-02-stop-separation/speed.ts) で、『Surface Works』の 11、26、28、31 ページ目を続けて分版した。
命令数は、次のコマンドの `instructions retired` である。

```sh
/usr/bin/time -l node --no-liftoff speed.ts "$wasm" never "$pdf" 10,25,27,30
```

| モジュール | 命令数 |
| --- | ---: |
| 変更前 | 455.8 億 |
| 変更後 | 387.1 億 |

命令数が減った理由は調べていない。
