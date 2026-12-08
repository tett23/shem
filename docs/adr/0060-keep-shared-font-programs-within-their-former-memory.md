# ADR 0060: 共有するフォントのプログラムのメモリを、共有の前より大きくしない

Status: accepted-pending

## 文脈

[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) は、埋め込みフォントのストリームを、ストリームへの参照ごとに一度だけ伸長して読み、同じストリームを参照するフォントで共有すると決めた。
そのトレードオフの節の三つ目の項目は、キャッシュの持つメモリについて次のように書いた。

> 色空間の辞書とフォントのプログラムを持つので、キャッシュの持つメモリは、使った辞書とプログラムの合計になる。今の写しを繰り返すやり方より大きくならない。

この項目の二文目は、CFF と Type 1 のプログラムでは、今の実装に当てはまらない。
実装は、伸長したバイト列を、そこから読んだ表と別に、フォントのキャッシュがある間持つ。
CFF と Type 1 の表は伸長したバイト列を写して持つ。
そのため、一つのストリームを一つのフォントだけが参照するとき、キャッシュは、伸長したバイト列の大きさの分だけ、[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の前より多くのメモリを持つ。

この ADR は、記録を直すのではなく、実装を直して二文目を成り立たせる。
共有の仕組みは複雑になるが、共有のために、一つのフォントだけを使う文書のメモリが増えることを避ける。

メモリと実行の速さが競るときは、速さを優先する。
ただし、メモリは、入力の大きさに比例する上限の中に収める。
この ADR の直しは、よくある入力（一つのストリームを一つの種類のプログラムとして読む PDF）で速さを落とさない。
速さを落とすのは、一つのストリームを二つ以上の種類として読む、まれな入力だけである。

## 調査した事項

[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の後の main（[b8ce803](https://github.com/tett23/shem/tree/b8ce803f3a8cd89d54cd1f1b3f8da5d024211caf)）と、その前の main（[4579504](https://github.com/tett23/shem/tree/45795043858ad57364c0ea539c01513633b698a4)）の `src/font.rs` を読んだ。

- [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の後は、[`SharedProgram`](https://github.com/tett23/shem/blob/b8ce803f3a8cd89d54cd1f1b3f8da5d024211caf/src/font.rs#L310) が、伸長したバイト列 `data: OnceLock<Result<Arc<Vec<u8>>>>` と、種類ごとの表（`truetype`、`cff`、`type1c`、`type1`）を持つ。
- `SharedProgram` は、[`FontCache`](https://github.com/tett23/shem/blob/b8ce803f3a8cd89d54cd1f1b3f8da5d024211caf/src/font.rs#L960) の `programs` の表に、ストリームへの参照を鍵にして入る。
  そのため、伸長したバイト列は、フォントのキャッシュがある間、解放されない。
- TrueType の表は、[`TrueType::parse_shared`](https://github.com/tett23/shem/blob/b8ce803f3a8cd89d54cd1f1b3f8da5d024211caf/src/font/truetype.rs#L340) で、伸長したバイト列の `Arc` をそのまま持つ。
  写しを作らないので、表とキャッシュが同じバイト列を指す。
- CFF と Type 1 の表は、[`load_cff`](https://github.com/tett23/shem/blob/b8ce803f3a8cd89d54cd1f1b3f8da5d024211caf/src/font.rs#L557) と [`load_type1`](https://github.com/tett23/shem/blob/b8ce803f3a8cd89d54cd1f1b3f8da5d024211caf/src/font.rs#L581) で、`&[u8]` を受ける `Cff::parse` と `Type1::parse` から作る。
  [`Cff`](https://github.com/tett23/shem/blob/b8ce803f3a8cd89d54cd1f1b3f8da5d024211caf/src/font/cff.rs#L718) は、字の命令とサブルーチンを `Vec<Vec<u8>>` に写して持つ。
- `load_cff` と `load_type1` と `truetype` は、表のセルを見る前に `program.data(doc, &file)` を呼ぶ。
  表が既にあっても、伸長したバイト列を求める。
- `FontFile3` の OpenType を TrueType として読むときは、表を読む前に、フォントごとに [`opentype_truetype`](https://github.com/tett23/shem/blob/b8ce803f3a8cd89d54cd1f1b3f8da5d024211caf/src/font/truetype.rs#L272) で表のそろいを確かめる。
  単純フォントかどうか（`simple`）で、確かめる表が変わる。
- [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の前は、CFF と Type 1 の伸長したバイト列は、[`load_type1`](https://github.com/tett23/shem/blob/45795043858ad57364c0ea539c01513633b698a4/src/font.rs#L430) などで `doc.stream_data` の結果を読み終えた後に捨てていた。
  フォントが持つのは表だけだった。

## 実装すること

- `SharedProgram` は、伸長したバイト列を強い参照で持たない。
  弱い参照（`Weak<Vec<u8>>`）だけを持ち、生きていればそれを使い、無ければ伸長しなおす。
  TrueType の表は伸長したバイト列の `Arc` を持つので、TrueType の表がある間は、伸長したバイト列は生きている。
  CFF、Type1C、Type 1 の表を読んだ後は、伸長したバイト列への強い参照が無くなり、解放される。
- 伸長は、種類ごとの表のセルを初めて満たすときにだけ行う。
  表のセルが既に満たされていれば（エラーでも）、伸長したバイト列を求めない。
- フォントごとに伸長したバイト列を読む確かめ（`opentype_truetype` の `simple` が真と偽の二通り）は、結果を `SharedProgram` の中に二通りごとに一度だけ記録し、記録があれば伸長したバイト列を求めない。
- [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の不変条件 `I4` を、この ADR の `I2` で置き換える。
  一つのストリームを二つ以上の種類のプログラムとして読むとき、伸長が種類の数まで増えることを許す。
- [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) のステータスに、トレードオフの節の三つ目の項目と、不変条件の `I4` を、この ADR が置き換えたと記録する。
  トレードオフの三つ目の項目の二文目は、「同じストリームを参照するフォントの数によらず、キャッシュの持つメモリは、[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の前に一つのフォントが持ったメモリより大きくならない。」と読み替える。
- [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の `I4` を確かめるテストの名前を、この ADR の `I2` の名前（`adr0060_i2_…`）に付け直す。
- 仕様書の、埋め込みフォントのストリームの共有を書いた段落を、この ADR に合わせて直す。

## 実装しないこと

- [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の `I5` と `I6` は変えない。
- 伸長したバイト列を写さずに読む CFF と Type 1 の表（バイト列の中の位置だけを持つ表）は作らない。
  表の作り方を変えずに、伸長したバイト列を捨てることで足りるためである。
- フォントのキャッシュの外（キャッシュを持たない `Font::load`）の振る舞いは変えない。

## 不変条件

- `I1`: フォントのキャッシュがフォントを読み終えた後、キャッシュが持つ伸長したバイト列は、そのキャッシュの TrueType の表が持つものだけである。CFF、Type1C、Type 1 としてだけ読んだストリームの伸長したバイト列は、キャッシュに残らない。
- `I2`: 同じ埋め込みフォントのストリームを参照するフォントが K 個あるとき、そのストリームを伸長する回数は、K によらず、そのストリームを読んだプログラムの種類（TrueType、CFF、Type1C、Type 1）の数以下である。種類が一つなら 1 回である。
- `I3`: CFF、Type1C、Type 1 のプログラムを一つのフォントが参照するとき、読み終えた後にキャッシュが確保したまま持つバイト数は、同じフォントをキャッシュなしで読んで、フォントだけを持つときのバイト数に、プログラムの大きさによらない小さな量を足したものを超えない。
- `I4`: 既存の fixture の画像は、この ADR の前後でバイト単位で同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 一つの Type0 が `FontFile2` を参照 | 伸長は 1 回、伸長したバイト列は TrueType の表が持つ | `I1`, `I2` |
| 一つの単純フォントが Type1C を参照 | 伸長は 1 回、伸長したバイト列は残らない | `I1`, `I2`, `I3` |
| 一つの単純フォントが `FontFile` の Type 1 を参照 | 伸長は 1 回、伸長したバイト列は残らない | `I1`, `I2`, `I3` |
| 40 の Type0 が同じ CFF のストリームを参照 | 伸長は 1 回 | `I2` |
| 40 の単純フォントが同じ Type 1 のストリームを参照 | 伸長は 1 回 | `I2` |
| 同じ OpenType のストリームを、CIDFontType0 の Type0 と単純フォントの Type1C が参照 | 伸長は 2 回以下 | `I2` |
| 壊れたプログラムを 2 つの Type0 が参照 | 伸長は 1 回、エラーは同じ | `I2` |
| OpenType を TrueType として読む、単純フォントと Type0 が 20 ずつ | 伸長は 1 回 | `I2` |

## 受けいれ条件

- `A1`: 1 MiB の CFF と Type 1 のプログラムを一つのフォントが参照するとき、読み終えた後にキャッシュが持つバイト数が、キャッシュなしで読んだフォントのバイト数との差で 1 MiB を下回ることを、テストで確かめる。
- `A2`: 既存の Golem の fixture を、72、97、150、300 dpi の PPM と 150、300 dpi の PNG で描き、この ADR の前の main と同じバイト列であることを確かめる（手で確かめる。手順はテスト設計の `A2`）。

## テスト設計

どのテストも、実装の前に書き、今のコードで失敗することを確かめてから実装する。
テストの名前は `adr0060_i1_…` の形とする。

- `I1`: 境界の表の最初の三つの行のフォントをキャッシュで読み、ストリームの `SharedProgram` の弱い参照が、TrueType では生きていて、Type1C と Type 1 では生きていないことを確かめる。
- `I2`: `src/font/tests/programs.rs` の伸長の回数を数える仕組みで、境界の表の行の回数を確かめる。[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の `I4` のテストは、名前を `adr0060_i2_…` に付け直して残す。
- `I3`, `A1`: `tests/peak_bytes.rs` の確保を数える仕組みに、確保したまま残るバイト数を測る関数を足す。1 MiB の Type1C と Type 1 のプログラムを一つのフォントが参照する PDF で、キャッシュで読んでキャッシュを持ったときと、`Font::load` で読んでフォントだけを持ったときのバイト数を比べ、差が 1 MiB を下回ることを確かめる。
- `I4`: 既存のゴールデンと SHA-256 の一覧のテストを、そのまま通す。
- `A2`: 実装の後に、main とこの ADR のブランチのリリースビルドで、Golem の fixture を上の解像度と形式で描き、すべてのファイルのバイト列を比べる。結果の件数をプルリクエストに書く。

## トレードオフ

- よくある入力では、伸長の回数は今と同じで、伸長したバイト列を読む確かめの回数は今より少ない。
  表のセルが満たされた後は伸長したバイト列を求めず、`opentype_truetype` もフォントごとに繰り返さないためである。
- 一つのストリームを二つ以上の種類のプログラムとして読むと、種類の数まで伸長しなおす。
  正しく作られた PDF では、一つのストリームは一つの種類のプログラムなので、まれである。
  回数は種類の数（四つ）で抑えられ、フォントの数によらない。
  速さを優先して伸長したバイト列を持ち続ける案（[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の今の形）も考えた。
  しかし、それで速くなるのはこのまれな入力だけで、よくある入力では、CFF と Type 1 のストリームの伸長したバイト列の大きさの分だけ、メモリを持ち続ける。
- 弱い参照と、`opentype_truetype` の結果の記録で、`SharedProgram` の形は [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) より複雑になる。
  代わりに、一つのフォントだけを使う文書でも、共有の前よりメモリが増えない。
- CFF と Type 1 を読む間のメモリのピークは、[ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md) の前と同じく、伸長したバイト列と表の合計である。
  この ADR は、読み終えた後に持つメモリだけを減らす。

## 参考文献

- [ADR 0057](0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)
