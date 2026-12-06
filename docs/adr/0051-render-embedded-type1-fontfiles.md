# ADR 0051: 単純 Type 1 の FontFile を描く

Status: superseded [{"by":["docs/adr/0052-compose-type1-seac-glyphs.md"],"part":"seac による合成"},{"by":["docs/adr/0054-decode-type1-flex-and-hint-replacement.md"],"part":"OtherSubrs の Flex とヒント置換"}]

## 文脈

[ADR 0034](0034-sequence-static-pdf-rendering.md) の 2c は単純 Type 1 の描画を含む。[ADR 0050](0050-render-embedded-type1c-fonts.md) で Type1C のグリフ名と PDF の文字コードを対応させた。単純 Type 1 には、Type 1 のフォントプログラムを `FontFile` に入れる形式もある。この形式を読み、単独の輪郭と局所サブルーチンで書かれたグリフを描く。

## 調査した事項

ISO 32000-1 の表 126 は、単純 Type 1 のフォントプログラムを `FontDescriptor` の `FontFile` で参照すると定める。表 127 の `Length1`、`Length2`、`Length3` は、PDF のフィルタを復号した後の平文部、暗号部、固定内容部のバイト数を表す。PDF では暗号部をバイナリで入れる。固定内容部を省いた場合は `Length3` を 0 とする。9.9 は埋め込みフォントの `PaintType` を無視し、PDF のテキスト描画モードを使うと定める。

Adobe Type 1 Font Format の第 2 章には、平文部の `Encoding` と、暗号部の `Private`、`Subrs`、`CharStrings` を読み取れる構造がある。バイナリの charstring の直前にはその長さがある。第 7 章は、`eexec` と charstring で別の初期鍵を使い、先頭から除く平文のバイト数は `eexec` では 4、charstring では `lenIV`（既定値 4）と定める。

第 6 章では、`hsbw` または `sbw` が輪郭座標の開始点を設定する。Type 1 の `closepath` は輪郭を閉じても、その後の相対座標の基準点を動かさない。引数スタックは 24 要素まで持てる。第 8 章は、`callsubr` が番号で `Subrs` の charstring を選び、局所サブルーチンを 10 段まで呼べると定める。

## 実装すること

### フォントプログラムを読む

`/Subtype /Type1` の `FontDescriptor` で `FontFile` を解決し、既存のストリームフィルタを適用する。`Length1`、`Length2`、`Length3` は非負の整数とし、合計を復号済みストリームの長さと照合する。平文部は `currentfile eexec` までを読み、`Length2` の分だけをバイナリとして復号する。固定内容部は長さの照合に使い、実行しない。フォントプログラムは `FontType 1` と `FontMatrix [0.001 0 0 0.001 0 0]` を扱う。

フォントの辞書を定型の構文として読む。`Encoding` は `StandardEncoding` または、256 個の要素を `.notdef` で初期化し `dup <コード> /<グリフ名> put` で割り当てる配列を扱う。暗号部から `lenIV`、`Subrs`、`CharStrings` を読む。データの読み込み、辞書の定義、配列への格納に使う定型句と、`RD/ND/NP` および `-|/|-/|` の名前を認識する。データを読む名前に続く区切りの空白 1 バイトを消費し、その直後から宣言長のバイトを読む。宣言数は各コレクションの上限とし、番号のある `Subrs` は欠番を認める。長さ、番号、重複したグリフ名を検査し、`.notdef` を必須とする。手続きの本体は実行しない。

`eexec` と各 charstring を独立に復号する。charstring では非負の `lenIV` が指定したバイトを除く。引数が途切れたとき、宣言バイトが足りないとき、使用したサブルーチンがないときは描画前にエラーにする。

### 輪郭と字送りを組み立てる

Type 1 の charstring から既存の線分と 3 次曲線を組み立てる。`hsbw` か `sbw` で開始点を一度設定し、相対移動の基準にする。`rmoveto`、`hmoveto`、`vmoveto`、`rlineto`、`hlineto`、`vlineto`、`rrcurveto`、`hvcurveto`、`vhcurveto`、`closepath`、`endchar` を扱う。`closepath` の後の相対移動は、閉じる直前の座標を基準にする。`div` は既存の固定小数点で計算する。

`callsubr` と `return` は同じ引数スタックと座標を使う。引数スタックは 24 要素、呼び出しの深さは 10 段までとする。グリフの本体とサブルーチンで解釈した数と演算子を合算し、[ADR 0021](0021-limits-on-hostile-input.md) と同じ 65,536 個を上限とする。`hstem`、`vstem`、`hstem3`、`vstem3` と `dotsection` の引数の数を検査し、輪郭の座標には反映しない。

