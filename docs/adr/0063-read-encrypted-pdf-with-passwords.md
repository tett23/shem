# ADR 0063: 暗号化した PDF をパスワードで読む

Status: accepted-pending

## 文脈

shem は、trailer に `Encrypt` を持つ PDF を、今はエラーにする。
ロードマップの未決事項に「暗号化した PDF を v1 で読むか」がある。
メンテナーは、標準のセキュリティハンドラーの PDF を読み、パスワードも受けると決めた（2026-12-09）。
利用者のパスワードが空の PDF（所有者のパスワードだけで印刷や編集を制限したもの）は、パスワードを渡さずに描けるようにする。

## 調査した事項

- `Encrypt` を持つ trailer は、`unsupported Encrypt <値>` のエラーにする（[src/pdf/xref.rs:103-104](https://github.com/tett23/shem/blob/b7b2e98601a61f3c72b911846e15560c194b1ba5/src/pdf/xref.rs#L103-L104)）。
- CLI のオプションは `--dpi`、`--format`、`--pages`、`--jobs`、`--box`、`--on-unsupported` である（`shem --help`）。
- wasm の `shem_open` の引数は `ptr`、`len`、`dpi` である（[docs/specifications.md](../specifications.md) の「wasm のモジュール」）。
- shem は依存を増やさず、暗号の処理系をクレートに持たない（`Cargo.toml` の `[dependencies]`）。

## 実装すること

### 読む暗号化

- `Filter` が `Standard` のセキュリティハンドラーの、`R` が 2、3、4、5、6 のものを読む。
  - `V` 1 と 2（RC4、鍵は 40〜128 ビット）、`V` 4（暗号フィルタ `V2` の RC4 と `AESV2` の AES-128）、`V` 5（`AESV3` の AES-256）を読む。
  - 暗号フィルタは `StmF`、`StrF`、`EFF` の名前で `CF` から引き、`Identity` は暗号化なしとする。ストリームの `Crypt` フィルタで個別に選んだものも読む。
  - `EncryptMetadata` が `false` なら、`/Type /Metadata` のストリームを復号しない。
- 文字列とストリームを、オブジェクトの番号と世代から求めた鍵で復号する。xref ストリームと、`Encrypt` の辞書の中の文字列は復号しない。オブジェクトストリームの中のオブジェクトは、オブジェクトストリームを復号した後に読み、個別に復号しない。
- AES は CBC で、先頭の 16 バイトを初期化ベクトルとし、末尾の PKCS#5 の詰め物を除く。詰め物が壊れていれば `malformed AES padding in object <番号>` のエラーにする。
- MD5、RC4、AES-128、AES-256、SHA-256、SHA-384、SHA-512 を、依存を足さずにクレートの中に書く。どれも整数の演算だけを使う。

### パスワード

- パスワードを渡さなければ、空の利用者のパスワードを試す。
- パスワードを渡せば、まず利用者のパスワードとして、次に所有者のパスワードとして試す。どちらでもなければ `wrong password` のエラーにする。
- パスワードを渡さず、空の利用者のパスワードでも開けなければ、`a password is required` のエラーにする。
- `R` 2〜4 のパスワードは、PDFDocEncoding の文字列である。
  渡された UTF-8 の文字列を PDFDocEncoding に直し、直せない文字を含めば UTF-8 のバイト列のまま使う。
  そのバイト列の先頭の 32 バイトを使い、足りなければ規格の詰め物で埋める。
- `R` 5 と 6 は、UTF-8 のバイト列の先頭の 127 バイトを使う。
  SASLprep による正規化はしない（「トレードオフ」）。
- 権限（`P`）は、描くかどうかに使わない。印刷を禁じた PDF も描く。
- 入口
  - CLI: `render` に `--password <パスワード>` を足す。
    環境変数 `SHEM_PASSWORD` があれば、オプションが無いときにそれを使う。
    `diff` は PDF を読まないので足さない。
  - ライブラリ: `Document` を読む関数に、パスワードを受ける版を足す（`Document::parse_with_password(data, password)`）。
  - wasm: `shem_open_with_password(ptr, len, dpi, password_ptr, password_len)` を足す。`shem_open` は空のパスワードと同じである。

## 実装しないこと

- 公開鍵のセキュリティハンドラー（`Adobe.PubSec`）と、`Standard` 以外のハンドラー。`unsupported Encrypt Filter <名前>` のエラーにする。
- 暗号化した PDF の書き出し。
- 権限（`P`）による描画の制限。
- R 6 のパスワードの SASLprep による正規化。

## 不変条件

- `I1`: 暗号化していない PDF の出力は、パスワードの有無によらず今と同じである。
- `I2`: 同じ PDF を、空の利用者のパスワードで開いても、正しい所有者のパスワードで開いても、同じバイト列の画像になる。
- `I3`: 誤ったパスワードでは、どの画像も書かず `wrong password` のエラーになる。
- `I4`: 暗号化した PDF と、同じ内容を暗号化せずに書いた PDF は、同じバイト列の画像になる。
- `I5`: MD5、RC4、AES、SHA-2 の実装は、規格の試験ベクトルと同じ出力を返す。
- `I6`: 読めない暗号化（`Standard` 以外のハンドラー、知らない `R` と `V`）と壊れた暗号のデータは、どの画像も書かずに、決まった文のエラーになる。
- `I7`: `R` 2〜4 は先頭の 32 バイト、`R` 5 と 6 は先頭の 127 バイトだけで照合し、その後ろのバイトは結果を変えない。
- `I8`: `EncryptMetadata false` なら、`/Type /Metadata` のストリームを復号せずに読む。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 暗号化していない PDF と `--password x` | 今と同じ | `I1` |
| R 2、RC4 40 ビット、空の利用者のパスワード | パスワードなしで描ける | `I2`, `I4` |
| R 3、RC4 128 ビット、利用者のパスワード `user` | `--password user` で描ける | `I4` |
| R 4、AES-128、所有者のパスワードだけで開く | 利用者のパスワードと同じ画像 | `I2` |
| R 5、AES-256、利用者のパスワード | 描ける | `I4` |
| R 6、AES-256、UTF-8 のパスワード | 描ける | `I4` |
| R 6、128 バイトのパスワードの 128 バイトめを変える | 同じく開ける | `I7` |
| R 3、33 バイトのパスワードの 33 バイトめを変える | 同じく開ける | `I7` |
| 誤ったパスワード | エラー、出力なし | `I3` |
| `EncryptMetadata false` | `Metadata` を復号しない | `I8` |
| 壊れた AES の詰め物 | `malformed AES padding in object <番号>` | `I6` |
| `Adobe.PubSec` | `unsupported Encrypt Filter Adobe.PubSec` | `I6` |

## 受けいれ条件

- `A1`: 暗号化したテストの PDF を、R 2、3、4、5、6 で、テストの中で作る（同じクレートの暗号の実装を使わず、規格の手順をテストの中に別に書く）。それぞれ、暗号化しない PDF と同じバイト列の画像になる。
- `A2`: `qpdf --encrypt` で暗号化した PDF を手で作り、描けることを確かめる（手で確かめる）。

## テスト設計

テストの名前は `adr0063_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。

- `I1`: 既存のゴールデンを、`--password x` を付けて通す。
- `I2`、`I3`、`I4`、`I6`、`I7`: 境界の表の行の PDF をテストの中で作る。
- `I8`: `Metadata` のストリームの復号を、単体のテストで確かめる。
- `I5`: RFC 1321（MD5）、FIPS 197（AES）、FIPS 180-4（SHA-2）の試験ベクトルと、RC4 の公開の試験ベクトルを使う。
- `A1`: 上のとおり。
- `A2`: `qpdf` で R 3 と R 6 の PDF を作り、`shem render --password` で描いて、暗号化しない元の PDF の画像と `cmp` で比べる。

## 前の ADR の変更と仕様書の更新

- [ADR 0036](0036-read-pdf-cross-reference-streams-and-updates.md) の「`Encrypt` はエラーにする」決まりを、この ADR で置き換える。
  採択の後に、[ADR 0036](0036-read-pdf-cross-reference-streams-and-updates.md) のステータスに、この部分の置き換えを記録する。
- 仕様書の「PDF の読み込み」の節の `Encrypt` の項目、CLI のオプション、ライブラリ、wasm の節を書き直す。
- ロードマップの未決事項「暗号化した PDF を v1 で読むか」を、採択のときに消す。

## トレードオフ

- 暗号の処理系をクレートの中に書くので、コードが増える。依存を増やさない方針（CLAUDE.md）に従う。
- SASLprep を書かないので、正規化で変わる文字（合成済みと分解の違いなど）を含む R 6 のパスワードは、Acrobat で開けても shem で開けないことがある。
- パスワードを CLI の引数で渡すと、プロセスの一覧に見える。環境変数でも渡せるようにする。

## 参考文献

- ISO 32000-2:2020 7.6（暗号化）
- RFC 1321（MD5）
- FIPS 197（AES）
- FIPS 180-4（SHA-2）
- [ADR 0036](0036-read-pdf-cross-reference-streams-and-updates.md)
