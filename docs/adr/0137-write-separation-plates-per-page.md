# ADR 0137: `shem separate` でページを版ごとのグレースケール PNG に書き出す

Status: superseded [{"part":"書き出しと終了コード","by":["docs/adr/0138-warn-of-substitutes-and-missing-glyphs-in-separate.md"],"kind":"supplement"}]

## 文脈

shem は、ページを版ごとの 16 ビットの連続階調に分ける処理を、ライブラリの `Session::render_separations` として持つ（[ADR 0086](0086-webgl2-separation-preview-and-soft-proof.md)）。
しかし、この処理を CLI から呼ぶ手段は `shem rip` だけであり、`rip` は製版の発注に向けたコマンドである（[ADR 0087](0087-planar-rip-and-tiff.md)、[ADR 0090](0090-gpu-rip-preview.md)）。
そのため、PDF のプロセスの C、M、Y、K と、Separation と DeviceN の特色の版を一枚ずつ画像で見たい利用者は、版指示（Golem の `plates.json`）と製版ジョブ（`job.json`）を用意しなければならない。

ロードマップの「版別の描画」は、DIC と PANTONE の特色、白インク、ニス、箔、エンボスを版ごとに確かめる項目を挙げている（[roadmap.md](../roadmap.md) の「DNP に検査を依頼する特色と加工版」）。
この確かめには、発注の条件を持たない試料 PDF からでも版を画像にできる入口が要る。
本 ADR は、版ごとの画像を書き出すサブコマンド `shem separate` を足し、版の列挙、ファイル名、画素の形式と決定性を決める。

## 調査した事項

本節の事実は、main の 7055666 のソースと、手元で組んだ shem での実行で確かめた。

