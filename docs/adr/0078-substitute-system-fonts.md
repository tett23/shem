# ADR 0078: 同梱しないフォントをシステムフォントで代替する

Status: superseded-pending [{"part":"選び方","by":["docs/adr/0080-ignore-spaces-in-system-font-names.md"],"kind":"supplement"}]

## 文脈

[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) と [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) は、埋め込まないフォントを、同梱した Liberation と Noto で代替する。
同梱しないものは描けない。
たとえば、埋め込まない `Symbol` と `ZapfDingbats`、Tamil や Thai などの文字体系、同梱したフォントの `cmap` に無い文字である。
メンテナーは、これらを、shem を動かす機械にあるフォント（システムフォント）で代替してよいと決め、既定で使うと決めた（2026-12-09）。

システムフォントは機械ごとに違う。
そのため、システムフォントを使って描いた PNG は、機械によって違うバイト列になりうる。
README の二つの約束（6 行の「with the same bytes on every machine」と、21 行の「the same input gives the same PNG, byte for byte」）を、この ADR で「システムフォントを使わない入力に限る」と狭める。

## 調査した事項

- このマシン（macOS 27.0）の `/System/Library/Fonts` には 83 の項目があり、拡張子は `ttc` が 49、`ttf` が 30、`otf` が 1 で、拡張子の無い `HelveLTMM` と `TimesLTMM` がある（`ls`）。
  `/System/Library/Fonts/Supplemental` には `ttf` が 173、`ttc` が 79、`otf` が 37 ある。
- 同じディレクトリに `Symbol.ttf` と `ZapfDingbats.ttf` がある。
  どちらも TrueType（`00 01 00 00`）で、`cmap` の `(0, 3)` の形式 4 と `(1, 0)` の形式 0 を持ち、`post` は形式 2 である（作業用のスクリプトで読んだ）。
- `Supplemental` には `Tamil MN.ttc` と `Tamil Sangam MN.ttc` がある。
- Linux のフォントの置き場所は、このマシンでは確かめていない。下の一覧は、XDG Base Directory の決まりと fontconfig の既定の設定から決めたものである（推測を含む）。
- shem が読めるフォントの形式は、TrueType、CFF の OpenType と、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) を実装した後の TrueType Collection である。

## 実装すること

### いつ使うか

- 次のどれかのとき、システムフォントで代替する。
  1. [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) と [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) の手順で、コードの Unicode の文字列が決まり、同梱したフォントの `cmap` でグリフを引けなかった。
  2. 埋め込まない `Symbol`、`ZapfDingbats`、記号のフォント（[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) で `font program not embedded` のエラーにするもの）。
  3. [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) で、文字列の文字体系が、同梱したフォントの無いもの（表の「そのほか」で、Liberation で引けないもの）。
- 同梱したフォントで描けるコードには、システムフォントを使わない。
  そのため、同梱したフォントだけで描ける PDF の出力は、機械によらない。
- システムフォントで描けなければ、今と同じ振る舞い（送りだけか、`font program not embedded` のエラー）にする。

### 探す場所

- 既定の場所は、次のとおりとする。
  - macOS: `/System/Library/Fonts`、`/System/Library/Fonts/Supplemental`、`/Library/Fonts`、`$HOME/Library/Fonts`
  - Linux: `$XDG_DATA_HOME/fonts`（無ければ `$HOME/.local/share/fonts`）、`$HOME/.fonts`、`$XDG_DATA_DIRS` の各ディレクトリの `fonts`（無ければ `/usr/local/share/fonts` と `/usr/share/fonts`）
- 環境の変数 `SHEM_SYSTEM_FONT_DIRS` があれば、既定の場所の代わりに、その値を `:` で区切ったディレクトリを探す。空の文字列なら、どこも探さない。
  テストと、出力を機械によらず揃えたいときに使う。
- ライブラリは、探すディレクトリの一覧を渡す設定を持つ。CLI は、上の既定の場所か `SHEM_SYSTEM_FONT_DIRS` を渡す。
- wasm は、システムフォントを使わない。
- ディレクトリは、一覧の順に、それぞれの中を深さ優先でたどる。一つのディレクトリの中は、項目の名前のバイト列の昇順にたどる。シンボリックリンクはたどらない。
- 深さは、一覧のディレクトリの直下の項目を 1 とし、8 までのファイルを読む。
- 拡張子が `ttf`、`otf`、`ttc`、`otc`（大文字と小文字を区別しない）のファイルだけを数え、すべてのディレクトリを合わせて、たどる順に 20,000 個めまで読む。
- 一つのファイルの大きさは 256 MiB までとし、超えたものは読まない。
- 上限を超えたものと読めないファイルは、エラーにせず、黙って除く。

### 索引