グリフ名の選択と幅の規則は [ADR 0050](0050-render-embedded-type1c-fonts.md) と共通にする。PDF の `Encoding` で内蔵の対応を上書きできる。対応がなければ `.notdef` を使う。字送りと `Tw` は PDF の元の文字コードで決め、charstring の幅は字送りに使わない。フォントの `PaintType` は無視し、文字の塗り・線・クリップは PDF の `Tr` で決める。

## 実装しないこと

一般の PostScript プログラム、`seac` による合成、`OtherSubrs` を使う Flex とヒント置換、`MMType1` は後続の実装単位で扱う。未対応の構文や、描画に使うグリフから未対応の演算子に到達した場合は出力前にエラーにする。

## 不変条件

- `I1` フォントプログラムを、復号後の三つの長さで分け、宣言した長さの範囲でバイナリを読む。
- `I2` Type 1 の輪郭の座標は、サイドベアリング、相対座標、サブルーチンの実行順で決まる。
- `I3` グリフ名はエンコーディングから選び、字送りと `Tw` は PDF の元の文字コードから決める。
- `I4` 不正な長さ、参照、字句や、描画に必要な未対応の演算子を、画像を出力する前に検出する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Length3 0`、他の長さの合計とデータ量が一致 | 平文部と暗号部を読む | I1 |
| 宣言長より 1 バイト短い charstring | 出力前にエラーにする | I1, I4 |
| `closepath` に続く相対移動、10 段のサブルーチン呼び出し | 閉じる直前の座標を基準に移動し、最深部を解釈する | I2 |
| 11 段の呼び出し、または欠番を呼ぶ charstring | 出力前にエラーにする | I4 |
| サブルーチンを含む数と演算子の合計が 65,536 個、または 65,537 個 | 前者は受け入れ、後者は出力前にエラーにする | I4 |
| `0x20` と別のコードが同じグリフを指す | 同じ輪郭を使い、`0x20` のみに `Tw` を加える | I3 |

## 受けいれ条件

- `A1` 単純 Type 1 の `FontFile` で、ページと Form に配置した文字が、期待する輪郭と配置の画素に一致する。
- `A2` Type1C、単純 TrueType、既存 Golem fixture の描画は [ADR 0050](0050-render-embedded-type1c-fonts.md) の実装と同じ結果になる。

## テスト設計

- `I1` `eexec` と charstring の復号を別々の既知値で確かめる。フィルタ付きストリーム、固定内容部の有無、`lenIV` の既定値と 0、暗号データの先頭が空白のとき、1 バイト不足、空の `Subrs` を扱う。
- `I2` サイドベアリングが非ゼロの線、曲線、複数の閉じた輪郭と、サブルーチンを使う場合の同じ輪郭を比較する。呼び出しは 10 段まで確かめる。
- `I3`、`A1` Standard とフォント独自の対応、名前付き PDF エンコーディングと辞書を使う。ページと Form の画素で `Tw`、`Widths`、`MissingWidth` と、`PaintType` にかかわらず `Tr` を使うことを確認する。
- `I4` 長さの不整合、重複名、欠けた `.notdef`、サブルーチンの欠番と深さ超過、引数スタックの 25 番目の要素、数と演算子の上限、途中で切れたオペランド、未対応の構文を確かめる。後続ページに描画できないグリフを置き、CLI の出力がないことを確認する。
- `A2` Type1C と単純 TrueType の画像テストを実行し、Golem fixture の出力を実装前後で比較する。

## トレードオフ

定型の辞書と charstring の輪郭演算に範囲を絞ると、PDF の既存の文字配置に接続しながら、型とバイト境界を先に検証できる。合成グリフと Flex を使うフォントでは、該当する文字の描画に追加の実装が要る。

## 参考文献

- [ISO 32000-1:2008、9.9 と表 126・127](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf#page=297)。
- [Adobe Type 1 Font Format、第 2 章](https://adobe-type-tools.github.io/font-tech-notes/pdfs/T1_SPEC.pdf#page=13)、[第 6 章](https://adobe-type-tools.github.io/font-tech-notes/pdfs/T1_SPEC.pdf#page=53)、[第 7 章](https://adobe-type-tools.github.io/font-tech-notes/pdfs/T1_SPEC.pdf#page=67)、[第 8 章](https://adobe-type-tools.github.io/font-tech-notes/pdfs/T1_SPEC.pdf#page=73)。
