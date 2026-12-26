# ADR 0144: 描画せずに PDF 全ページのピクセル寸法を返す

Status: accepted-pending

## 文脈

Aleph は直接開いた PDF のページ枠を画像の生成前に並べるため、全ページの枚数と描画時のピクセル寸法を要する（Aleph ADR 0357）。寸法を Aleph 側で求めると、shem の箱の選択、回転、`UserUnit`、端数処理と食い違いうる。この ADR は、shem が描画と同じ寸法を JSON で返す CLI を決める。

## 調査した事項

現在の `PageLayout::new` は選んだ箱、dpi、`UserUnit` から幅と高さを求め、90 度または 270 度の回転で入れ替える（[geometry.rs](https://github.com/tett23/shem/blob/0dc3303aaf68b9d80c76d860426fdb58560024d3/src/render/geometry.rs#L7-L25)）。`Document::pages_with_box` はページツリーを歩き、各ページの箱と回転を解決するが、同じ経路で資源と内容ストリームも読む（[pdf.rs](https://github.com/tett23/shem/blob/0dc3303aaf68b9d80c76d860426fdb58560024d3/src/pdf.rs#L697-L846)）。そのため、この関数を `page-info` から呼ぶだけでは、内容を読まずに寸法を返すという目的を満たさない。

現在の `render` は入力バイト列を読んで `Document::parse_with_password` に渡す。明示した `--password` を優先し、省略時に `SHEM_PASSWORD` を使う。既定の dpi は 150、範囲は 1 から 1200、既定の箱は `media` である（[cli.rs](https://github.com/tett23/shem/blob/0dc3303aaf68b9d80c76d860426fdb58560024d3/src/cli.rs#L234-L410)）。`Document::parse_with_password` は既存の暗号化 PDF のユーザーパスワードまたはオーナーパスワードの検証を担う（[pdf.rs](https://github.com/tett23/shem/blob/0dc3303aaf68b9d80c76d860426fdb58560024d3/src/pdf.rs#L274-L284)）。

## 実装すること

`shem page-info` を追加し、入力 PDF の元バイト列の SHA-256、総ページ数、各ページの 1 始まりの番号とピクセル寸法を、一つの JSON オブジェクトで標準出力へ返す。PDF の読込と暗号化 PDF の復号は既存の `Document::parse_with_password` を使う。独立した復号処理や、暗号化されたオブジェクトの直接読込は作らない。

ページツリーを既存の順序と継承規則で歩き、選んだ箱、回転、`UserUnit` だけを解決する幾何専用の経路を `Document` に設ける。既存のページ解決処理と共通の幾何解決を使い、資源、注釈、内容ストリーム、描画前検査は読まない。寸法は描画が使う `PageLayout` と同じ計算に通す。幾何の解決または寸法計算に失敗した場合は、ページ番号を付けて失敗し、JSON は一切出力しない。全ページの結果を確定してから標準出力へ書く。

CLI の使用法、人間向けヘルプ、構造化ヘルプに `page-info` を追加する。引数の重複や未知のオプションは `render` と同じく使用法エラーにする。成功時は終了コード 0、ファイル読込、復号、ページツリー、幾何または出力の失敗は 1、使用法エラーは 64 とする。

## 実装しないこと

ページ内容の妥当性検査、画像の描画、PNG の生成、既存 `render` のページ選択や出力方式の変更はしない。Aleph 固有のページ数、寸法、JSON 出力長の上限も shem の CLI には設けない。

## 型とデータ構造

標準出力は改行で終わる単一の UTF-8 JSON オブジェクトとし、余分な説明文を混ぜない。`pdfSha256` は入力の元バイト列の小文字 64 桁の SHA-256、`page` は 1 から始め、`pages` は欠番と重複のない昇順とする。`width` と `height` は、同条件で描いた PNG の IHDR と一致する正の整数である。`schemaVersion` は 1 とする。

```json
{"schemaVersion":1,"pdfSha256":"<64 lowercase hex digits>","dpi":150,"box":"media","pageCount":2,"pages":[{"page":1,"width":1240,"height":1754},{"page":2,"width":1754,"height":1240}]}
```

## CLI の呼び出しとヘルプ

`--dpi`、`--box`、`--password` の値と既定値は `render` と同じとする。`--password` がないときは `SHEM_PASSWORD` を使い、どちらもないときは空のユーザーパスワードを試す。`--format` や出力パスは受け付けない。

```text
$ shem page-info --dpi 150 --box trim input.pdf
{"schemaVersion":1,"pdfSha256":"...","dpi":150,"box":"trim","pageCount":2,"pages":[{"page":1,"width":1240,"height":1754},{"page":2,"width":1754,"height":1240}]}

$ shem help page-info
usage: shem page-info [--dpi <N>] [--box media|crop|bleed|trim|art] [--password <password>] <input.pdf>

Print schema-versioned JSON containing the PDF SHA-256, page count, and the
pixel width and height of every page at the selected dpi and page box.
No page image is rendered or written. Page numbers start at 1.
```

## 不変条件

- I1: 同じ入力バイト列、箱、dpi に対し、`pages[n - 1]` の幅と高さは `shem render --pages n` が書く PNG の IHDR の幅と高さに一致する。
- I2: 正常な出力では、`pages.len() == pageCount` であり、各要素の `page` はその位置に 1 を足した値、`width` と `height` は正の整数である。
- I3: いずれかのページの幾何が失敗したとき、標準出力は空で、エラーにはそのページ番号を含む。
- I4: 内容ストリームだけが不正な入力でも、全ページの幾何が有効なら `page-info` は内容ストリームをデコードせずに成功する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 1 ページ、既定の箱と dpi | 1 番だけを返し、PNG と寸法が一致する | I1, I2 |
| 2 ページ、2 ページ目の回転が 90 度 | 2 番の幅と高さを入れ替え、順序を保つ | I1, I2 |
| 継承した箱、`UserUnit`、選択した仕上がり箱 | 各 PNG と寸法が一致する | I1 |
| 2 ページ目の箱または `UserUnit` が不正 | JSON は空で、エラーに page 2 を含む | I3 |
| 箱は有効だが内容ストリームが壊れている | 寸法を返し、内容ストリームを読まない | I4 |

## 受けいれ条件

- A1: 可変寸法、継承した箱、異なる箱の選択、回転、`UserUnit` を含む PDF で、全ページの JSON の寸法が PNG の IHDR と一致する。
- A2: 正しいパスワードを明示または `SHEM_PASSWORD` で渡した暗号化 PDF で幾何を返し、誤ったパスワードでは JSON を出さず失敗する。
- A3: 内容ストリームだけが壊れた PDF では `page-info` が成功し、幾何の壊れたページではページ番号付きで失敗する。
- A4: `shem help page-info` と構造化ヘルプがコマンドを説明し、使用法エラー 64 と入力エラー 1 を区別する。

## テスト設計

まず `adr0144_i1` から `adr0144_i4` の契約テストと `adr0144_a2`、`adr0144_a4` の CLI テストを追加する。I1 は `page-info` の JSON と同じ PDF を `render --pages` で出した PNG の IHDR を直接比較し、既定と選択した箱、回転、`UserUnit` を組み合わせる。I3 と I4 は、幾何と内容を別々に壊した試料で、標準出力と終了コードも検査する。A2 は既存の暗号化 PDF の試料を使い、明示パスワード、環境変数、誤ったパスワードを検査する。A4 は `help page-info` と構造化ヘルプの両方を検査する。

## トレードオフ

全ページの幾何を先に確定するため、処理時間と結果の記憶量はページ数に比例する。一方、全ページの内容と画像を読まないので、後から必要なページだけを描く利用者は、未表示ページのデコードと描画を待たずにページ枠を配置できる。

## 参考文献

- Aleph リポジトリの未公開 ADR 0357 草案（直接開いた PDF の必要なページだけを生成する）
- [shem ADR 0088](0088-page-coordinate-map.md)