- CLI の分岐は `render`、`text`、`cover-preview`、`rip`、`rip-check`、`diff`、`help` である（[src/cli.rs L636-L689](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/cli.rs#L636-L689)）。未知の名前は `unknown command` の使い方の誤りになる。手元で組んだ `shem separations x` は `shem: unknown command separations` を出した。
- `shem rip` は `INPUT.pdf`、`--plates`、`--job`、`--output` をすべて必須とする（[src/cli/rip.rs L80-L84](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/cli/rip.rs#L80-L84)）。製版は `RipMode::PdfX4` で行い、PDF/X-4 の入力規則の検査を通らなければ止まる（[src/cli/rip.rs L142-L153](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/cli/rip.rs#L142-L153)、[src/rip/pdf.rs L60-L65](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/rip/pdf.rs#L60-L65)）。
- `rip` は、特色のある PDF に `plates.json` がなければ `plates.json is required for PDF spot plates` で止まる（[src/rip/pdf.rs L117-L122](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/rip/pdf.rs#L117-L122)）。
- `rip` は版を TIFF だけで書く。ファイルは `<ページ>/<版名の十六進>.tiff` で（[src/rip.rs L187-L195](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/rip.rs#L187-L195)）、連続階調は BlackIsZero で標本にインキ量をそのまま入れる（[src/rip/tiff.rs L58-L78](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/rip/tiff.rs#L58-L78)）。8 ビットは `roundEven(c/257)` とする（[ADR 0087](0087-planar-rip-and-tiff.md)）。実装の `(c + 128) / 257` は、`c/257` の端数がちょうど 0.5 にならないので同じ値になる。
- `rip` は出力先を新しいディレクトリに限り、一時ディレクトリに書いてから一度のリネームで公開する（[src/cli/rip.rs L172-L200](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/cli/rip.rs#L172-L200)）。
- `Session::render_separations(page, profile)` は `Planar` と `PageGeometry` の組を返す（[src/render.rs L3156-L3163](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/render.rs#L3156-L3163)）。版は C、M、Y、K の後に特色を名前のバイト列の順に並べる（[src/render/separation.rs L23-L28](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/render/separation.rs#L23-L28)）。
- `Planar` のプロセス版の名前は 1 バイトの `C`、`M`、`Y`、`K` で、特色の版の名前は PDF 名を復号したバイト列である（[src/render/separation.rs L36-L37、L233-L243](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/render/separation.rs#L233-L243)）。したがって、`C` という名前の特色はプロセスのシアンと同じ名前の版になる。`Cyan`、`Magenta`、`Yellow`、`Black` という名前の Separation はプロセス版に写る（[src/render/separation.rs L511](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/render/separation.rs#L511)）。
- `rip` ではない分版では、特色の版は、そのページで描いた色材が出たときに作られる（[src/render/separation.rs L286-L300](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/render/separation.rs#L286-L300)）。`rip` では、文書から集めた特色の版を、すべてのページに先に作る（[src/render/separation.rs L151-L168](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/render/separation.rs#L151-L168)）。
- 印刷条件は、呼び出し側の CMYK の ICC、ページの PDF/X の出力インテント、文書の PDF/X の出力インテントの順に探す（[specifications.md の「版別の連続階調」](../specifications.md#版別の連続階調)）。
- 手元で、shem を path で依存に入れた小さなプログラムから、各ページに `render_separations(page, None)` を 72 dpi で呼んだ。`docs/research/fixtures/` の `2026-12-13-illustrator-plates.pdf`、`2026-12-13-books.pdf`、`2026-12-13-preflight/colorants.pdf`（10 ページ）と `tests/fixtures/golem/sample.pdf`（3 ページ）は、すべてのページが `no PDF/X output intent for page separations` で止まった。`2026-12-13-preflight-graphics/shem-op-icc-groups.pdf`（11 ページ）と `shem-catalog-present.pdf` は、すべてのページが `cannot read the CMYK output ICC profile A2B1 and B2A1` で止まった。手元の試料 PDF の版を書き出すには、CLI から ICC を渡す手段が要る。
- PNG の書き出しは 8 ビットの RGB だけを書く（[src/png.rs L720-L723](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/png.rs#L720-L723)）。行のフィルタは 1 画素 3 バイトの定数で計算する（[src/png.rs L487](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/png.rs#L487)）。
- `render` と `rip` の `--profile [text|json]` は、計測の報告を出すオプションである（[src/cli/rip.rs L16](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/cli/rip.rs#L16)）。ICC を渡すオプションに `--profile` の名前は使えない。
- `shem help <SUBCOMMAND> --ai` は、サブコマンドごとの文書を `SUBCOMMANDS` と個別の関数で持つ（[src/cli/help.rs L50-L79、L694-L778](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/cli/help.rs#L694-L778)、[ADR 0136](0136-cli-help-human-and-ai-json.md)）。
- テストには合成した CMYK の出力プロファイル `fixture_profile()` がある（[tests/common/icc_profile.rs L1、L27](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/tests/common/icc_profile.rs#L27)）。
- Illustrator の比較試料は、同じ代替色を持つ二つの特色の版を、各矩形の中心で C、OP_Varnish、Pseudo_Emboss の順に (0, 1, 0)、(1, 1, 0)、(1, 0, 1) と期待している（[Illustrator の調査](../research/2026-12-13-illustrator-plates.md)）。Acrobat の出力プレビューでは、`shem-op-icc-groups.pdf` の 8 ページの `(370, 700)` が `0 / 50 / 50 / 0` だった（[Acrobat の調査](../research/2026-12-17-acrobat-output-preview.md)）。

## 案の比較

版ごとの画像を CLI から出す入口として、次の三つを比べた。

| 案 | 内容 | 利点 | 欠点 |
| --- | --- | --- | --- |
| A. 新しい `shem separate` | 版指示と製版ジョブを取らず、`render` に近いオプションで版ごとの PNG を書く | 製版の検査と発注の条件に触れない。`render` と同じ `--pages`、`--dpi`、`--jobs` を使える | サブコマンドが一つ増える |
| B. `rip` の拡張 | `--plates` と `--job` を省けるようにし、PNG の出力を足す | 製版と同じ経路を通る | `rip` の「検査を通らなければ公開しない」約束（[ADR 0101](0101-align-pdf-x4-decisions-with-golem.md)）に例外を作る。`rip-check` が照合する出力の形が二つになる |
| C. `render --separations` | `render` に版の出力を足す | 入口が増えない | `render` の `--format png\|ppm` と `--on-unsupported mark` が分版の経路で意味を持たない。ファイル名の規則が一ページ一ファイルから外れる |

本 ADR は案 A を採る。
製版の出力は発注先との約束であり、確認用の画像と同じコマンドに混ぜると、`rip` と `rip-check` の検査の範囲が曖昧になるからである。

## 実装すること

### サブコマンド

`shem separate` を足し、選んだページを版ごとのグレースケール PNG に書く。
分版は `Session::render_separations` の規則をそのまま使い、オーバープリント、`OPM`、Separation の `All` と `None`、隔離 CMYK グループの扱いを変えない（[specifications.md の「版別の連続階調」](../specifications.md#版別の連続階調)）。
PDF/X-4 の入力規則の検査、`plates.json` と製版ジョブの照合は行わない。

オプションは `render` と同じ意味の `--dpi`、`--pages`、`--jobs`、`--box`、`--password`、`--profile [text|json]`、`--profile-detail` を持つ。
加えて、版の印刷条件に使う CMYK の ICC を `--output-icc FILE` で受け取り、画素の深さを `--depth 8|16`（既定 8）で選ぶ。
`--output-icc` を省くと、ページの PDF/X の出力インテント、文書の PDF/X の出力インテントの順に探し、どちらもなければエラーにする。

### 版の列挙

各ページの版は、そのページの `Planar` の版と同じ集合と順にする。
つまり、プロセスの 4 版は描画がなくても必ず書き、特色の版はそのページで描いた色材だけを書く。
同じ名前の Separation の定義が食い違っても、`render_separations` と同じくページの中で最初の定義を使い（[src/render/separation.rs L282-L284](https://github.com/tett23/shem/blob/70556664dd0ad635e239d3cfd64f3e6b751219e8/src/render/separation.rs#L282-L284)）、版の値は代替色によらない。

### ファイル名

出力先 `OUTPUT` の下に、ページごとのディレクトリ `page-<番号>` を作る。
番号は `render` と同じく、ページの数の桁数と 4 のうち大きいほうの桁数に 0 で詰める。
各版のファイルは `page-<番号>/<種別>-<名前>.png` とする。

- プロセス版の種別は `process`、名前は `cyan`、`magenta`、`yellow`、`black` に固定する。`Planar` の `C` と同じ名前の特色と区別するため、プロセス版の名前は `Planar` の名前から作らず、版の位置（先頭の 4 版）から決める。
- 特色の版の種別は `spot`、名前は PDF 名を復号したバイト列を次の規則でエスケープしたものとする。
  - `a`〜`z`、`0`〜`9`、`_`、`-` のバイトはそのまま書く。
  - ほかのバイト（大文字、`.`、`%`、空白、`/`、0x80 以上のバイトなど）は `%` と大文字の十六進 2 桁で書く。
- エスケープした名前は、大文字と小文字を区別しないファイルシステムでも互いに異なる。そのまま書く文字に大文字がなく、`%` の後の十六進が常に大文字だからである。
- ファイル名が 255 バイトを超える版があれば、何も公開せずにエラーにする。

### 画素の形式

PNG は `IHDR`（グレースケールの色型 0、深さ 8 か 16、インターレースなし）、一つの `IDAT`、`IEND` だけを書く。
フィルタと Deflate の選び方は [specifications.md の「PNG と PPM」](../specifications.md#png-と-ppm) と同じにし、1 画素のバイト数を深さに合わせて 1 か 2 にする。
したがって、PNG のバイト列は `render` の PNG と同じく、同じ版の shem で同じ画素と深さなら、機械と `--jobs` によらず同じになる。
網点化はせず、インキ量の連続階調をそのまま書く。

画素の値は、インキが濃いほど暗くする。
インキ量を `c`（0 は無着色、65535 は 100%）とすると、16 ビットの値は `65535 − c`、8 ビットの値は `255 − roundEven(c/257)` とする。
8 ビットの丸めは [ADR 0087](0087-planar-rip-and-tiff.md) の連続階調の TIFF と同じであり、`rip` の TIFF とは明暗だけが逆になる。

### 書き出しと終了コード

出力先は新しいディレクトリを指定し、すでにあればエラーにする。
同じ親ディレクトリに一時ディレクトリを作って分版したページから順に書き、すべてのページが成功したときに、`rip` と同じく一度のリネームで公開する。
失敗したときは、`rip` と同じく一時ディレクトリを消す。
ページの分版は `--jobs` の数まで並列に行い、ページを書いたら画素を手放す。
標準出力には何も書かず、エラーは標準エラーに `shem: <入力のパス>: <場所>: <内容>` の一行で書く。
終了コードは、成功が 0、入力が範囲の外か壊れているか出力に失敗したときが 1、使い方の誤りが 64 とする。

### ヘルプと文書

`src/cli.rs` の `USAGE` と `HELP`、`src/cli/help.rs` の `SUBCOMMANDS` と `separate` の文書を足す。
これにより、[ADR 0136](0136-cli-help-human-and-ai-json.md) がルートのヘルプに並べると決めた「`help` を含む全 7 サブコマンド」は、`separate` を含む 8 になる。
`shem separate --help` は下の「CLI の呼び出しとヘルプ」の文面を出す。
[specifications.md](../specifications.md) の「コマンド」に `separate` の節を足し、README.md の Usage に「Write separation plates」の節を足して README.ja.md を訳し直す。

## 実装しないこと

- TIFF の出力。発注に使う版の TIFF は `rip` が受け持つ。
- 網点化、版ごとの出力の条件、総インキ量の検査。これらは `rip` と `rip-check` の範囲である。
- 選んだ版だけを重ねたソフトプルーフの画像。`ProofPage::image` を CLI から呼ぶ入口は、要るときに別の ADR で決める。
- ページに描かれず、リソースに宣言だけある特色の版の書き出しと、全ページで版の集合を揃えること。
- 版の一覧を書いたマニフェストのファイル。ファイル名から版名のバイト列を復元できるからである。
- `--on-unsupported mark`。分版の経路には代替表示の規則がない。
- PNG の `pHYs` などの補助チャンク。

## CLI の呼び出しとヘルプ

```text
shem separate [--dpi <N>] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art]
              [--output-icc <FILE>] [--depth 8|16] [--password <password>]
              [--profile [text|json]] [--profile-detail] <input.pdf> <output directory>
```

実行例と、書き出すファイルの例を示す。

```text
$ shem separate --dpi 300 --output-icc JapanColor2011Coated.icc book.pdf plates
$ find plates -type f | sort
plates/page-0001/process-black.png
plates/page-0001/process-cyan.png
plates/page-0001/process-magenta.png
plates/page-0001/process-yellow.png
plates/page-0001/spot-%44%49%43%20156.png
plates/page-0002/process-black.png
...
```

`shem separate --help` は次の文面を出す。

```text
usage: shem separate [--dpi <N>] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art] [--output-icc <FILE>] [--depth 8|16] [--password <password>] [--profile [text|json]] [--profile-detail] <input.pdf> <output directory>

Write each process and spot plate of the selected pages as a grayscale PNG.
Darker pixels carry more ink.

  <input.pdf>         PDF to separate
  <output directory>  new directory to publish page-NNNN/<kind>-<name>.png into
  --dpi <N>           resolution, 1 to 1200 (default 150)
  --pages <range>     pages such as 3, 2-5 or 1,3,5-7 (default all)
  --jobs <N>          pages separated at once, 1 to 1024 (default available cores)
  --box <BOX>         media, crop, bleed, trim or art (default media)
  --output-icc <FILE> CMYK output ICC profile (default the PDF/X output intent)
  --depth 8|16        bits per sample (default 8)
  --password <password>   password of an encrypted PDF (default SHEM_PASSWORD)
  --profile [text|json]   print phase timings to stderr (default SHEM_PROFILE)
  --profile-detail        enable fine-grained timers with --profile
  -h, --help          print this help
```

`shem help separate --ai` は、上と同じ引数とオプションを [ADR 0136](0136-cli-help-human-and-ai-json.md) の形の JSON で返す。

## 不変条件

- `I1`: 同じ入力とオプションでは、`--jobs` の値によらず、公開したディレクトリのファイルの集合と各ファイルのバイト列が同じになる。
- `I2`: 各 `page-<番号>` のファイルの数は、そのページの `Planar` の版の数に等しく、`process-cyan`、`process-magenta`、`process-yellow`、`process-black` の 4 ファイルを必ず含む。
- `I3`: 特色の名前のエスケープ `e` について、任意のバイト列 `n` で `e` の逆変換が `n` を返し、異なる `a` と `b` で `e(a)` と `e(b)` を ASCII の小文字に揃えた文字列が異なる。
- `I4`: 各 PNG の幅と高さは `Planar` の `width` と `height` に等しく、画素は深さ 16 で `65535 − c`、深さ 8 で `255 − roundEven(c/257)` に等しい。
- `I5`: 各 PNG のチャンクは `IHDR`、`IDAT`、`IEND` の順の 3 つだけで、`IHDR` の色型は 0、深さは `--depth` の値である。
- `I6`: 終了コードが 0 でなければ、出力先のパスは実行の前と同じ状態にある（なければ作られず、あれば変わらない）。
- `I7`: 公開した各ファイルの名前は 255 バイト以下であり、エスケープ後の名前が 255 バイトを超える版があれば終了コードは 1 になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 特色のない 1 ページ | `page-0001` に process の 4 ファイルだけ | `I2`, `I5` |
| 特色を 1 つ描いた 1 ページ | process の 4 ファイルと spot の 1 ファイル | `I2` |
| 2 ページで、特色を 2 ページだけに描く | `page-0001` は 4 ファイル、`page-0002` は 5 ファイル | `I2` |
| 名前が `C` の特色 | `process-cyan.png` と `spot-%43.png` が別にある | `I2`, `I3` |
| 名前が `Gold` と `gold` の特色 | `spot-%47old.png` と `spot-gold.png` | `I3` |
| 名前が空、`.`、`..`、`%`、0x80 以上のバイト | 空は `spot-.png`、ほかは `spot-%2E.png`、`spot-%2E%2E.png`、`spot-%25.png`、`spot-%80.png` などで書く | `I3` |
| エスケープ後のファイル名がちょうど 255 バイト | 書く | `I7` |
| エスケープ後のファイル名が 256 バイト | 終了 1、出力先なし | `I6`, `I7` |
| インキ量 0、65535、128、129、32767（画素の変換） | 深さ 8 で 255、0、255、254、128。深さ 16 で 65535、0、65407、65406、32768 | `I4` |
| `--jobs 1` と `--jobs 8` | 同じファイルとバイト列 | `I1` |
| 出力先がすでにある | 終了 1、中身は変わらない | `I6` |
| 出力インテントがなく `--output-icc` もない | 終了 1、出力先なし | `I6` |
| 分版で未対応の内容（パターンなど）が 2 ページ目にある | 終了 1、1 ページ目も公開しない | `I6` |
| `--depth 12`、`--output-icc` の値なし | 終了 64 | `I6` |

## 受けいれ条件

- `A1`: `cargo test` で、上の不変条件のテストと、`separate` の使い方の誤りのテストが通る。
- `A2`: `shem help --ai` の `subcommands` に `separate` があり、`shem help separate --ai` が `--output-icc` と `--depth` を含む JSON を返すことを、`cargo test` の結合テストで確かめる。
- `A3`: メンテナーが、手元の CMYK の ICC を `--output-icc` に渡して `2026-12-13-illustrator-plates.pdf` を書き出し、三つの矩形の中心の C、OP_Varnish、Pseudo_Emboss の版の濃さが [Illustrator の調査](../research/2026-12-13-illustrator-plates.md) の (0, 1, 0)、(1, 1, 0)、(1, 0, 1) と合うことを画像を開いて確かめる。手の確かめである。

## テスト設計

テストは合成した PDF と `fixture_profile()` を使い、`--output-icc` で ICC を渡す。
単体テストはエスケープと画素の変換に、結合テストは `shem separate` の実行に置く。

- `adr0137_i1_jobs_do_not_change_output`: 2 ページの PDF を `--jobs 1` と `--jobs 8` で書き、ファイルの一覧とバイト列を比べる。
- `adr0137_i2_plates_follow_page_planar`: 境界の表の 1 から 4 行目の PDF を書き、各ページのファイルの一覧を `render_separations` の版の数と比べる。
- `adr0137_i3_escape_is_reversible_and_case_insensitive`: 境界の表の名前と、0x00 から 0xFF の各 1 バイトの名前で、逆変換と小文字に揃えた後の重複のなさを確かめる。
- `adr0137_i6_i7_file_name_length_limit`: エスケープ後に 255 バイトと 256 バイトになる名前で、書く場合と終了 1 で出力先がない場合を確かめる。
- `adr0137_i4_pixels_invert_ink`: 境界の表のインキ量を、深さ 8 と 16 の画素の変換の単体テストで比べる。結合テストでは、インキ量 0 と 100% を塗り分けた PDF を深さ 8 と 16 で書き、PNG を復号して幅、高さと値を比べる。PNG の復号はテストの中に書く。
- `adr0137_i5_png_chunks`: 書いた PNG のチャンクの並び、色型と深さを確かめる。
- `adr0137_i6_failure_publishes_nothing`: 出力先がある場合、ICC がない場合、2 ページ目が未対応の場合、使い方の誤りの場合に、終了コードと出力先の状態を確かめる。
- `adr0137_a2_help_lists_separate`: `shem help --ai` と `shem help separate --ai` の JSON を確かめる。[ADR 0136](0136-cli-help-human-and-ai-json.md) のテスト `adr0136_i2_help_ai_outputs_valid_json_for_root_and_subcommands` のサブコマンドの一覧に `separate` を足す。
- A3 は手の確かめであり、手順を受けいれ条件に書いた。

## トレードオフ

版の集合をページごとに決めるので、同じ特色でもページによってファイルがないことがある。
文書全体で揃えるには、書く前に全ページの版名を集める段が要り、分版を二度行うか全ページの画素を持つことになる。
本 ADR は分版を一度にし、ページの画素をすぐ手放すほうを選ぶ。

画素の明暗を `rip` の TIFF と逆にするので、同じ版の値を比べるときは反転が要る。
その代わり、画像を開いたときにインキの濃い所が暗く見え、Acrobat と Illustrator の分版の表示と同じ向きで読める。

特色の名前のエスケープは、大文字と非 ASCII をすべて `%XX` にするので、`DIC 156` のような名前は読みにくくなる。
大文字を残すと、大文字と小文字を区別しないファイルシステムで `Gold` と `gold` が同じファイルになるので、読みやすさより取り違えのなさを選ぶ。

## 参考文献

- [ADR 0086](0086-webgl2-separation-preview-and-soft-proof.md)：WebGL2 の分版プレビューとソフトプルーフ。
- [ADR 0087](0087-planar-rip-and-tiff.md)：版別の連続階調から網点と加工用 TIFF を作る。
- [ADR 0090](0090-gpu-rip-preview.md)：RIP の分版を GPU で表示し加工面を立体で検査する。
- [ADR 0101](0101-align-pdf-x4-decisions-with-golem.md)：PDF/X-4 と RIP の判定を分け、Golem と根拠の優先順位をそろえる。
- [ADR 0136](0136-cli-help-human-and-ai-json.md)：`shem help` の人間向けと AI 向けのヘルプ。
- [Illustrator は同じ特色の抜きと重ね刷りをどう表示するか](../research/2026-12-13-illustrator-plates.md)。
- [Acrobat Pro 出力プレビューでのページ別版値の実測](../research/2026-12-17-acrobat-output-preview.md)。
- [PNG (Portable Network Graphics) Specification (Third Edition)](https://www.w3.org/TR/png-3/)、IHDR の色型 0 と深さ 8、16。