- システムフォントが初めて要るときに、一度だけ索引を作り、プロセスの中で使い回す。
- `name` の記録は、`(3, 1, 0x409)`、`(3, 10, 0x409)`、`(1, 0, 0)` の順で最初にある記録を使う。`(3, *)` は UTF-16BE、`(1, 0)` は Mac Roman で読む。名前を比べるときは、ASCII の大文字と小文字を区別しない。
- 索引には、フォントごとに、パス、コレクションの中の番号、`name` の PostScript 名（名前の ID 6）とファミリー名（ID 16、無ければ ID 1）、`OS/2` の `usWeightClass` と `fsSelection` の斜体の印、`post` の `isFixedPitch`、`cmap` が引ける Unicode の範囲を持つ。
- フォントは、パスのバイト列の昇順、同じパスではコレクションの番号の昇順に並べる。この順を「索引の順」とする。

### 選び方

- 字体の希望（太さ、斜体、等幅）は、次のとおり決める。
  - 単純フォント: [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の単純フォントの規則（太さ、斜体、`FixedPitch`）。
  - CIDFont: [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の CJK の太さの規則（地域の無いときは [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) のとおり ASCII、UTF-8、UTF-16BE で比べる）。斜体は `ItalicAngle` が 0 でないか `Flags` の `Italic`、等幅は `Flags` の `FixedPitch` で決める。
- 次の順に探し、最初に見つかったフォントを使う。
  1. `BaseFont` から接頭辞と、`,` から後ろを除いた名前が、PostScript 名と一致するフォント。
  2. 同じ名前の `-` より前が、ファミリー名と一致し、字体の希望に最も近いフォント。
  3. 引く文字（文字列の、[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) で文字体系を決めた文字）を `cmap` で引け、字体の希望に最も近いフォント。
- 「最も近い」は、太さの差（希望の 400 か 700 と `usWeightClass` の差の絶対値）、斜体の不一致、等幅の不一致の順に比べて最も小さいものとし、同じなら索引の順で先のものとする。
- `Symbol`、`ZapfDingbats` と記号のフォントは、1 と 2 だけで探す。見つけたフォントでは、次のとおり引く。
  - 単純フォントの辞書に `Encoding` が無ければ、文字のコードを `cmap` の `(1, 0)` で直に引く。
  - `Encoding` があれば（名前でも辞書でも）、[ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の手順でコードをグリフの名前にし、`post` の形式 2 の名前で引く。
  - 引けなければ（`post` が形式 2 でないときを含む）、グリフを描かず、送りだけを進める。
- そのほかは、引く文字を `cmap` の `(3, 10)`、`(3, 1)`、`(0, 4)`、`(0, 3)` の順で引く。
- [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) の整形は、Devanagari、Bengali、Arabic の文字体系にだけ当てる。システムフォントのグリフも同じ手順で整形する。ほかの文字体系は、[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) の Liberation と Noto CJK の経路と同じく、文字列の最初の文字のグリフを一つ描く。「選び方」の 3 で `cmap` を引く文字も、この最初の文字ではなく、文字体系を決めた文字とする（グリフを持つフォントを探すため）。

### 警告

- システムフォントで描いたことは、[ADR 0062](0062-reconstruct-broken-cross-reference-tables.md) の警告の形で、内容 `substituted system font <パス>#<番号> for <BaseFont>` として書く。
  `<番号>` はコレクションの中の番号で、コレクションでなければ 0 とする。
  使ったシステムフォントごとに一つ書く。パスと `BaseFont` の、ASCII の印字できる文字でないバイトと `#` は、`#xx` で書く。
- 文書で一度でもシステムフォントを使えば、加えて `output depends on the system fonts of this machine` を一度書く。

## 実装しないこと

- fontconfig、Core Text などの OS の仕組みでフォントを探すこと（依存を増やさない）。
- Windows のフォントの置き場所。
- Type 1 のフォントファイル（`pfb`、`pfa`）、`dfont`、拡張子の無いファイル、WOFF。
- Devanagari、Bengali、Arabic のほかの文字体系の整形。
- 同梱したフォントで描けるコードを、システムフォントで描くこと（名前が一致するシステムフォントがあっても使わない）。
- 索引をファイルに残すこと。

## 不変条件

- `I1`: 同梱したフォントだけで描ける PDF の出力は、システムフォントの有無と `SHEM_SYSTEM_FONT_DIRS` の値によらず、[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) を実装した後と同じである。
- `I2`: `SHEM_SYSTEM_FONT_DIRS` が空の文字列なら、出力は [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) を実装した後と同じである。
- `I3`: 同じディレクトリの中身と同じ入力には、同じフォントを選び、同じ PNG を返す。
- `I4`: 選ぶフォントは、「選び方」の 1、2、3 の順で最初に当たったもので、同じ順位では「最も近い」の比べ方と索引の順で決まる。
- `I5`: システムフォントを使った文書は、警告 `output depends on the system fonts of this machine` をちょうど一度書く。
- `I6`: 探す範囲の上限（深さ 8、ファイル 20,000、大きさ 256 MiB）を超えるものは読まず、エラーにしない。
- `I7`: wasm の出力は、システムフォントによらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 既存の fixture、既定の場所 | 今と同じ | `I1` |
| 埋め込まない `Helvetica`、`SHEM_SYSTEM_FONT_DIRS` に `Helvetica` の PostScript 名のフォント | Liberation Sans（同梱が先） | `I1` |
| 埋め込まない `Symbol`、`SHEM_SYSTEM_FONT_DIRS` が空 | `font program not embedded` | `I2` |
| 埋め込まない `Symbol`、ディレクトリに PostScript 名 `Symbol` のフォント | そのフォントの `(1, 0)` で描く | `I4` |
| Tamil の文字、ディレクトリに Tamil を引けるフォントが二つ | 索引の順で先のもの | `I3`, `I4` |
| 名前の一致が無く、`usWeightClass` 400 と 700 のフォント、希望が Bold | 700 のもの | `I4` |
| システムフォントを二度使う文書 | 依存の警告は一度、代替の警告は使ったフォントごとに一つ | `I5` |
| 深さ 8 のファイルと深さ 9 のファイル | 8 は読み、9 は読まない | `I6` |
| 20,000 個めと 20,001 個めのファイル | 20,000 個めまで読む | `I6` |
| 256 MiB ちょうどと 1 バイト超えのファイル | ちょうどは読み、超えは読まない | `I6` |
| wasm で埋め込まない `Symbol` | `font program not embedded` | `I7` |
| 埋め込まない `Symbol`、`Differences` で `/alpha`、`post` に `alpha` のあるフォント | `alpha` のグリフ | `I4` |
| 同じく、`post` が形式 3 のフォント | 送りだけ | `I4` |
| 単純フォント `Helvetica`、Liberation に無い U+0BA4 | Tamil を引けるシステムフォント | `I4` |
| PostScript 名の一致が無く、ファミリー名 `Foo` のフォント、`BaseFont` が `Foo-Bold` | ファミリー名の一致するもの | `I4` |
| コレクションの 2 番のフォントを使う | 警告に `#2` | `I5` |

## 受けいれ条件

- `A1`: 境界の表の行を、テストの中で作ったフォントのディレクトリと `SHEM_SYSTEM_FONT_DIRS` で確かめる。
- `A2`: macOS で、埋め込まない `Symbol` と `ZapfDingbats` の PDF を既定の場所で描き、`/System/Library/Fonts/Symbol.ttf` と `ZapfDingbats.ttf` を選ぶことを、警告で確かめる（手で確かめる）。
- `A3`: Linux で、`fonts-noto-core` などを入れた環境の既定の場所で、Tamil の文字を描けることを確かめる（手で確かめる）。

## テスト設計

テストの名前は `adr0078_i1_…` の形とする。
`I1` のほかは、実装の前に書いて失敗を確かめる。
テストは、機械のフォントに頼らないよう、どれも CLI を `SHEM_SYSTEM_FONT_DIRS` を付けて動かし、テストの中で作ったディレクトリだけを探させる（ライブラリは警告を返さないので、選んだフォントは CLI の警告で確かめる）。

- `I1`、`I2`: 既存のゴールデンを、空のディレクトリと、名前の一致するフォントを置いたディレクトリで通す。
- `I3`、`I4`: テストの中で作った小さな TrueType を、名前と `usWeightClass` と `cmap` を変えて置き、選ぶフォントを警告で確かめる。
- `I5`: 警告の数を数える。
- `I6`: 深さ、数、大きさの境界のファイルを作って確かめる。256 MiB のファイルは、疎なファイルで作る。
- `I7`: wasm で、システムフォントがあれば描ける入力（埋め込まない `Symbol`）が `font program not embedded` になることを確かめる。
- `A2`、`A3`: 手で動かし、結果を PR に書く。

## 前の ADR の変更と仕様書の更新

- [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md) の「`Symbol` と `ZapfDingbats` の代替をしない」と、[ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md) の「そのほか」の文字体系で引けないときの扱いを、この ADR で補う。採択の後に、それぞれのステータスに記録する。
- README と README.ja.md の 6 行と 21 行の決定性の約束を「システムフォントを使わない入力に限る」と書き直し、システムフォントの節を足す。
- リポジトリの CLAUDE.md の冒頭の「どの機械でも同じバイト列の PNG に描く」に、同じ限定を足す。
- 仕様書の「文字」の節に、探す場所と選び方と警告を書く。

## トレードオフ

- システムフォントを使った出力は、機械によって違う。警告でそれを示す。
- 同梱したフォントを先に使うので、名前の一致するシステムフォントがあっても使わない。元のフォントにより近いものを捨てる代わりに、同梱で描けるものの出力を機械によらず保つ。
- 索引を作るために、初めて要るときにディレクトリを読む。macOS の既定の場所では数百のファイルを開く。システムフォントの要らない文書では、索引を作らない。
- 依存を増やさないので、fontconfig の別名や設定（`fonts.conf`）を使わない。

## 参考文献

- [ADR 0062](0062-reconstruct-broken-cross-reference-tables.md)
- [ADR 0067](0067-substitute-fonts-and-remaining-font-programs.md)
- [ADR 0077](0077-shape-complex-scripts-for-substituted-fonts.md)
- OpenType 1.9 `name`、`OS/2`、`post`、`cmap`
- XDG Base Directory Specification
- fontconfig の既定の設定（`fonts.conf`）
