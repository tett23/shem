# ADR 0079: 再構築した表のオブジェクトストリームを復号する

Status: accepted-pending

## 文脈

相互参照の表が壊れた PDF は、ファイルを走査して表を作りなおす（[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md)）。
暗号化した PDF は、trailer の `Encrypt` から鍵を求め、文字列とストリームを復号して読む（[ADR 0063](0063-read-encrypted-pdf-with-passwords.md)）。
二つを実装した今、表が壊れていて、しかもオブジェクトストリームを持つ暗号化 PDF は開けない。
[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) は、作りなおすときにオブジェクトストリームを伸長して中のオブジェクトを表に入れると決めた。
しかし、その時点ではまだ鍵を開いていないので、暗号化したオブジェクトストリームを伸長できない。
この ADR は、作りなおす途中で鍵を開く時点を決め、この組み合わせの PDF を開けるようにする。

## 調査した事項

- 文書を読む関数は、表を作りなおした後に鍵を開く。表を作りなおすのは [src/pdf.rs:236](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/src/pdf.rs#L236) で、鍵を開くのは [src/pdf.rs:239](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/src/pdf.rs#L239) である。
- 作りなおす関数は、鍵を持たない仮の文書（`security` が `None`）でオブジェクトストリームを読む。読めないオブジェクトストリームは、`.ok()?` で黙って飛ばす（[src/pdf/rebuild.rs:53-65](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/src/pdf/rebuild.rs#L53-L65)）。
- 作りなおす関数は、オブジェクトストリームを伸長した後に trailer を決める。`Root` を持つ trailer が無いときのカタログの探索は、伸長した後の表を使う（[src/pdf/rebuild.rs:80-92](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/src/pdf/rebuild.rs#L80-L92)、[src/pdf/rebuild.rs:110-130](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/src/pdf/rebuild.rs#L110-L130)）。
- テストの暗号化 PDF のライター（`tests/common/pdfcrypt.rs` の `write`、`Encryption::object_stream` を `true`）で、`R` が 2、3、4、6 の PDF を作り、最後の `startxref` から後ろを `%%EOF` に置き換えて開いた。使ったのは一時のテストで、`R` 5 は試していない。結果は次のとおりだった。
  - オブジェクトストリームを持たない PDF は、四つの `R` のすべてで開け、ページを一つ読めた。
  - オブジェクトストリームを持つ PDF は、四つの `R` のすべてで `Root is not a dictionary` のエラーになった。このライターは、カタログ（オブジェクト 1）をオブジェクトストリームに入れる。
  - 表が壊れていない同じ PDF は、どれも開けた。
- 表にない番号への参照は、エラーにせず `null` に解く（[src/pdf.rs:428](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/src/pdf.rs#L428)）。そのため、オブジェクトストリームの中のカタログへの参照は `null` に解け、`Root is not a dictionary` のエラーになる。
- 鍵を開く関数は、`Encrypt` が辞書に解けなければ `Encrypt is not a dictionary` のエラーにする。`ID` が無いか、その先頭が文字列に解けなければ、空のバイト列とする（[src/pdf.rs:258-279](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/src/pdf.rs#L258-L279)）。
- 走査の回数を数える関数は、クレートの中の単体テストからだけ見える（[src/pdf/rebuild.rs:20-29](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/src/pdf/rebuild.rs#L20-L29)）。
- テストのライターの `broken_padding` は、ファイルに直に書くストリームだけを壊す。オブジェクトストリームは、壊さずに暗号化する（[tests/common/pdfcrypt.rs:857](https://github.com/tett23/shem/blob/a4c7fe0be16167a5c52b0c396e1d2722d7ada221/tests/common/pdfcrypt.rs#L857)）。
- 暗号化の辞書は、オブジェクトストリームに入れてはならない（ISO 32000-1:2008 7.5.7）。
- xref ストリームとその辞書の文字列は暗号化しない（ISO 32000-1:2008 7.5.8.2）。そのため、走査で見つけた xref ストリームの辞書の `Encrypt` と `ID` は、鍵なしで読める。
- ISO の節は、手元で全文を読めた ISO 32000-1:2008 で確かめた。[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) と 0063 が引く ISO 32000-2:2020 では確かめていない。

## 実装すること

### 作りなおす手順

作りなおす手順は、`Root` を持つ trailer が走査で見つかるかどうかで、二つの道に分かれる。

- `Root` を持つ trailer が見つかるとき（[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) の trailer の決め方の 1 番め）は、次の順で進める。
  1. ファイルを走査する（[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) のとおり、一度だけ）。
  2. `Root` を持つ、ファイルの後ろの `trailer` か xref ストリームの辞書を trailer とする。
  3. その trailer が `Encrypt` を持てば、走査で集めた型 1 の項目だけの表で、鍵を開く。パスワードの試し方とエラーの文は [ADR 0063](0063-read-encrypted-pdf-with-passwords.md) のとおりである。`Encrypt` を持たなければ、鍵を開かない。
  4. オブジェクトストリームを伸長し、中のオブジェクトを型 2 の項目にする。3 で鍵を開いたなら、オブジェクトストリームを復号してから伸長する。開いていなければ、今のとおり復号せずに伸長する。
- `Root` を持つ trailer が見つからないときは、今のとおり、ファイルを走査し、オブジェクトストリームを復号せずに伸長し、その後に位置が最も後ろのカタログを `Root` とする（[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) の 2 番め）。この道では鍵を開かない。

### 鍵を開くときの参照

- 鍵を開くときの `Encrypt` と `ID` の参照は、走査で集めた型 1 の項目だけで解く。オブジェクトストリームの中にしか無い番号は、表にない番号として `null` に解く。
  - `Encrypt` が `null` に解ければ、今の実装のとおり `Encrypt is not a dictionary` のエラーにする。
  - `ID` が `null` に解ければ、今の実装のとおり空のバイト列とする。
- パスワードの誤りは、オブジェクトストリームを伸長する前に `wrong password` か `a password is required` のエラーにする。

### そのほか

- 復号できないオブジェクトストリーム（AES のパディングが壊れているなど）は、[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) の「壊れていれば、その ObjStm だけを飛ばす」の決まりで飛ばす。
- 作りなおした文書は、表が正しい文書と同じく、開いた鍵を持つ。文書を読む関数は、作りなおした文書の鍵を二度開かない。

## 実装しないこと

- `Root` を持つ trailer が見つからず、カタログで trailer を決めた文書の復号。`Encrypt` の手がかりが無いので、今のとおり暗号化していない文書として読む。
- `Root` を持たない trailer の `Encrypt` を探すこと。
- 暗号化の辞書がオブジェクトストリームの中にある文書（規格に反する）を読むこと。

## 不変条件

- `I1`: 表が壊れた暗号化 PDF は、オブジェクトストリームの有無によらず、表が正しい同じ PDF と、同じバイト列の画像になる。
- `I2`: 暗号化 PDF の表を作りなおすときも、ファイルの走査は一度だけである。
- `I3`: 表が壊れた暗号化 PDF を誤ったパスワードで開くと、どの画像も書かず `wrong password` のエラーになる。パスワードを渡さず、空の利用者のパスワードでも開けなければ、`a password is required` のエラーになる。
- `I4`: 表が正しい PDF と、暗号化していない PDF の出力は、今と同じである。
- `I5`: 表が壊れた暗号化 PDF で、復号できないオブジェクトストリームは、そのストリームだけを飛ばし、ほかのオブジェクトストリームの中のオブジェクトは表に入る。
- `I6`: 表が壊れた暗号化 PDF で、`Encrypt` がオブジェクトストリームの中にしか無い番号を指すと、どの画像も書かず `Encrypt is not a dictionary` のエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `R` 2〜6 の、オブジェクトストリームを持つ暗号化 PDF の `startxref` を消したもの | 表が正しい PDF と同じ画像、警告 `rebuilt the cross-reference table` | `I1`, `I2` |
| `R` 2〜6 の、オブジェクトストリームを持たない暗号化 PDF の `startxref` を消したもの | 表が正しい PDF と同じ画像 | `I1` |
| 一つめの行の PDF を、誤ったパスワードで | `wrong password` | `I3` |
| 一つめの行の PDF（利用者のパスワードは空でない）を、パスワードを渡さずに | `a password is required` | `I3` |
| 正しい暗号化 PDF、暗号化していない PDF | 今と同じ | `I4` |
| オブジェクトストリームを二つ持ち、一つの AES のパディングを壊し、`startxref` を消したもの | 壊れていない方の中のオブジェクトは読める | `I5` |
| `Encrypt` の参照先をオブジェクトストリームに移し、`startxref` を消したもの | `Encrypt is not a dictionary` | `I6` |

## 受けいれ条件

- `A1`: 境界の表の行を、すべて自動のテストで確かめる。手で確かめることは無い。

## テスト設計

テストの名前は `adr0079_i1_…` の形とする。
`I4` のほかは、実装の前に書いて失敗を確かめる。

- PDF は `tests/common/pdfcrypt.rs` の `write` で作る。`Encryption::object_stream` を `true` にし、最後の `startxref` から後ろを `%%EOF` に置き換えて表を壊す。
- `I1`、`I3`、`I5`、`I6` は `tests/encryption.rs` に足す。
  - `I1`: 表が正しい PDF と、壊した PDF の画像を比べる。
  - `I3`、`I6`: エラーの文を比べる。`I6` の PDF は、ライターに暗号化の辞書をオブジェクトストリームに入れる選択を足して作る。
  - `I5`: ライターに、オブジェクトストリームを二つに分ける選択を足す。`broken_padding` を、オブジェクトストリームの番号も指せるように広げる。
- `I2` は、走査の回数を数える関数が見える `src/pdf/rebuild_tests.rs` に足す。PDF は、`#[path]` で `tests/common/pdfcrypt.rs` を取り込んで作る。
- `I4`: 既存の [ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) と [ADR 0063](0063-read-encrypted-pdf-with-passwords.md) のテストとゴールデンを、そのまま通す。

## 前の ADR の変更と仕様書の更新

- [ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) の「再構築」の節に、暗号化 PDF でオブジェクトストリームを伸長する前に鍵を開く手順を補う。採択の後に、[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) のステータスに、この部分の補足（`kind` が `supplement`）を記録する。
- 仕様書の「相互参照の表の再構築」の節に、二つの道の手順と、カタログで trailer を決めたときは鍵を開かないことを書く。

## トレードオフ

- 作りなおす手順は、`Root` を持つ trailer が見つかるかどうかで二つの道に分かれる。カタログの探索はオブジェクトストリームの中のカタログも探すので、伸長の後にしか行えない。そのため、trailer を伸長の前に決める道と、後に決める道を両方持つ。
- `Root` を持つ trailer を失った暗号化 PDF は、今も読めない。`Encrypt` を推し量って探すと、増分更新で暗号化を外した文書を誤って復号しかねないので、探さない。

## 参考文献

- [ADR 0062](0062-reconstruct-broken-cross-reference-tables.md)
- [ADR 0063](0063-read-encrypted-pdf-with-passwords.md)
- ISO 32000-1:2008 7.5.7（オブジェクトストリーム）、7.5.8.2（相互参照のストリームの辞書）、7.6（暗号化）
