# shem 仕様書

shem は、PDF のページを PNG の画像に描くラスタライザである。
最初の目的は、Golem（https://github.com/tett23/golem ）の PDF の出力の見た目の回帰テストで、見た目の変化を見つけることである。
描いた結果が正しいことを示すものではない。
v1 では、汎用の PDF のラスタライザを目指す（[roadmap.md](roadmap.md)）。

この文書は、shem の今の振る舞いを定める。
設計の決定は `docs/adr/` に連番の ADR として置く。

## 状態

v0.1 の範囲（[ADR 0001](adr/0001-scope-golem-contract-and-determinism.md)〜[0012](adr/0012-parallel-library-api.md)）、musl の配布物でスレッドを増やすと遅くなる問題の修正（[ADR 0013](adr/0013-fewer-allocations-for-musl-threads.md)）、スレッドごとの作業用の場所と、検査と塗りの高速化（[ADR 0014](adr/0014-thread-workspaces-and-faster-check-and-fill.md)）、PNG の書き出し、描画、Flate の展開の高速化（[ADR 0015](adr/0015-faster-png-render-and-decoding.md)）、ブラウザと Deno で動かす wasm のモジュール（[ADR 0018](adr/0018-wasm-module-for-the-browser.md)）、Deflate の探索、密な格子の掃き出し、演算子の数の高速化（[ADR 0019](adr/0019-faster-deflate-sweep-and-operands.md)）、交点の持ち越しを i64 のどの座標でも正しくする変更（[ADR 0020](adr/0020-carried-crossings-for-every-i64.md)）、悪意のある入力への上限（[ADR 0021](adr/0021-limits-on-hostile-input.md)）、キャンバスの外の線分と曲線に時間をかけない変更（[ADR 0022](adr/0022-no-work-for-geometry-off-the-canvas.md)）、線の継ぎ目の miter の点の求め方（[ADR 0023](adr/0023-miter-points-within-the-limit.md)）、リリースの出自の証明と、CI とリリースの固定と保護（[ADR 0024](adr/0024-provenance-and-pinning-for-ci-and-releases.md)）、ページのパスの線と、丸い線端と破線（[ADR 0025](adr/0025-strokes-of-paths-with-round-caps-and-dashes.md)、[ADR 0026](adr/0026-corrections-to-round-caps-and-dashes.md)）を実装し、v0.1.0-rc8 をプレリリースとして出した。
さらに、画像と図版の中身の描画（[ADR 0027](adr/0027-images-and-figures.md)、[ADR 0028](adr/0028-details-left-open-by-images-and-figures.md)、[ADR 0029](adr/0029-details-left-open-by-images-and-forms.md)）と、Form の展開、切り抜きの入れ子、JPEG の走査の上限（[ADR 0030](adr/0030-limits-on-forms-clips-and-jpeg-scans.md)）を実装し、v0.1.0-rc9 をプレリリースとして出した。
現在のソースは、複数のストリームフィルタ（[ADR 0035](adr/0035-decode-pdf-filter-chains.md)）、xref ストリームと増分更新（[ADR 0036](adr/0036-read-pdf-cross-reference-streams-and-updates.md)）、マーク付きコンテンツと互換セクション（[ADR 0037](adr/0037-read-marked-content-and-compatibility-sections.md)）、パスの別名とデバイス色（[ADR 0038](adr/0038-draw-pdf-path-aliases-and-device-colors.md)）を扱う。
ページボックスの選択、ページの回転と倍率、PDF の版に応じた Form の資源参照も扱う（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
横書きと縦書きの文字の位置調整と、文字の輪郭による線とクリップも扱う（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。対応する埋め込みフォントは Form 内でも使える（[ADR 0041](adr/0041-render-text-in-form-xobjects.md)）。
表示対象の動的な注釈の範囲に、薄い灰色の矩形と細いバツを描く（[ADR 0042](adr/0042-mark-dynamic-annotation-regions.md)）。ほかの注釈は、保存済みの外観を描く（[ADR 0076](adr/0076-stored-annotation-appearances.md)）。
版ごとの計画は [roadmap.md](roadmap.md) にある。

## コマンド

```
shem render [--dpi <N>] [--format png|ppm] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art] [--on-unsupported mark] [--password <パスワード>] [--profile [text|json]] [--profile-detail] <入力の PDF> <出力のディレクトリ>
shem separate [--dpi <N>] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art] [--output-icc <FILE>] [--depth 8|16] [--password <パスワード>] [--profile [text|json]] [--profile-detail] <入力の PDF> <出力のディレクトリ>
shem page-info [--dpi <N>] [--box media|crop|bleed|trim|art] [--password <パスワード>] <入力の PDF>
shem help [<SUBCOMMAND>...] [--human | --ai]
shem --version
shem --help
```

`shem` を引数なしで起動したときは、サブコマンド一覧と末尾の `AI Help:` 案内を含む人間向けルートヘルプを標準出力へ出し、終了コード 0 で終わる（[ADR 0136](adr/0136-cli-help-human-and-ai-json.md)）。
`shem help [<SUBCOMMAND>...] [--human | --ai]` は、`--human`（省略時の既定）で人間向けヘルプ、`--ai` で `schema_version` などの構造化 JSON ヘルプを標準出力へ出す。`--human` と `--ai` の同時指定や未知のサブコマンドは終了コード 64 とする。

`render` は、入力の PDF のページを一ページ一ファイルで描く（[ADR 0007](adr/0007-png-output-resolution-and-cli.md)）。

- `--dpi`：1 以上 1200 以下の整数。既定は 150。
- `--box`：描画範囲に使うページボックス。既定は `media`。ほかの値は `crop`、`bleed`、`trim`、`art` で、未知の値は使い方の誤りとする（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
- `--format`：`png`（既定）か `ppm`。
- `--pages`：`3`、`2-5`、`1,3,5-7` の形で、1 から数える。既定はすべてのページ。重なりは一つにまとめる。形が誤っていれば使い方の誤り、ページの数を超えればエラーとする。
- `--jobs`：同時に描くページの数の上限で、1 以上 1024 以下の整数。既定は使えるコアの数（`std::thread::available_parallelism`、取れなければ 1）。出力のバイト列と報告するエラーは `--jobs` によらない（[ADR 0009](adr/0009-render-pages-in-parallel.md)）。
- `--on-unsupported mark`：対象機能に[静的コンテンツの代替表示](#静的コンテンツの代替表示)を使う（[ADR 0053](adr/0053-mark-unrenderable-static-content.md)）。
- `--password`：暗号化した PDF の利用者か所有者のパスワード。省略すると、環境変数 `SHEM_PASSWORD` があればそれを使い、なければ空のパスワードとする。暗号化していない PDF では使わない（[ADR 0063](adr/0063-read-encrypted-pdf-with-passwords.md)）。
- `--profile [text|json]`：処理段階ごとの経過時間、ワーカースレッド別稼働時間、階層 JPEG 復号内訳、および `GlobalAlloc` によるヒープ確保統計を標準エラーへ出力する（[ADR 0131](adr/0131-builtin-phase-and-alloc-profiler.md)、[ADR 0133](adr/0133-reduce-builtin-profiler-overhead.md)）。値を省略した場合は `text` とし、未指定時は環境変数 `SHEM_PROFILE`（`text`、`json`、または空文字列で無効）を参照する。既定ではタイマー計測をフェーズ・ページ単位に留め、細粒度計測（`Canvas::fill` および階層 JPEG のフレーム・スキャン時間）は `0` とする。出力ファイルバイト列、標準出力、終了コードは変更しない。
- `--profile-detail`：`--profile` または `SHEM_PROFILE` が有効なときに `Canvas::fill` および階層 JPEG フレーム・スキャン時間の細粒度計測を有効化し、JSON 出力の `detail` を `true` にする（[ADR 0133](adr/0133-reduce-builtin-profiler-overhead.md)）。未指定時は環境変数 `SHEM_PROFILE_DETAIL`（`1` / `true` で有効、`0` / `false` / 空で無効）を参照する。`--profile` が無効な状態で `--profile-detail` を単独指定した場合は使い方の誤りとする。
- 環境変数 `SHEM_SYSTEM_FONT_DIRS`：[システムフォントによる代替](#システムフォントによる代替)で探すディレクトリ。`:` で区切る。空の文字列ならシステムフォントを使わない。無ければ既定の場所を探す（[ADR 0078](adr/0078-substitute-system-fonts.md)）。
- オプションは `render` の後ろならどこに置いてもよい。同じオプションを二度書くのは使い方の誤りとする。
- 出力のディレクトリがなければ親も含めて作る。ファイルの名前は `page-<番号>.<拡張子>` で、番号はページの数の桁数と 4 のうち大きいほうの桁数に 0 で詰める。同じ名前のファイルは置き換え、ほかのファイルには触れない。ファイルは `.page-0001.png.tmp` のような一時的な名前で書いてから名前を変える。
- 書く前に、描くすべてのページを解釈して検査する（[ADR 0002](adr/0002-pdf-subset-and-out-of-scope-input.md)）。既定では範囲の外の入力があれば、ファイルを一つも書かずに終える。
- 検査と描画は、ページを単位に並列に行う。一つのページは一つのスレッドで描く。ページの番号は小さい順に配り、エラーが出たら新しいページを配らず、実行中のページは最後まで処理する。報告するのは、エラーになったページのうち番号の最も小さいものとする。描画か書き出しのエラーでは、それまでに書いたファイルは残る（[ADR 0009](adr/0009-render-pages-in-parallel.md)）。
- 標準出力には何も書かない。エラーは標準エラーに `shem: <入力のパス>: <場所>: <内容>` の一行で書く。
- 警告は標準エラーに `shem: <入力のパス>: warning: <内容>` の一行で書く。同じ内容の警告は、一つの文書で一度だけ書く。文書を読む時点の警告（[相互参照の表の再構築](#相互参照の表の再構築)）は読んだ直後に書き、読めない ICC のプロファイルの警告（[ICC のプロファイル](#icc-のプロファイル)）と、ページの警告（[静的コンテンツの代替表示](#静的コンテンツの代替表示)と[埋め込まないフォントの代替](#埋め込まないフォントの代替)）は、すべてのページの検査と描画を終えた後に書く。プロファイルの警告はオブジェクトの番号の順に先に書き、ページの警告はその後に、ページの番号の順に、同じページの中では起きた順に書く。警告の行と順は `--jobs` によらない（[ADR 0062](adr/0062-reconstruct-broken-cross-reference-tables.md)）。
- 終了コードは、成功が 0、入力が範囲の外か壊れているか出力に失敗したときが 1、使い方の誤りが 64 とする。

### PDF のページ寸法

`shem page-info` は、PDF の総ページ数と、指定の箱と dpi で描く場合の各ページのピクセル寸法を標準出力に返す。ページツリーから箱、回転、`UserUnit` を解決し、`render` と同じ寸法計算を使う。内容ストリームのデコードと描画前検査は行わず、画像は生成しない。[ADR 0144](adr/0144-report-page-pixel-dimensions-without-rendering.md)

出力は末尾に改行がある UTF-8 の JSON オブジェクトである。`schemaVersion` は 1、`pdfSha256` は元の PDF バイト列の小文字 64 桁の SHA-256 とする。`dpi` と `box` は実際に使った値、`pageCount` はページ数である。`pages` は全ページを順に含み、各要素の `page` は 1 始まり、`width` と `height` は PNG の IHDR と一致する正の整数である。

`--dpi`、`--box`、`--password` は `render` と同じ値と既定値を使う。ファイルやページの幾何を読めなければ終了コード 1 とし、JSON を出力しない。幾何のエラーにはページ番号を含める。使い方の誤りには終了コード 64 を返す。入力を開いたときの警告は標準エラーへ書く。

### 静的コンテンツの代替表示

`--on-unsupported mark` は受け付けるが、今は対象が無く、出力と標準エラーは付けないときと同じになる。`ShadingType` 4〜7 のメッシュは[シェーディング](#シェーディング)の規則で描き（[ADR 0072](adr/0072-shadings-and-patterns.md)）、`JBIG2Decode` の画像は [JBIG2](#jbig2) の規則で復号する（[ADR 0070](adr/0070-jbig2-decoder.md)）。以下は、対象があるときの代替表示の規則である。対象の必須の辞書項目、参照、先行する復号段、描画位置と上限を事前に検査し、残りの描画も検査する。事前検査が失敗した場合は画像を一枚も出力しない。

代替表示は不透明な RGB (224, 224, 224) の領域に、RGB (96, 96, 96) の対角線を幅 1 画素、線端 butt で描く。シェーディングの対象ではシェーディング自身の `BBox`、省略時に Form の中なら最も内側の Form の `BBox` を使う。描画単位の代替表示は元の描画順で現在のクリップとページの内側に描く。描画領域が空なら代替表示を省く。

ページ直下に `BBox` のない対象があり、描画が空になると事前検査で確定できなければ、通常と同じ寸法のページに代替画像だけを出力する。CLI は代替表示の各原因と実際の置き換え範囲を、ページ番号とページ内の出現順で標準エラーに書く。ページ全体を置き換えた場合は、そのページにあるすべての原因をページ全体の代替として報告する。代替表示を含め、選択されたページをすべて出力できれば終了コードは 0 とする（[ADR 0053](adr/0053-mark-unrenderable-static-content.md)）。

### 版ごとの PNG

`shem separate` は、選んだページを版に分け、一つの版を一つのグレースケール PNG に書く（[ADR 0137](adr/0137-write-separation-plates-per-page.md)）。
分版の規則は [版別の連続階調](#版別の連続階調) と同じである。
PDF/X-4 の入力規則の検査と、`plates.json` や製版ジョブとの照合は行わない。

- `--dpi`、`--pages`、`--jobs`、`--box`、`--password`、`--profile`、`--profile-detail` は `render` と同じ意味を持つ。
- `--output-icc`：版の印刷条件に使う CMYK の ICC 出力プロファイルのファイル。省略すると、ページの PDF/X の出力インテント、文書の PDF/X の出力インテントの順に探し、どちらもなければエラーにする。
- `--depth`：標本のビット数。`8`（既定）か `16`。
- 同じオプションを二度書くのは使い方の誤りとする。

各ページには、プロセスの 4 版と、そのページで描いた特色の版を書く。
プロセス版は描画がなくても書く。
ページに描かれない特色の版は書かないので、特色のファイルの集合はページごとに異なりうる。

ファイルは `<出力のディレクトリ>/page-<番号>/<種別>-<名前>.png` に置く。
番号の桁数は `render` と同じである。

- プロセス版は `process-cyan.png`、`process-magenta.png`、`process-yellow.png`、`process-black.png` とする。
- 特色の版は `spot-<名前>.png` とする。名前は PDF 名を復号したバイト列で、`a`〜`z`、`0`〜`9`、`_`、`-` をそのまま書き、ほかのバイトを `%` と大文字の十六進 2 桁で書く。たとえば `DIC 156` は `spot-%44%49%43%20156.png` になる。
- 異なる特色の名前は、大文字と小文字を区別しないファイルシステムでも異なるファイル名になる。
- ファイル名が 255 バイトを超える版があればエラーにする。

画素は、インキが濃いほど暗い。
インキ量を `c`（0 は無着色、65535 は 100%）とすると、16 ビットの値は `65535 − c`、8 ビットの値は `255 − roundEven(c/257)` である。
網点化はしない。

出力先は新しいディレクトリを指定し、すでにあればエラーにする。
同じ親ディレクトリに作った一時ディレクトリへページを書き、すべてのページが成功したときに一度のリネームで公開する。
失敗したときは一時ディレクトリを消し、版を一つも公開しない。
ファイルの集合とバイト列は `--jobs` によらない。
システムフォントは使わない。

標準出力には何も書かず、エラーは標準エラーに `render` と同じ形の一行で書く。
終了コードは、成功が 0、入力が範囲の外か壊れているか出力に失敗したときが 1、使い方の誤りが 64 とする。

警告は、次の三種類を標準エラーに `render` と同じ形 `shem: <入力のパス>: warning: <内容>` の一行で書く（[ADR 0138](adr/0138-warn-of-substitutes-and-missing-glyphs-in-separate.md)）。
警告は終了コードと出力を変えない。

- `rebuilt the cross-reference table`：[相互参照の表を再構築](#相互参照の表の再構築)した。
- `substituted <代替> for <BaseFont>`：フォントを[同梱の代替](#埋め込まないフォントの代替)で描いた。条件と書き方は `render` と同じである。
- `no glyph for some characters of <BaseFont>`：埋め込まれていないフォントのコードに、同梱の代替のグリフが一つも無く、何も描かずに送りだけを進めた。`<BaseFont>` の書き方は代替の警告と同じである。

最後の警告では、描画モード 3（不可視）の文字、非表示のオプショナルコンテンツの中の文字と、Unicode の文字列が空白か見えない文字だけのコードを数えない。
空白か見えない文字は、U+0000〜U+0020、U+007F〜U+00A0、U+00AD、U+061C、U+1680、U+180E、U+2000〜U+200F、U+2028〜U+202F、U+205F〜U+206F、U+3000、U+FE00〜U+FE0F、U+FEFF、U+E0000〜U+E0FFF とする。
Unicode の文字列が分からないコードは数える。
埋め込まれたフォントの `.notdef` と、手続きの無い Type3 のグリフは対象にしない。
`render` は、この警告を書かない。
`rip` は、これらの警告を書かない。埋め込まれていないフォントを使う PDF と `.notdef` を使う PDF では、[エラーで止まる](#製版で止める文字)。

再構築の警告は文書を読んだ直後に書き、ほかの警告は出力先を公開した後に、ページの番号の順に、同じページの中では起きた順に書く。
同じ内容の警告は、一つの文書で一度だけ書く。
警告の行と順は `--jobs` によらない。
終了コードが 1 のときに書く警告は、再構築の警告だけである。
読めない ICC のプロファイルは、分版で使えばエラーになるので、警告にしない。

### PNG と PPM

- `render` の PNG は `IHDR`（8 ビット、RGB、インターレースなし）、一つの `IDAT`、`IEND` だけを書く。`separate` の PNG も同じ三つのチャンクだけを書き、`IHDR` は 8 ビットか 16 ビットのグレースケール（色型 0）とする（[ADR 0137](adr/0137-write-separation-plates-per-page.md)）。
- 行のフィルタは、四つの型（None、Sub、Up、Average の種別 0〜3、[ADR 0125](adr/0125-limit-png-filter-candidates.md)）のうち、フィルタ後のバイトを符号つきとみなした絶対値の和が最も小さいもの（同じなら番号の小さいもの）を選ぶ。左の画素との差は 1 画素のバイト数だけ離れたバイトから求め、そのバイト数は RGB で 3、8 ビットのグレースケールで 1、16 ビットのグレースケールで 2 とする。
- `IDAT` は zlib の形式で、ヘッダーは `78 01`。Deflate は、32 KiB のウィンドウと 3 バイトのハッシュの鎖（たどるのは 4 まで、[ADR 0123](adr/0123-reduce-deflate-max-chain.md)）で最も長い一致（同じ長さなら近いもの）を選ぶ貪欲法（一致成立時は開始位置のみを連鎖へ登録、[ADR 0124](adr/0124-skip-deflate-match-hash-updates.md)）と、固定のハフマンの符号の一つのブロックで書く。CRC-32 と Adler-32 は自前で計算する。
- PNG のバイト列は、同じ版の shem で画素と形式が同じなら同じになる。版が違えば、画素が同じでも変わることがある。
- PPM は `P6\n<幅> <高さ>\n255\n` の後に画素を並べたもので、バイト列は画素だけで決まる。

## 表紙とブックカバーのプレビュー

`shem cover-preview --finishing FILE [--box trim|bleed] [--dpi N] [--guides] [--pp] [--die on|off] [--die-background RRGGBB] [--profile [text|json]] [--profile-detail] INPUT.pdf OUTPUT.png` は、Golem の一ページ PDF と加工指示から表示用 PNG を作る（[ADR 0112](adr/0112-preview-golem-cover-finishing.md)、[ADR 0146](adr/0146-preview-die-cut-covers.md)）。
`--box` の既定は `trim`、`--dpi` の既定は 150 とする。

加工指示の JSON は明示して渡し、版 1 と版 2 を読む。
版番号と PDF の SHA-256、ページ、PDF に明示された二つのページボックス、パネルの並びと包含、用紙・背の情報、加工種別を照合する。
加工指示の異常は該当項目のパスを標準エラーに出し、終了値 1 を返す。
使い方の誤りは終了値 64 を返す。
設計用テンプレートを処理したときは、その旨を標準エラーに出す。

`--guides` は実際の描画行列を使い、断裁線とパネルの境界を重ねる。
`--pp` は仕上がり矩形内の画素に、指定された外面の PP の見え方を概算する。
両オプションを独立して切り替えられる。
製版と確定校正には、それぞれ既存の出力経路を使う。

### 加工指示の版 2

版 2 は、版 1 のキーに `binding` と `die` を足したもので、どちらのキーも必須とする（[ADR 0146](adr/0146-preview-die-cut-covers.md)）。

- `binding` は `left` か `right` で、パネルの並びと一致しなければエラーにする。
- `spine.mode` に `production` を許す。このとき `widthMm` と `blockThicknessMm` は正の数、`adjustmentMm` は任意の符号の数、`productionPdfSha256` は 64 桁の小文字の十六進とする。背幅の足し算は確かめ直さず、本文の PDF とも照合しない。
- `die` は、型で抜く形か `null` とする。`null` なら、版 1 と同じに描く。

`die` は、次の六つのキーをすべて持つ。

| キー | 値 |
| --- | --- |
| `outline` | 輪郭のパスか `null` |
| `corners` | 角丸の `{radiusMm, at}` か `null`。`at` は、丸める角を `topLeft`、`topRight`、`bottomRight`、`bottomLeft` の順に重複なく並べる。角の名前は、回転を掛ける前の PDF の座標で読む |
| `windows` | 窓のパスの配列 |
| `plate` | `null` |
| `pdf`、`pdfSha256` | 型の線の PDF の名前と SHA-256 か、ともに `null`。その PDF は開かない |

パスは、PDF の既定のユーザー空間の座標で書いた一つの閉じた部分パスとする。
`["M",x,y]` で始め、一つ以上の `["L",x,y]` か `["C",x1,y1,x2,y2,x,y]` を挟み、`["Z"]` で終える。

次のどれかに当たれば、版 1 と同じ形のエラーにし、PNG を作らない。

- `outline`、`corners`、`windows` のどれも無いか、`outline` と `corners` がともにある。
- パスの線分か曲線の端点が、`trimBox` の外に 0.02 mm を超えて出る。制御点は外にあってもよい。
- `radiusMm` が正の数でないか、一つの辺の両端で丸める角の半径の和が、その辺の長さを 0.0001 pt を超えて上回る。0.0001 pt は、`trimBox` の座標を pt の小数 4 桁に丸めたことによる辺の長さの誤差である。
- `jacket` に `corners` がある。

輪郭の自己交差、輪郭の外接矩形と `trimBox` の一致、窓と輪郭の位置は確かめない。

### 型で抜いた表示

`--box trim` では、描画、PP、型、ガイドの順に重ねる。
型では、残る範囲の被覆を `k` として、画素の各成分を `composite(背景, 255 − k, 画素)` に置き換える。

- `k` の初期値は、輪郭を非ゼロの規則で塗った被覆とする。輪郭は、`outline` があればそれ、`corners` があれば角を丸めた `trimBox` の矩形、どちらも無ければ `trimBox` の矩形とする。
- 窓ごとに、`k` を `mul_alpha(k, 255 − 窓の被覆)` に置き換える。
- 角の丸みは、係数 0.5522847498 の三次ベジエ曲線一つで描く。
- 座標は 1/256 画素に丸め、面積が負のパスは点の順を逆にするので、パスの向きは結果に影響しない。

`--die-background` は、抜いた所の色を六桁の十六進の RGB で指定し、既定は `FFFFFF` とする。
`--box bleed` では、塗り足しが輪郭の外まで続くことを確かめられるように、絵柄を抜かない。

`--guides` では、`outline` か `corners` があれば、`trimBox` の矩形の断裁線の代わりに輪郭を描き、窓があれば窓の縁も描く。
線は幅 1 画素で、断裁線と同じく、残る側に描く。
`--box bleed` でも同じ線を描く。

`--die off` は、型の合成とガイドの両方を止める。
版 1 の加工指示では、`--die` と `--die-background` は結果に影響しない。

## 差分の画像

`shem diff [--format png|ppm] [--jobs <N>] <前> <後> <出力>` は、shem が書いた画像を比べ、違う画素に色を付けた差分の画像を書く（[ADR 0010](adr/0010-diff-images.md)）。

- `<前>` と `<後>` がどちらもファイルなら、二枚を比べる。違えば `<出力>` に差分の画像を書き、標準出力に `differ: <違う画素の数> pixels in <x0> <y0> <x1> <y1>` を一行書く（`x1` と `y1` は含まない）。同じなら何も書かない。`<出力>` のディレクトリは作らない。
- どちらもディレクトリなら、直下の `.png` と `.ppm` のファイル（`.` で始まるものを除く）を同じ名前どうしで比べる。違う組だけ、`<出力>` のディレクトリに `<拡張子を除いた名前>.<png|ppm>` で差分の画像を書く。標準出力には、名前の順に `differ: <名前>: ...`、`added: <名前>`（後にだけある）、`removed: <名前>`（前にだけある）を一行ずつ書く。出力のディレクトリがなければ作り、ほかのファイルには触れない。
- 片方がファイルでもう片方がディレクトリなら、使い方の誤りとする。
- 組は `--jobs`（既定は使えるコアの数）で並列に比べる。標準出力の行と報告するエラー（名前の順で最初のもの）は `--jobs` によらない。
- 読むのは、8 ビットの RGB でインターレースのない PNG（CRC を確かめ、補助のチャンクを読み飛ばす）と、最大値 255 の P6 の PPM だけで、ほかはエラーにする。画素の数が 2^28 を超える画像もエラーにする。PNG の `IDAT` は、`IHDR` から決まる大きさ `高さ × (幅 × 3 + 1)` を超えて伸長すれば、そのバイトを書く前に、大きさの不一致と同じ文 `malformed image: the image data does not have the size of the image` のエラーにする（[ADR 0021](adr/0021-limits-on-hostile-input.md)）。
- 差分の画像の大きさは、二枚の幅と高さのそれぞれ大きいほうとする。その画素の数が 2^28 を超えれば、画素を作る前に `the diff image is too large: <幅> × <高さ> pixels` のエラーにし、`<後>` の画像のエラーとして報告する（[ADR 0021](adr/0021-limits-on-hostile-input.md)）。明るさを `L = (299 R + 587 G + 114 B + 500) / 1000` とし、片方にしかない画素を緑 `(0, 160, 0)`、後のほうが暗い画素を赤 `(230, 0, 0)`、明るい画素を青 `(0, 90, 255)`、明るさが同じで色が違う画素を紫 `(180, 0, 180)`、同じ画素を `255 − (255 − L) / 4` の灰色にする。違う画素を囲む矩形の 2 画素から 3 画素外に、橙 `(255, 160, 0)` の枠を、同じ画素の上にだけ描く。
- 終了コードは、違いがなければ 0、違いがあれば 1、画像を読めないか出力に失敗したら 2（標準エラーに `shem: <パス>: <内容>`）、使い方の誤りなら 64 とする。

## テキストの抽出

`shem text INPUT.pdf [--pages FIRST-LAST] [--format text|json] [--literal TEXT]` は、PDF のテキストを UTF-8 で標準出力に書く（[ADR 0089](adr/0089-extract-pdf-text.md)）。
`--pages` は 1 始まりの閉区間を指定する。
省略すると全ページを選ぶ。
`--literal` は指定した文字列がそのまま現れる行を選ぶ。
テキスト形式では各行の先頭に `ページ番号:` を付ける。

抽出器はページと Form XObject の内容を呼び出し順に読む。
有効な最外の `ActualText` があれば、範囲の内容を一度だけその代替テキストで置き換える。
それ以外では `ToUnicode` を参照し、対応がない場合は単純フォントの既知の Encoding と字形名から文字列を得る。
復号できないコードには U+FFFD を出し、`unmapped_code` の診断を付ける。
文字列は正規化せず、合字に対応する複数の文字と結合文字を保つ。

行送り命令で、または基線に垂直な向きに直前の文字サイズの半分以上移動したときに行を区切る。
縦組みでは縦の書字方向を基準とする。
字間から空白を補わない。
`text` 形式が補う区切りは、行間の LF と、ページ間の U+000C である。

`json` 形式では、ページ番号 `page`、文字列の配列 `runs`、診断の配列 `diagnostics` をページごとに返す。
各文字列はページ内の 1 始まりの出現順 `order`、本文 `text`、PDF のページユーザー座標における矩形 `rect`（左下 x、左下 y、右上 x、右上 y）、復号元 `source` を持つ。
復号元は `ActualText`、`ToUnicode`、`Encoding`、または U+FFFD に置き換えたことを示す `replacement` である。

診断はページ番号と理由を持ち、文字表示命令の診断にはオブジェクト番号と復号した内容上のオフセットも付く。
抽出できるテキストがないページは空の配列と `no_text` を持つ。

終了コードは、抽出できれば 0、PDF の破損、未対応の暗号化、解釈上限の超過や入出力エラーでは 1、使い方の誤りでは 64 とする。
Rust API の `shem::text::extract` は CLI と同じ抽出器を使う。

## ライブラリ

`shem` のクレートは、コマンドが使う描画の API を公開する（[ADR 0012](adr/0012-parallel-library-api.md)）。v0.x の間、この API は版を上げずに変えうる。

- `shem::parallel::run(count, jobs, task)` は、`task(0)` から `task(count − 1)` を最大 `jobs` 個のスレッドで実行する。番号は小さい順に一度ずつ配り、エラーの後は新しい番号を配らず、実行中の仕事は最後まで実行する。返すのは、エラーになった番号のうち最も小さいものとそのエラーで、スレッドの数と終わる順によらない。`jobs` が 1 なら、呼び出したスレッドで順に実行する。仕事のパニックは呼び出し元に伝わる。`shem::parallel::available_jobs()` は使えるコアの数（取れなければ 1）を返す。
- `shem::parallel::run_with(count, jobs, init, task)` は、`run` と同じ順と規則で、スレッドごとの状態を渡す。スレッドが始まるときに `init()` で状態を作り、`task(&mut state, i)` に渡す。`run` は、状態のない `run_with` である（[ADR 0014](adr/0014-thread-workspaces-and-faster-check-and-fill.md)）。
- `shem::render::Session` は、一つの文書を一つの解像度で描く入り口で、フォントのキャッシュ（[ADR 0011](adr/0011-speed-up-without-changing-bytes.md)）と復号した画像のキャッシュ（[ADR 0027](adr/0027-images-and-figures.md)）をページ、検査と描画、スレッドの間で共有する。ページは 0 から数える。`check` と `render` は一つのページを、`check_pages` と `render_pages` は複数のページを並列に扱い、`pages` の並びで最も前のページのエラーを返す。`render_pages` は、描いた画像の参照（`&Canvas`）を、描いたスレッドで `consume` に一度ずつ渡す。画像の領域は、そのスレッドの次のページで使い回すので、残したい画像は `consume` の中で写す（[ADR 0014](adr/0014-thread-workspaces-and-faster-check-and-fill.md)）。`consume` のエラーは `PageError::Consume`、描画のエラーは `PageError::Render` になる。
- `shem::render::Workspace` は、スレッドが検査と描画のページの間で使い回すバッファ（演算子、グラフィックス状態のスタック、パス、塗りの作業用の場所、アウトラインのバッファ、画像）である。`Session::check_with(&mut ws, page)` と `Session::render_with(&mut ws, page)` は、その中で一つのページを扱い、`render_with` の画像は次のページまで `ws` の中に残る。同じ `Workspace` で続けて扱っても、結果は `check` と `render` と同じである。`check_pages` と `render_pages` は、スレッドごとに一つの `Workspace` を使う。
- `Session::with_jobs(doc, dpi, jobs)` と `Document::pages_with(jobs)` は、ページの内容の復号を最大 `jobs` 個のスレッドで行う。ページの木は一つのスレッドでたどり、エラーは番号の最も小さいページのもので、一つのスレッドと同じである（[ADR 0015](adr/0015-faster-png-render-and-decoding.md)）。
- `Session::from_pages(doc, pages, dpi)` は、先に読んだページを借りる。検査が通ったページの演算子を持ち、そのページの描画は内容を解析しなおさずにそれを使う。検査していないページは描画で解析する（[ADR 0015](adr/0015-faster-png-render-and-decoding.md)）。CLI は `Document::pages_with_box(jobs, page_box)` で `--jobs` と `--box` の指定を渡してから、この入り口を使う。ほかのページ読み込みの入り口と wasm では `MediaBox` を使う（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
- `shem::raster::Canvas::fill` は、パスの覆いを `Vec` に集めずに、掃きながら画像に重ねる。結果は、`coverage` を `Canvas::paint` したものと同じである（[ADR 0015](adr/0015-faster-png-render-and-decoding.md)）。
- `shem::error::Error` は、場所（ページ、オブジェクト、位置）と文を `Box` の中に持ち、`page()`、`object()`、`offset()`、`message()` で読む（[ADR 0019](adr/0019-faster-deflate-sweep-and-operands.md)）。
- `render_page` と `check_page` は、一つのページのための `Session` で描く。
- `Document::parse_with_password(data, password)` は、暗号化した PDF をパスワードで開く。`Document::parse(data)` は、空のパスワードで開くのと同じである（[ADR 0063](adr/0063-read-encrypted-pdf-with-passwords.md)）。
- `FontCache::with_system_font_dirs(dirs)` と `Session::with_system_font_dirs(dirs)` は、同梱した代替で描けないフォントを、`dirs` のシステムフォントで描く。`FontCache::new()` と、これを呼ばない `Session` は、システムフォントを使わない。`shem::font::system_font_dirs()` は CLI が渡す一覧（`SHEM_SYSTEM_FONT_DIRS` か既定の場所）を、`shem::font::default_system_font_dirs()` は既定の場所を返す（[システムフォントによる代替](#システムフォントによる代替)、[ADR 0078](adr/0078-substitute-system-fonts.md)）。
- `Session` はスレッドの間で共有でき（`Sync`）、画像（`Canvas`）はスレッドの間で受け渡せる（`Send`）。

### ページ画像の座標変換

`Session::render_geometry_v1(page)` は、通常描画の画像と、その描画で使った幾何情報を返す（[ADR 0088](adr/0088-page-coordinate-map.md)）。
引数のページ番号は 0 始まりで、返り値のページ番号は元の PDF の 1 始まりの番号とする。
幾何情報には、元の PDF バイト列の SHA-256 を表す小文字 64 桁の十六進文字列、画像の幅と高さ、選択した描画矩形、`UserUnit`、dpi、正規化した回転角を含む。
描画矩形は PDF の既定ユーザー空間で左下の x、y と右上の x、y の順に並び、各座標と `UserUnit` を Q32.32 で保持する。

`PageGeometry::matrix()` は、初期変換行列の Q32.32 の各成分を十進の整数文字列で返す。
成分を `[a, b, c, d, e, f]` とすると、PDF 座標 `(x, y)` は画像の `(ax + cy + e, bx + dy + f)` に写る。
画像の左上の外縁は原点で、各画素の中心は半整数にある。
画像寸法を画素単位に切り上げても、行列の倍率は変わらない。

`PageGeometry::pixel_to_pdf(x, y)` は、画像の位置を同じ行列で逆に写し、PDF 座標の各成分を Q32.32 の最近接偶数に丸める。
描画矩形を写した範囲の外では、画像内の切り上げによる余白を含めて `None` を返す。
行列が特異か、座標の計算で桁があふれる場合はエラーを返す。

### 版別の連続階調

`Session::render_separations(page, profile)` は、16 ビットの版別画素と `PageGeometry` を返す（[ADR 0086](adr/0086-webgl2-separation-preview-and-soft-proof.md)、[ADR 0088](adr/0088-page-coordinate-map.md)）。
版は C、M、Y、K の順に並び、その後に特色を PDF 名のエスケープを復号したバイト列の順に並べる。
画素は左上から行順に並び、値 0 は無着色、65535 はインキ量 100% を表す。

印刷条件は、呼び出し側が渡す CMYK の ICC 出力プロファイル、ページの PDF/X の出力インテント、文書の PDF/X の出力インテントの順に探す。
選んだ階層に複数の PDF/X の出力インテントがあるか、使える出力プロファイルを読めなければエラーを返す。
プロファイルには ICC v2 または v4 の `A2B1` と `B2A1` を求める。入力色の ICCBased にも読めるプロファイルを求める。
分版経路の色変換では、格子の頂点を単体補間し、通常の RGB 描画では従来の補間を使う。
分版経路の ICC 曲線のべきは、指数を既約な有理数にして Q32.32 の最近接偶数に丸める。
整数の累乗の上下界と、等号のときの奇数因子を使って丸め先を確かめる。128 ビットの仮数で上下界を分けられないときは変換エラーを返す。

分版経路はパスと文字の輪郭の塗りと線、ステンシルマスク、プロセス色の標本画像を扱う。
縁の画素には、[覆い](#描画)の割合だけインキを載せる。製版の `rip` だけは、[塗る画素の規則](#製版で塗る画素)が違う。
線には `OP`、塗りには `op` を使い、`op` のない辞書が `OP` を指定した場合、その値を両方に使う。
ノックアウトでは指定外の版を抜き、オーバープリントでは指定外の版を残す。
現在色を DeviceCMYK で指定してオーバープリントするときは、`OPM` が 1 なら値が 0 の成分の版も残す。
Separation の `All` は全版に適用し、`None` は描かない。
標本画像では、`OPM` が 1 でも値が 0 のプロセス版を塗り替える。CMYK の標本は色変換を経由せず、各版で補間する。
画像のマスクとクリップは、標本を版に重ねるときの不透明度に反映する。

`sh` は、`ShadingType` が 2（軸方向）か 3（放射状）で、`ColorSpace` が DeviceCMYK、Separation、DeviceN のどれかなら版に描く（[ADR 0142](adr/0142-paint-axial-and-radial-shadings-on-plates.md)）。
版の値は、画素の中心で関数を評価した色空間の成分から直接に求める。成分を 0 から 1 に収め、65535 を掛けて最近接偶数に丸める。代替色、出力プロファイル、RGB は経由しない。
位置、`Domain`、`Extend`、関数の計算は、RGB 出力の[シェーディング](#シェーディング)と同じである。

- 成分と版の対応は、同じ色空間の塗りと同じである。Separation の `All` は、後から現れる特色を含むすべての版に描き、`None` の成分は描かない。
- 塗りと同じく、オーバープリントには `op` を、不透明度には `ca` を使う。`op` が無効なら、描く画素で成分のない版を 0 にし、有効なら残す。`OPM` が 1 でも、値が 0 の成分を版に描く。
- 画素の不透明度はクリップの値と `ca` の積とする。`BBox` はクリップに加える。シェーディングが描かない画素では、すべての版が元の値を保つ。
- DeviceCMYK を明示した隔離 Form の中では、DeviceCMYK のシェーディングをそのレイヤーに合成し、特色のシェーディングはエラーにする。

次のシェーディングを描こうとすると、`unsupported in page separations: ` に続けて理由を示すエラーを返す。

| 入力 | 理由の文 |
| --- | --- |
| `ShadingType` が 1、4、5、6、7 | `a shading of type <型>` |
| DeviceCMYK、Separation、DeviceN 以外の色空間 | `a shading color space other than DeviceCMYK, Separation and DeviceN` |
| DeviceCMYK で、資源の `DefaultCMYK` が DeviceCMYK 以外の空間を指す | `a DeviceCMYK shading with DefaultCMYK` |

分離とノックアウトを行わず、外側で不透明な Normal 合成をする CMYK の透明グループは、内部の内容を現在の版へ直接描く。
DeviceCMYK を明示した隔離 Form は、ノックアウト、ソフトマスク、オーバープリントが無効で、Normal 合成をするプロセス4版のときに別のレイヤーへ描く（[ADR 0105](adr/0105-composite-isolated-cmyk-rip-groups.md)）。
レイヤーは呼び出し元のクリップと Form の `BBox` に従い、透明から始める。各画素に CMYK の色材量と共通の不透明度を保持する。
レイヤーを親と合成するときは `Do` の `ca` をレイヤーの不透明度に掛け、色材量と不透明度を固定小数点の Normal 合成で求める。
特色の標本、JPEG 2000 の標本変換、Matte 付きの画像マスク、パターン、上の表のシェーディング、そのほかの別個の合成を要する透明グループとグラフィックス状態のソフトマスクではエラーを返す。

### ソフトプルーフ

`Session::render_proof_page` は印刷条件と分版を保持した `ProofPage` を返す。`ProofPage::image` は版ごとの表示設定、紙白と黒インキの設定、表示色空間を受け取り、表示条件に合わせた不透明な RGBA を返す。
版の表示を切り替えたときは、分版済みの画素を保持したまま、非表示の版を濃度 0 として合成する。
特色を表示する場合は、PDF の代替色で濃度ごとの見え方を近似する（[ADR 0086](adr/0086-webgl2-separation-preview-and-soft-proof.md)）。

プロセス版は出力プロファイルの `A2B1` を通して評価し、インキ量がすべて 0 なら PCS の D50 を使う。
特色の濃度から求めた XYZ を濃度 0 の XYZ で成分ごとに割り、0 から 1 に収めてプロセス版の XYZ に掛ける。
紙白のシミュレーションを選べば、出力プロファイルの媒体白点を反映して黒点を保つ。
黒インキだけを選べば媒体相対の白点と推定した黒点を保ち、両方とも選ばなければ D50 を保ちながら推定した黒点をゼロへ写す。

`ProofPage::lookup_table` はプレビュー用の版 1 の変換表を返す。CMYK から XYZ への表は 17 点ずつで K が最内周、XYZ から CMYK への表は 33 点ずつで Z が最内周とする。
確定画素には表を使わず、プロファイルの元の格子を使う。
PNG は同じ RGBA の行順と寸法で、sRGB なら `sRGB`、Display P3 なら固定 ICC の `iCCP` を付け、フィルタ 0 と無圧縮 DEFLATE の IDAT 一つで書く。

ブラウザの `preparePaperProofCanvas` は用紙の出力 ICC を分版時に使用し、用紙の指定がなければ現在の出力条件の選択順序に従う。
`paperColorXyzD50` を指定すると、その色を媒体白点として一度だけ適用する。
Rust で同じ補正を行う入口は `ProofPage::image_with_paper_white` である。
用紙色だけの変更で版の値と名前は変わらず、画面と PNG は同じ紙白を使う。
ブラウザは白点の由来を返し、指定色による表示を近似と示す。
使用可能な ICC が見つからなければエラーを返し、ICC があっても使用可能な白点がなく用紙色も指定されていなければ、紙白の由来を未設定として紙白補正なしで表示する（[ADR 0110](adr/0110-preview-paper-color-and-thickness.md)）。

ブラウザの `resolvePaperThickness` は紙厚とその由来を返す。
実測または製品仕様の紙厚を使い、指定がなければ坪量にかさを掛けて紙厚を µm で推定する。
かさの入力がなければプレビュー専用の1.0 cm³/gを使う。
連量から坪量を算出する場合は、1,000枚の質量を kg、原紙の幅と高さを mm で指定する。
紙厚も坪量も求まらないときは厚みを未設定として返す（[ADR 0110](adr/0110-preview-paper-color-and-thickness.md)）。

### 製版コマンド

`shem rip INPUT.pdf --plates FILE --job FILE --output DIR [--profile [text|json]] [--profile-detail]` は、PDF と版指示、製版ジョブを読み込む（[ADR 0090](adr/0090-gpu-rip-preview.md)）。
指定したジョブから描画範囲、dpi、版ごとの出力と発注条件を読み、PDF の CMYK 出力インテントを使う。
製版前に PDF/X-4 の対応範囲の規則を検査する。適用される規則の違反または判定不能があれば TIFF を公開しない（[ADR 0101](adr/0101-align-pdf-x4-decisions-with-golem.md)）。
印刷条件と合わない装置の色、紙面にかかる注釈、レイヤーの `AS`、DeviceN の重複した色材名でも止まる。条件と文面は[色、注釈とレイヤーの規則](#色注釈とレイヤーの規則)で定める。

出力先は新しいディレクトリを指定する。
すべてのページの TIFF を同じ親ディレクトリに作った一時ディレクトリへ書き、成功したときに一度のリネームで指定先に公開する。
出力先がすでにある場合はエラーにする。
成功は終了 0、入力や書き出しの失敗は 1、使い方の誤りは 64 とする。

[刷らない線の版](#pdf-からの製版)の TIFF は書かない（[ADR 0145](adr/0145-read-plates-json-version-2.md)）。
成功したときは、その版ごとに一行の警告を標準エラーに書き、終了 0 のままとする。
並びは、版名のバイト列の順とする。

```text
shem: book.pdf: warning: plate Die (cut) is not printed; no TIFF was written
```

#### 製版で止める文字

`rip` は、埋め込まれていないフォントの文字か、埋め込んだフォントの `.notdef` を示す PDF では止まり、TIFF を一つも公開しない（[ADR 0139](adr/0139-stop-rip-on-fonts-that-are-not-embedded.md)、[ADR 0140](adr/0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md)）。
標準エラーに `shem: <入力のパス>: <場所>: <内容>` の一行を書き、終了 1 とする。
止まるのは、示したコードが次のどれかに当たる場合である。

| 条件 | 内容 |
| --- | --- |
| 埋め込んだフォントのコードが、グリフ 0（`.notdef`）を選ぶ。輪郭が空の `.notdef` も含む | `code <コード> of <BaseFont> selects the .notdef glyph` |
| 埋め込まれていないフォントのコードに、同梱の代替のグリフが無い。Unicode の文字列が[空白か見えない文字](#版ごとの-png)だけのコードは、次の行に入れる | `no glyph for code <コード> of <BaseFont>, which is not embedded` |
| 埋め込まれていないフォントの、そのほかのコード。空白も含む | `font program not embedded: <BaseFont>` |

描画モード 3（不可視）の文字は、`.notdef` の条件では数え、埋め込まれていないフォントの二つの条件では数えない。
非表示の[オプショナルコンテンツ](#オプショナルコンテンツ)の中の文字は、見える文字と同じに数える。
どちらも、ISO 15930-7:2010 の 6.5.1、6.5.2 と 6.24 の範囲に合わせている。

`<コード>` は、コードのバイト列を大文字の十六進で `<41>`、`<0E01>` のように書く。
`<BaseFont>` の書き方は、[代替の警告](#埋め込まないフォントの代替)と同じである。
場所は、ページの番号と、文字を描く演算子のオフセットである。Form の中では、オブジェクトの番号も書く。

次のものでは止まらない。

- コードを一つも示さないフォント。選んだだけのフォントや、空文字列である。
- 手続きの無い Type3 のグリフ。
- 埋め込んだ CMap の `notdefchar` か `notdefrange` が、グリフ 0 でないグリフに写したコード。

調べるのは、`rip` が版を描くために解釈する内容だけである。
描かない注釈の外観（`Popup` や、`OC` で非表示のものなど）、呼ばれない Form、選ばれない Type3 の手続きと、描画モード 3 か 7 で示した Type3 の手続きの中は調べない。
描く注釈の外観は、`Stamp` なども含めて調べる。

エラーは、ページの番号、演算子、文字列の中のコードの順で最初の一つだけを書く。
引数、出力先と入力ファイル、PDF と PDF/X-4 の入力規則、`plates.json` と発注条件のエラーは、これより先に書く。
ページの中では、ほかの分版のエラーと合わせて、先に起きたほうを書く。
ジョブの版名と分版した版名の不一致は、そのページを描いた後に調べる。

#### 製版で塗る画素

`rip` がパスから版を作るとき、画素は塗るか塗らないかのどちらかで、縁の濃度を下げない（[ADR 0151](adr/0151-paint-rip-plates-by-pixel-centers-without-dropouts.md)）。
塗る画素の被覆率を 255、塗らない画素を 0 とし、その後の濃度、重ね刷り、透明の合成、網点の計算は[版別の連続階調](#版別の連続階調)と同じにする。

対象は、塗り、線、文字の輪郭、切り抜き、画像とシェーディングの外形である。
連続階調の版と加工の版にも使う。
画像の標本の選び方、画像マスクの標本から作る濃度、ソフトマスクの値は変えない。

パスを[描画](#描画)の手順で線分の列にし、次の画素の和集合を塗る。

1. **中心が中にある画素**：各行の中心を通る水平線とパスの交点を求め、nonzero か偶奇の規則で内側になる、長さが正の区間 [a, b) を決める。中心がその区間にある画素を塗る。
2. **細い部分**：1 の区間に画素の中心が無ければ、区間の中点を含む画素を塗る。各列の中心を通る垂直線でも区間を求め、同じように補う。
3. **面積 0 の部分パス**：一つの部分パスだけで見て、どの行と列の中心線でも内側の長さが 0 なら、交点を含む画素を塗る。
4. **点**：どの行と列の中心線にもかからない部分パスは、外接する矩形の中心を含む画素を塗る。ただし、その画素か、周りの八つの画素のどれかを 1〜3 で塗るなら、何も足さない。

計算の細部は次のとおりである。

- 行と列の中心線は、版の中のものだけを使う。区間は、版の範囲で切ってから中点を求める。
- 線分の端が中心線の上にあるときは、座標の小さい端だけを交点に数える。画素は、下限を含み上限を含まない範囲とする。
- 同じ位置の交点はまとめて数え、内側が続くなら一つの区間とする。交点は整数の分数のまま厳密に比べる。
- 点が一つだけの部分パスは、閉じていれば 4 の点として扱い、開いていれば何も塗らない。
- 面積 0 の画像は描かない。

文字の塗りと、文字による切り抜きでは、グリフの輪郭のうち面積 0 のものを、この規則を当てはめる前に除く（[ADR 0153](adr/0153-leave-glyph-contours-without-area-out-of-rip-fills.md)）。
アクセントを載せる位置などの目印が、版に出ないようにするためである。

- 面積 0 の輪郭とは、始点、線の端、曲線の端と制御点が、すべて一つの直線の上にある輪郭である。点が一つだけのものと、すべての点が同じ位置にあるものも含む。
- 判定には、拡大や回転をする前のグリフの座標を使い、丸めずに比べる。小さく組んで 1 画素に満たなくなった輪郭は残る。
- 切り抜きに使った文字の輪郭がすべて面積 0 のときは、何も残さない。
- 文字の線と Type3 の文字では除かない。

この規則では、1 画素に満たない線と、文字のほかの面積 0 の塗りが、1 画素の幅でつながって残る。
文字のほかの面積 0 の切り抜きは、中身をすべて隠さず、1 画素の線か点の範囲を残す。
1 画素に満たない切り抜きの中に、さらに細い形を描くと、二つが別の画素になり、何も残らないことがある。

`rip-check` は、同じ規則で版を計算し直して照合する。
`render`、`separate`、画面の校正のプレビューは、縁の画素を[覆い](#描画)の割合で塗るので、縁と細い線の値は `rip` と違う。

### PDF からの製版

`rip::TiffJob::render_pdf` は、PDF、必要な場合は Golem の `plates.json`、ページボックス、検査モードと CMYK 出力プロファイルの指定を受け取り、各ページの TIFF を返す（[ADR 0087](adr/0087-planar-rip-and-tiff.md)）。
プロファイルを省略した場合は、分版経路の規則で PDF/X 出力インテントを選ぶ。
一つでもエラーがあれば、文書の TIFF を返さない。
[製版で止める文字](#製版で止める文字)は、どちらの検査モードでも同じ内容のエラーにする（[ADR 0139](adr/0139-stop-rip-on-fonts-that-are-not-embedded.md)、[ADR 0140](adr/0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md)）。

特色のある PDF では、version 1 か 2 の `plates.json` を必須とする（[ADR 0145](adr/0145-read-plates-json-version-2.md)）。
PDF の SHA-256、復号した特色名のバイト列の集合、各色材の DeviceCMYK 代替色を照合する。
同名の Separation は同じ代替空間と濃度変換を持たなくてはならず、DeviceN では各特色の `Colorants` にその Separation が要る。
版の項目は、version 1 では `name`、`role`、`cmyk`、`maxUm` の四つ、version 2 ではこれに `material` を加えた五つのキーをすべて持つ。
余分なキー、欠けたキー、知らない用途と、ほかの version はエラーにする。
`material` は箔の色名などを印刷所へ伝える文字列で、空でない文字列か `null` とする。
製版は `material` の中身を解釈せず、TIFF はその値によらない。

版の用途は `plates.json` の指定を使い、用途ごとに次のように扱う。

| 用途 | 使える version | Separation All を止める | TIFF を書く | `maxUm` |
| --- | --- | --- | --- | --- |
| `spot` | 1、2 | いいえ | はい | `null` |
| `white`、`varnish`、`op-varnish`、`high-uv`、`emboss`、`pseudo-emboss`、`foil` | 1、2 | はい | はい | `null` |
| `height` | 1、2 | はい | はい | 正の整数 |
| `deboss` | 2 | はい | はい | `null` |
| `cut`、`crease`、`perforate` | 2 | はい | いいえ | `null` |

Separation All を止める用途の版が一つでもあれば、描画領域に Separation All の描画がかかる場合にエラーにする。

TIFF を書かない用途の版を、刷らない線の版と呼ぶ（[ADR 0145](adr/0145-read-plates-json-version-2.md)）。
断裁、折り、ミシン目の線を伝える版で、インキも箔も載せない。
PDF との照合では、ほかの版と同じに扱う。
製版ジョブの `plates` と `delivery` には書かず、書いてあれば、ページを描く前に版名と用途を示すエラーにする。
各ページの結果の `unprinted` に、版名と用途を版名のバイト列の順に並べる。

刷らない線の版を色材に持つ塗り、線、文字、シェーディングがオーバープリントでなく、描画領域の画素にかかる場合は、版名とページを示すエラーにする。
ほかの版に、線の形の白い抜けが残るからである。
線を置くときは、オーバープリントにする。

PDF/X-4 モードでは、製版前に `shem::rip_input::pdfx4::inspect` と同じ入力規則を検査する（[ADR 0101](adr/0101-align-pdf-x4-decisions-with-golem.md)）。
Catalog の XMP では、PDF/X-4 宣言（`pdfx4-declaration`）、文書の識別子、日付と題名を検査する。
XMP のストリーム形式、名前空間接頭辞、パケットの開始属性と `Trapped` の値も確認する。
Info に対応項目があれば文字・日付を XMP の値と照合し、トレーラーのファイル ID は `trailer-id` で独立して判定する（[ADR 0103](adr/0103-check-pdf-x4-document-identification.md)）。
対応する RDF/XML 表現は文書の `rdf:Description` の属性と直接子要素、および対応する Alt と Seq の配列である。
未対応の表現や 1 MiB の読み取り上限に達した場合は判定不能を返す。
版指示、発注条件と分版能力の検査は入力規格の判定とは別に扱う。
PDF/X-4 製版では Catalog の PDF/X 出力インテントを使う。異なるプロファイルを明示した製版は RIP 未対応となる。
許容した埋め込み網点を無視したことを、TIFF と一緒に返す。

### 分版済みデータの TIFF 出力

`rip::TiffJob::encode_page` は、分版済みの連続階調から一ページ分の Classic TIFF を作る（[ADR 0087](adr/0087-planar-rip-and-tiff.md)）。
連続階調は版ごとの符号なし 16 ビットの標本で、左上を原点とする行順のタイルとして渡す。
全版の幅、高さ、dpi をそろえ、各版のタイルはページを過不足なく覆う。
連続階調、出力指定、発注条件の版名を PDF 名の復号後のバイト列で照合する。

網点の順位は Rational Tangent 法の整数格子で計算する。
画素のページ座標と版の位相から順位を引き、濃度 `c` を順位の上限 `roundEven(cN/65535)` に変換する。
`rip::Screen::measurements(dpi)` は、表示用に実効角（度）と実効線数（本/インチ）を返す。

TIFF はリトルエンディアン、非圧縮、一つの IFD と一つのストリップで書く。
網点は WhiteIsZero の 1 ビットで上位ビットから詰め、行末の残りを 0 で埋める。
連続階調は BlackIsZero の 8 ビットか 16 ビットで書く。
8 ビットでは `roundEven(c/257)` に縮約する。
各ファイルの相対パスは、1 始まりのページ番号のディレクトリの下に、版名のバイト列を小文字の十六進表記にした名前と拡張子 `.tiff` を置く。

埋め込み網点の再現、Group 4 圧縮、発注先が扱えないビット深度を指定するとエラーになる。
PDF/X-4 の入力から抽出した網点などの指定を渡すと、禁止された指定をエラーにする。
許容した埋め込み網点を無視したときは結果に記録する。
いずれかの版にエラーがあれば、TIFF の集合は返らない。

### オフセット印刷条件の検査

`offset::check_ink` は分版済みの網点化前の標本から、総インキ量を検査する（[ADR 0093](adr/0093-offset-print-conditions.md)）。
画素ごとに C、M、Y、K の符号なし 16 ビット値を足し、その和を推奨の境界、印刷方式の上限、発注先の上限と別々に比較する。
推奨の境界に等しいときも警告に数え、二つの上限は超えたときに違反に数える。
各判定の件数とページ、y、x の順で最初の位置、および検査領域の最大の和を返す。
連続階調の生成に失敗した場合は未確認を返す。
発注先の上限は指定値を使い、DNP メディア・アートの入稿票を明示した案件に限り、その票の 320% を使う。

`offset::check_screens` は網点を出力する版の集合を照合し、各版の整数格子と位相を指定値と比べる。
線数は dpi と格子から有理数で比較し、線/cm の指定は 127/50 倍して lpi にする。
非周期網点は線数の比較の対象外とする。

`offset::Target::check` は、参照データのハッシュ、パッチ、用紙、測定条件と評価量を照合する。
一致しない欄を返し、条件が一致する場合にだけ、ΔE*ab または同じ入力網点面積率に対する TVI の差を許容差と比べる。
差が許容差に等しい場合は範囲内とする。

### RIP の入力を調べる API

`shem::rip_input::observe(pdf, dpi)` は、PDF を読み、ページを復号し、事前検査してから通常の RGB 描画を行う（[ADR 0092](adr/0092-verify-rip-output.md)）。
すべてのページを描ければページ数を返す。
止まった場合は最初に止まった工程と元の診断を返す。
DPI は呼び出し側が指定し、フォントは同梱のものを使う。

`shem::rip_input::classify_gwg` には、配布 ZIP の SHA-256、手引きの版、試料の相対パスと PDF の SHA-256 を渡す。
ZIP のハッシュが一致した配布物について、呼び出し側からローカルの PDF を受け取り、指定のハッシュと照合する。
報告は ZIP のハッシュと相対パスの順に並び、個別パッチと組み合わせページを区別する。
欠けたファイルや目視での照合待ちは未確認、ハッシュのずれや想定した拒否と違う結果は不一致、描画を求めた場合の描画停止は未対応とする。
拒否を求めた場合は、工程、理由と診断に含まれる位置が一致したときに合格とする。

`shem::rip_input::pdfx4::halftones` は、PDF/X-4 の入力検査に使う転送関数と網点の辞書を調べる。
ページのリソースから、Form、パターン、Type3 フォント、ソフトマスクのグループへ進む。
`TR`、`HTP`、`Default` 以外の `TR2`、`HalftoneName`、Type 1 と 5 以外の網点を報告する。
Type 5 では子の網点も調べる。
この検査の結果は、対象の辞書についての判定を表す。

### Classic TIFF の版を照合する API

`shem::rip_input::tiff::read` は、入稿用の Classic TIFF を読み、画素寸法、整数 DPI と標本形式を返す（[ADR 0092](adr/0092-verify-rip-output.md)、[ADR 0087](adr/0087-planar-rip-and-tiff.md)）。
対象は II、単一の IFD、非圧縮の単一ストリップである。
IFD のタグ順と型を確認し、外部値とストリップの位置、長さ、偶数境界を、参照の前に検査する。
標本は 1 ビットの WhiteIsZero、8 ビットと 16 ビットの BlackIsZero を読む。
1 ビット画像の各行は上位ビットから読み、行末の未使用ビットが 0 であることを確かめる。

`shem::rip_input::tiff::compare_plates` はページ番号と復号済みの版名で、渡された TIFF と承認済みの標本を対応付ける。
版の欠落と余分な版、構造エラー、寸法や標本形式の違いを報告する。
復号した全標本を比較し、違う標本の数と、ページの左上から行順で最初に違った座標を返す。
見当は、呼び出し側が指定した座標の標本を同じページの全版で比較する。
承認済み SHA-256 が指定された場合はファイルを照合し、標本も寸法も一致していれば、ハッシュの違いを直列化の差として報告する。

### 入稿案件と実機記録を照合する API

`shem::delivery_evidence::evaluate` は、検査計画、案件の情報、元の入力と、検査 ID ごとの証跡を受け取る（[ADR 0094](adr/0094-delivery-evidence.md)）。
案件 ID、製版指示の版とハッシュ、RIP 設定、承認した見本を参照し、必須検査と除外が元の計画の内容に対応することを確認する。
受領確認の検査では `press`、`visual` と期待値 `accepted` を指定する。
DNP 向けの案件は、版名と版数、版別濃度、見当、網点、極性と受領確認を要求する。
除外は、対象にする版と指示書の根拠を持つ。

証跡の JSON を読むと、案件 ID、検査 ID、計画、PDF、加工指示、ジョブ、出力プロファイルと納品ファイルの SHA-256 を照合する。
版ファイルはページ番号と PDF の版名を復号したバイト列で識別する。
証跡の `files` はこの組で整列し、重複を含まない。
受領確認の `receipt` は、照合する受領書原本の SHA-256 を指定する。
証跡の `judge` は記録にある判定者を示す。

入力や受領書が異なる場合と必要な記録が欠ける場合は未確認とする。
対象が一致した記録で拒否されていれば不一致とする。
測定では `measurement` の `unit`、条件を固定した SHA-256 の `conditions`、有理数の `value` を使う。
条件が一致した実測値は許容差を含めて比較し、有理数は分子と正の分母の二要素の配列で表す。

従来形式を受け取る Rust API では、必須検査と受領確認がすべて合格した一般案件を検査済みとする。
DNP の案件全体を検査済みとするには、製版ジョブの検査コマンドで方針と範囲を指定する。
`Report::to_json` は、検査 ID と版キーを整列して、同じ入力と証跡から同じバイト列の報告を返す。
除外は証跡の判定と別に記録し、合格の件数に含めない。

### 製版ジョブの検査コマンド

`shem rip-check book.pdf --plates plates.json --job job.json --plan plan.json --output plates` は、基になった PDF と設定から版 TIFF を再計算し、出力ディレクトリの TIFF を読み取り専用で検査する（[ADR 0092](adr/0092-verify-rip-output.md)）。
計画の `mode: pdfx4` では、JSON の `inputConformance` が規則 ID、位置、根拠、各判定と集約を返す。
集約は違反を優先し、違反がない状態で適用規則が判定不能、または適用規則が評価されなければ判定不能となる。
この集約には対応する入力規則の範囲が付き、製版可否や納品条件は `production` に記録する。
`mode: pdf` では `inputConformance` を省く（[ADR 0101](adr/0101-align-pdf-x4-decisions-with-golem.md)）。

PDF/X-4 の入力規則の根拠は、どれも ISO 15930-7:2010 の条項である。
Acrobat の観測を根拠にした規則はない。
各規則の ID、条項と、同じ対象のうち製版（`production.ripCapability`）または入稿（`production.deliveryChecks`）で判定する事項を次の表に示す。
回帰の試料は `docs/research/fixtures/` の下のパスで示す。

| 対象 | 規則 ID（条項） | 製版と入稿で判定する事項 | 回帰の試料 |
| --- | --- | --- | --- |
| Separation、DeviceN、Colorants | `devicen.colorants`、`separation.definition`（6.4.3.4） | 版を選べるか、代替 CMYK が `plates.json` と一致するか | `2026-12-13-preflight/colorants.pdf` と、手で組んだ PDF |
| OP、op、OPM | `icc-overprint-mode`、`icc-profile-use`（6.4.3.3） | 版ごとの重ね刷りと抜き | `2026-12-13-preflight-graphics/shem-op-icc-groups.pdf` |
| 透明グループ | `transparency-group-color-space`、`transparency-blend-mode`（6.20） | 分版できないグループは RIP 未対応 | `2026-12-13-preflight-graphics/shem-op-icc-groups.pdf`、`shem-op-icc-groups-unisolated.pdf` |
| ICC、OutputIntent | `output-intents`、`output-condition-identifier`、`output-profile-reference`、`output-profile-icc`（6.4.2.1）、`iccbased-profile-icc`、`iccbased-output-profile-identity`（6.4.3.3） | CMYK 出力変換の有無。明示したプロファイルが Catalog と異なれば RIP 未対応 | `2026-12-13-preflight-graphics/shem-catalog-present.pdf`、`shem-catalog-missing.pdf`、`shem-catalog-class.pdf` |
| 特色と加工版 | `devicen.colorants`、`separation.definition`（6.4.3.4） | 版の用途、高さ、極性、TAC、網点、証跡を `plates.json`、`job.json` と検査計画で照合する | `2026-12-13-books.pdf`（同じ代替色の特色版）と、手で組んだ PDF |
| 装置の色空間 | `device-color-space`（6.4.3.2） | 版に描ける色空間か | 手で組んだ PDF |
| 注釈の矩形 | `annotation-rect`、`printer-mark-rect`（6.17） | なし | 手で組んだ PDF |
| レイヤーの構成 | `optional-content.AS`、`optional-content.Name`（6.24） | なし | 手で組んだ PDF |
| DeviceN の色材名 | `devicen.names`（6.1.1） | 版を選べるか | 手で組んだ PDF |
| ExtGState、網点 | `extgstate.TR`、`extgstate.TR2`、`extgstate.HTP`、`halftone.name`、`halftone.type`（6.13） | 埋め込み網点を無視できるか、発注条件が埋め込み網点を求めるか | 手で組んだ PDF |

#### 色、注釈とレイヤーの規則

次の六つの規則は、違反の条件と内容を表のとおりとする（[ADR 0150](adr/0150-stop-rip-on-four-more-pdf-x4-violations.md)）。
`rip` は、ほかの入力規則と同じく、`PDF/X-4 input violation: <規則 ID>: <内容>` のエラーで止まる。
判定不能のときは、`violation` の代わりに `indeterminate` と書き、内容に読めなかった項目の名前を書く。

| 規則 ID | 違反になる条件 | 内容 |
| --- | --- | --- |
| `device-color-space` | 印刷する要素を、印刷条件で使えない装置の色空間で描く | `DeviceRGB does not match the CMYK output condition` など |
| `annotation-rect` | `TrapNet` と `PrinterMark` のほかの注釈の `Rect` が、紙面の枠と重なる | `a <Subtype> annotation overlaps the <枠の名前>` |
| `printer-mark-rect` | `PrinterMark` の `Rect` が、TrimBox（無ければ ArtBox）と重なる | `a PrinterMark annotation overlaps the <枠の名前>` |
| `optional-content.AS` | `OCProperties` の `D` か、`Configs` のどれかの構成に `AS` がある。空の配列も含む | `an optional content configuration has AS` |
| `optional-content.Name` | 同じ構成に、`Name` の文字列が無い | `an optional content configuration has no Name` |
| `devicen.names` | ファイルのどれかの DeviceN に、`None` を除いて同じ色材名が二つ以上ある。使われない DeviceN も調べる | `DeviceN names <名前> more than once` |

印刷条件は、PDF/X の出力インテントの ICC プロファイルが表す色空間である。
使える装置の色空間は、印刷条件ごとに次のとおりである。
エラーの文面では、印刷条件を `CMYK`、`RGB`、`gray` と書く。

| 印刷条件 | 使える装置の色空間 |
| --- | --- |
| CMYK | DeviceGray、DeviceCMYK |
| RGB | DeviceRGB |
| グレー | DeviceGray |

`device-color-space` は、塗り、線、文字、画像マスク、画像、シェーディングを描くときの色空間を調べる。
色空間を選んだだけで描かなければ、違反にしない。
非表示のレイヤーの中も調べる。

- 装置の色空間は、`DefaultGray`、`DefaultRGB`、`DefaultCMYK` で置き換えた後の色空間で判定する。Indexed と Pattern は、基底の色空間で判定する。
- 色を指定せずに描いた要素は、初期値の DeviceGray で判定する。`DefaultGray` があれば置き換える。
- Type3 を除くフォントの、描画モードが 3 か 7 の文字は調べない。Type3 の手続きの中は、描画モードによらず調べる。
- Type3 の `d1` の手続きの中では、指定した色を描画で使わないので、文字を描いたときの色で判定する。ステンシルマスクでない画像は描かないので調べない。シェーディングは自分の色で描くので、その色空間で判定する。
- `TrapNet` と `PrinterMark` のほかの注釈の外観と、ソフトマスクの画像とグループの内容は調べない。

出力インテントから印刷条件が分からなければ、判定不能とする。

`annotation-rect` の紙面の枠は BleedBox である。
無ければ、TrimBox、ArtBox、CropBox、MediaBox の順に、最初にあるものを使う。
`printer-mark-rect` では代わりの枠を使わず、TrimBox も ArtBox も無いページの `PrinterMark` は違反にしない。
`Rect` と枠は、左下と右上の順に直してから比べ、面積のある重なりだけを違反にする。辺や角が接するだけなら違反にしない。
注釈のフラグ、外観の有無と `OC` は、判定を変えない。
`Annots`、注釈の `Subtype` か `Rect`、または枠を読めなければ、判定不能とする。

レイヤーの規則では、null の `AS` を無いものとし、空の `Name` を認める。
`D` が無いか、構成が辞書でなければ、判定不能とする。

ジョブの JSON には `dpi`、`box`、版別の `plates` と `delivery` を指定する。
出力プロファイルは PDF/X の出力インテントから選ぶ。
`shem::rip::Job::parse` は同じ設定を Rust API で読み取る。

[刷らない線の版](#pdf-からの製版)は、ジョブにも検査計画の `plates` にも書かない（[ADR 0145](adr/0145-read-plates-json-version-2.md)）。
報告は、`production` の `unprintedPlates` に、版名と用途を `{"name":"Die","role":"cut"}` の形で、版名のバイト列の順に並べる。
刷らない線の版が無いときは、このキーを書かない。
出力ディレクトリにその版の TIFF があれば、余分な版として不一致にする。

検査計画は版の順序、総インキ量の上限と、ID ごとの検査を固定する。
各 ID は重複させず、ASCII 英数字、ハイフン、下線で書く。
ページは 1 から数え、標本の座標は回転後の左上から 0 で数える。
版の照合には PDF 名を復号したバイト列を使う。

再計算した連続階調、網点、総インキ量と、納品 TIFF の構造、解像度、標本、指定されたハッシュを比較する。
再計算が停止した場合は、その工程に依存する検査を未確認として残す。
[製版で止める文字](#製版で止める文字)があれば、計画の `mode` によらず、`rip-capability` を `unsupported` とし、`rip` と同じ場所と内容を理由に書いて、終了 1 とする。`inputConformance` の判定は変わらない（[ADR 0139](adr/0139-stop-rip-on-fonts-that-are-not-embedded.md)、[ADR 0140](adr/0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md)）。

版 TIFF の属性は `stage: "tiff"` と `kind: "tag"` で照合する（[ADR 0099](adr/0099-check-selected-plate-tiff-tags.md)）。
`point` には `page` と `plate` を指定する。
`expected` は `{"tag":"dpi","value":2400}` のように属性名と期待値を持つ。
属性の `width` と `height` は正の画素数、`dpi` は読取器が正規化した正の整数とする。
`bitsPerSample` は 1、8、16 のいずれかとし、`photometricInterpretation` は `whiteIsZero` と `blackIsZero` を使う。

読取器が TIFF を復号したときは、報告に属性名と実測値を記す。
ファイルの欠落や復号エラーでは個別属性を未確認にし、版 TIFF 全体の検査に原因を残す。
未知の属性名と期待値の型の誤りは計画エラーにする。
旧形式の文字列による属性の指定は未対応とする。

オフセット印刷条件の周期網点は、`cell` と有理数の範囲 `minLpi`、`maxLpi` を指定し、ジョブの格子、位相と線数を照合する。
実機の記録は計画と同じディレクトリの `evidence/<検査ID>.json` から読み、証跡のハッシュを報告する。
案件の受領確認では、案件と入力のハッシュを照合し、`evidence/<検査ID>.receipt` の原本と記録された判定者を確認する。
製版指示書、RIP 設定と承認見本のダイジェストを、元の計画ファイルのバイト列から求めた SHA-256 で結び付ける。

入稿案件の検査は `delivery.policy` に `general` または `dnp` を指定する（[ADR 0098](adr/0098-identify-required-delivery-check-scopes.md)）。
`delivery.scopes` は必須 ID と範囲を対応付ける。
案件全体の区分は `plateSet` と `receipt` で、版別の区分は `density`、`registration`、`screen` と `polarity` で指定する。
版別の範囲には `page` と小文字の十六進表記 `plateHex` の組の配列を入れる。
`plateSet` の `expected` は案件全体のページと版の組の配列とする。
`receipt` は `visual` と期待値 `accepted` を指定する。

DNP 向けでは案件全体の版集合、一件の受領確認と、各納品版の四つの版別区分を要する。
対象外の版と区分は `delivery.exclusions` に `page`、`plateHex`、`role`、`check` と根拠の `clause` を記す。
範囲の漏れ、無効な区分、同じ版・区分の検査と除外の重複は計画エラーとする。
証跡の欠落や相違があれば案件は未確認となる。
報告の `delivery` に案件の ID、版、方針、判定と除外を記す。

`general` では計画が挙げた検査を評価する。
方針を省いた旧形式では、案件全体に受領の検査が一つだけあれば従来どおり照合する。
複数の必須検査を含み、方針が確定しない計画では、確認できた個々の記録を報告し、案件全体は未確認とする。

オフセットの測色では、記録の `basis` と `measured` を読み、計画とジョブのハッシュおよび検査 ID を照合する。
測色値は `l`、`a`、`b`、または `inputPercent` と `increasePoints` を有理数の組で指定する。
条件が一致した場合は許容差を含めて比較し、条件が異なるか記録が欠ける場合は未確認とする。
外部照合の証跡はハッシュを記録し、照合の判定を確定できるまでは未確認とする。

報告は UTF-8 の JSON で、入力ハッシュと検査計画を含む。
検査結果は工程、ページ、版順、y、x、ID の順に並び、末尾に LF を一つ付ける。
すべての必須検査が合格すれば 0、不一致、未対応、未確認を一件でも含めば 1、引数、計画または必須入力の読み取りの誤りでは 2 を返す。

### RIP プレビュー用の格子

`rip_preview::PreviewSource` は、版別画素とページの dpi から、総インキ量の警告と高さメッシュを作る（[ADR 0090](adr/0090-gpu-rip-preview.md)）。
総インキ量は表示状態にかかわらず C、M、Y、K の 16 ビット値を足した和とする。
和に 100 を掛けた値が、上限パーセントに 65535 を掛けた値を超える画素を警告にする。
上限と等しい画素は範囲内とし、欠けた標本や不正な版配置を上限超過と区別して返す。

高さ版名と最大の高さを指定した場合は、その版の各画素の中心を頂点とする。
頂点の間隔は `25400/dpi` µm とし、各頂点の高さは最大の高さに `標本/65535` を掛けた値とする。
位置と高さは既約分数で返す。

`PreviewSource::regions` は、辺の上限に合わせてページのタイルを列挙する。
`PreviewSource::tile` の高さメッシュには、タイルの外にある隣の画素を各辺に一列ずつ含める。
左上の頂点がタイル内にある各四角形を左上から右下への対角線で分け、三角形を返す。

### ブラウザの高さ面プレビュー

[高さ面アダプター](../wasm/relief.ts) は、高さ版の名前と最大高さを受け取り、準備済みの分版を別の Canvas に描く（[ADR 0090](adr/0090-gpu-rip-preview.md)）。
`readProofRelief` に渡す版名は、分版のマニフェストと同じ十六進のバイト列で指定する。
`prepareReliefCanvas` は高さとニスの標本を整数テクスチャに置く。
確定した合成画素を与えた場合は、高さ面に貼って表示する。

WebGL2 は画素中心の頂点を描き、深度検査を行う。
各頂点の傾きは中央差分で求め、ページの端では片側差分を使う。
タイルの継ぎ目をまたぐ頂点も、隣接標本を使って同じ差分を取る。
一画素しかない軸の傾きは 0 とする。
高さの強調倍率は頂点の高さと、法線を求めるための差分の両方に反映する。

陰影には [ADR 0097](adr/0097-share-relief-lighting-rules-with-aleph.md) の照明式を使う。
法線、光源方向と視線を同じ座標系の単位ベクトルにし、法線と光源方向の内積の正の部分を拡散反射の係数とする。
光沢には、光源方向と視線の和を正規化し、法線との内積の正の部分を 32 乗して、ニスの濃度を掛ける。
光源方向と視線が正反対のときは光沢を 0 とする。

ドラッグとホイールは視点だけを変える。
状態通知には現在の高さ倍率を含め、初期値の 1 はページの横、縦、高さの実寸比を表す。
WebGL2 を使えない場合とコンテキストを失った場合は、理由を状態通知に含める。
高さ面の表示は分版、製版 TIFF と確定校正 PNG を変更しない。

## wasm のモジュール


ブラウザ（Web Worker）と Deno で動かすために、ライブラリを `wasm32-unknown-unknown` で `shem.wasm` にビルドする（[ADR 0018](adr/0018-wasm-module-for-the-browser.md)）。

- import は `shem.stop` だけである（[ADR 0152](adr/0152-stop-a-running-separation-from-the-host.md)）。引数のない関数で、0 でない数を返すと、走っている校正の計算を止める。止めないホストは `{ shem: { stop: () => 0 } }` を渡す。エクスポートは下の関数と `memory` だけである。ビルドには `rust-toolchain.toml` の版の stable の Rust を使う（古い nightly のリンカーは、ほかに二つのグローバルをエクスポートする）。
- 関数は C の ABI で、引数と戻り値は 32 ビットの整数（線形メモリの中のポインタ、長さ、番号）である。

| 関数 | 引数 | 戻り値 | 意味 |
|---|---|---|---|
| `shem_alloc` | `len` | ポインタ、確保できなければ 0 | `len` バイトの入力の場所を確保して、0 で埋める |
| `shem_free` | `ptr` | なし | `shem_alloc` の場所を解放する |
| `shem_open` | `ptr`、`len`、`dpi` | 文書の番号（1 以上）、失敗なら 0 | 入力の最初の `len` バイトを PDF として読み、ページの木と内容を読む |
| `shem_open_with_password` | `ptr`、`len`、`dpi`、`password_ptr`、`password_len` | `shem_open` と同じ | `password_ptr` の入力の最初の `password_len` バイトを UTF-8 のパスワードとして、暗号化した PDF を開く。`shem_open` は空のパスワードと同じである（[ADR 0063](adr/0063-read-encrypted-pdf-with-passwords.md)） |
| `shem_open_book` | `ptr`、`len`、`dpi` | 文書の番号（1 以上）、失敗なら 0 | 製本用の仕上がり範囲で開く（[ADR 0111](adr/0111-preview-book-spine-and-gutter.md)） |
| `shem_book_page_geometry` | `doc`、`page` | 成功なら 1、失敗なら 0 | 製本用に開いた文書の0始まりのページの座標情報を用意する |
| `shem_book_geometry_ptr`、`shem_book_geometry_len` | `doc` | UTF-8 JSON のポインタとバイト長 | 最後に用意した製本用の座標情報を返す |
| `shem_page_count` | `doc` | ページの数、文書がなければ 0 | |
| `shem_render` | `doc`、`page` | 成功なら 1、失敗なら 0 | 0 から数えたページを描き、文書の画像にする |
| `shem_image_ptr`、`shem_image_width`、`shem_image_height` | `doc` | 最後に描いた画像の RGBA の先頭のポインタ、幅、高さ | 文書がなければ 0 |
| `shem_proof_approx_prepare` | `doc` | 成功なら 1、失敗なら 0 | 分版済みページからプレビュー用の色変換と補正値を用意する |
| `shem_proof_approx_ptr`、`shem_proof_approx_len` | `doc` | プレビュー用の表のポインタとバイト長 | リトルエンディアンの Q32.32。黒点、媒体白点、D50、表示行列二つと順方向 LUT に続けて、16 ビットの逆方向 LUT、Q32.32 の特色ごとの 257 点の減衰係数を行順に置く |
| `shem_proof_plane_ptr` | `doc`、`plane` | 16 ビット標本のポインタ、無ければ 0 | 版の番号は 0 始まり |
| `shem_proof_prepare` | `doc`、`page`、`profile_ptr`、`len` | 成功なら 1、失敗なら 0 | 0 始まりのページを分版する。プロファイルを渡さないときはポインタと長さを 0 にする |
| `shem_proof_manifest_ptr`、`shem_proof_manifest_len` | `doc` | UTF-8 JSON のポインタとバイト長 | 幅と高さ、ページ、dpi、PDF と ICC の SHA-256 と、版名のバイト列の小文字十六進表記 |
| `shem_proof_render` | `doc`、`ptr`、`len`、`flags`、`space` | 確定画像の世代、失敗なら 0 | 表示する版は入力の 0 か 1 のバイト、設定のビットは紙白が 1、黒インキが 2。色空間は sRGB が 0、Display P3 が 1 |
| `shem_proof_encode` | `doc`、`generation` | 成功なら 1、失敗なら 0 | 現在の世代を PNG にする |
| `shem_proof_bytes_ptr`、`shem_proof_bytes_len` | `doc`、`generation`、`png` | 画像のポインタとバイト長 | `png` が 0 なら RGBA、1 なら PNG。画像が無ければ 0 |
| `shem_close` | `doc` | なし | 文書と画像を解放する |
| `shem_error_ptr`、`shem_error_len` | なし | 最後のエラーの文の先頭のポインタと、バイト数 | UTF-8 |

- 入力は、`shem_alloc` の返したポインタで探す。確保していないポインタか、確保した長さを超える長さなら、`shem_open` は失敗する。パスワードの入力も同じで、UTF-8 でなければ `shem_open_with_password` は `the password is not UTF-8` で失敗する。`shem_open` は入力を写して持つので、開いた後に `shem_free` してよい。
- `shem_alloc` は、`len` バイトを確保できなければトラップせずに 0 を返し、エラーの文を `cannot allocate <len> bytes` にする。確保した場所のポインタは 0 にならない（[ADR 0021](adr/0021-limits-on-hostile-input.md)）。
- 画像の RGBA は、描いた RGB に不透明度 255 を足したもので、行は上から、画素は左からの順に並ぶ。画像は、同じ文書の次の `shem_render` か `shem_close` まで有効である。
- `shem_render` は、描くページだけを検査して描く。`shem render` のように、すべてのページを先に検査することはしない。フォントは、文書ごとにページの間で使い回す。
- 失敗した関数は 0 を返し、エラーの文は次の失敗まで読める。文は、`shem render` が標準エラーに書く文の `shem: <パス>: ` の後と同じである。番号の違う文書（`no such document: N`）、範囲の外のページ（`page N does not exist: the document has M pages`）、1 以上 1200 以下でない DPI（`dpi must be an integer from 1 to 1200: N`）、確保していない入力（`no such input: P`）、長すぎる長さ（`length L is more than the input of N bytes`）も同じく失敗にする。
- `shem_proof_prepare`、`shem_proof_approx_prepare`、`shem_proof_render`（`shem_proof_render_paper_xyz` を含む）は、計算の間に `shem.stop` を何度も呼ぶ。0 でない数が返ると、0 を返し、エラーの文を `stopped by the host` にする。文書と、最後に分版したページと、最後に確定した画像は残り、同じ文書で続けて分版できる。一度頼まれた中断は、走っている関数が戻るまで取り消せない。ほかの関数は `shem.stop` を呼ばない。CLI とネイティブのライブラリに中断はない（[ADR 0152](adr/0152-stop-a-running-separation-from-the-host.md)）。
- パニックはトラップ（`WebAssembly.RuntimeError`）になり、エラーとしては返せない。トラップしたインスタンスは捨てて、読み込みなおす。壊れた PDF 5,000 個でパニックしないことを、ネイティブのテストで確かめる。
- 描く画素は、ネイティブの shem と同じである。CI の `wasm` のジョブは、Deno で `shem.wasm` を読み込み、kanikosen を 144 DPI で描いた 129 ページ（どれも 726 × 1032）の RGB が、ネイティブの PPM の画素とバイト単位で一致することを確かめる。

[Canvas アダプター](../wasm/proof.ts) は、操作中は WebGL2 の整数テクスチャから版別の画素と順方向 LUT を読み、シェーダーで概算する。
K ごとに分かれたテクスチャから、一つの区間を描くたびに隣接する二つの K の格子を参照する。
逆方向 LUT は4 成分の 16 ビット整数の 3D テクスチャに置き、テクスチャの横、縦、奥行きが PCS の Z、Y、X に対応する。
操作を確定すると、同じ世代を Rust が元の ICC の格子で評価し、確定した RGBA を無補間で描画バッファに送る。
描画バッファが指定の表示色空間を使えない場合か、WebGL2 のコンテキストを失った場合はエラーを返す。
PNG は最後に描いた確定世代から作る。別の世代が指定された場合は失敗する。

### ブラウザの製本プレビュー

[製本用 PDF アダプター](../wasm/book-pdf.ts) の `openBookPreviewPdf(wasm, pdf, dpi, proof?, options?)` は本文または展開表紙の PDF を製本プレビュー専用のハンドルで開く（[ADR 0111](adr/0111-preview-book-spine-and-gutter.md)）。`options.profile` を `true` にすると、`profile()` からページ描画ごとの `shemRenderMs`、`rgbaTransferMs`、`webgl2PrepareMs` を取得できる（[ADR 0131](adr/0131-builtin-phase-and-alloc-profiler.md)）。
`shem_open_book` で開いたハンドルの通常描画とソフトプルーフは、ネイティブの `trim` と同じ矩形を使う（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
`shem_book_page_geometry(doc, page)` は0始まりのページ番号で座標情報を準備し、成功時に1を返す。
`shem_book_geometry_ptr(doc)` と `shem_book_geometry_len(doc)` はその JSON を指す。
座標情報は [ADR 0088](adr/0088-page-coordinate-map.md) の実描画行列と採用したボックス名を含む。Wasm 上では矩形と `UserUnit` の値も行列と同じ Q32.32 の十進整数文字列とする。

[製本ビュー](../wasm/book-view.ts) の `mountBookPreview(host, settings)` は、閉じた本、開いた本、展開表紙、平面の見開きを表示する。`settings.profile` を `true` にすると、`profile()` から `draw` ごとの `domDrawMs` を取得できる（[ADR 0131](adr/0131-builtin-phase-and-alloc-profiler.md)）。
本文の葉数はページ数を2で割って切り上げ、本文の厚みは紙1枚の厚みと葉数の積とする。
奇数ページの最後にはプレビュー用の白面を表示する。
指定された背幅は表紙に適用し、本文の厚みは別に表示する。
表紙の絵柄は原寸比で配置し、期待寸法との差を表示する。

綴じ方向に従って表1・表4と見開きの左右を決める。
開いた表示では背を軸に二面を回し、平面表示では各ページの内側に指定したノド側の帯を重ねる。
紙白指定に対応した Wasm では、ソフトプルーフで用紙設定に従ってページを描く。
呼び出し側はソフトプルーフの描画処理を渡して差し替えられる。
ソフトプルーフを表示できない場合は、同じ仕上がり範囲を通常描画する。

## 読む PDF の部分集合


v0.1 は、今の Golem の Writer が書く PDF の部分集合を読む（[ADR 0002](adr/0002-pdf-subset-and-out-of-scope-input.md)）。
既定では範囲の外の入力と壊れた入力をエラーにする。互換セクション内の未知の演算子と、注釈を描くために読み込む `Annots` の項目には、後述の規則に従って読み飛ばすものがある。
エラーは `page <番号>`、`object <番号>`、`offset <バイトの位置>` のうちわかるものと内容を、`page 3: offset 120: unsupported operator d0` の形で示す。

### ファイルの構造

- 先頭は `%PDF-` で始まる。末尾の 1024 バイトにある `startxref` から、古典的な xref の表か xref ストリームを読む。混在形式では同じ更新の表を先に使い、その表にない項目を `XRefStm` のストリームで補う（[ADR 0036](adr/0036-read-pdf-cross-reference-streams-and-updates.md)）。
- PDF の有効な版は、ヘッダーの版番号とカタログの `Version` の大きいほうとする。カタログに指定がなければ、ヘッダーの版を使う。版の各成分は符号なし 16 ビット整数で、不正な版番号はエラーにする。`Document::version()` はこの版を整数の組で返す（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
- `Prev` で増分更新を新しい順にたどる。各番号は最も新しい項目で解決し、表にない番号、空き番号、世代の異なる参照は `null` とする。型 2 の参照は、`ObjStm` の番号と索引を照合して解決する。循環はエラーにする（[ADR 0036](adr/0036-read-pdf-cross-reference-streams-and-updates.md)）。trailer の `Encrypt` は、[暗号化](#暗号化)の節の決まりで読む（[ADR 0063](adr/0063-read-encrypted-pdf-with-passwords.md)）。文書を読む時点で見つかる参照位置の不整合は、エラーにせず、[相互参照の表の再構築](#相互参照の表の再構築)で表を作りなおす。描画の途中で見つかる参照位置の不整合はエラーにする（[ADR 0062](adr/0062-reconstruct-broken-cross-reference-tables.md)）。
- オブジェクトは使うときに読む。ストリームの `Length` は直接の整数か、整数への間接参照とする。

#### 相互参照の表の再構築

文書を読む時点（`Document::parse`）で次のどれかに当たれば、ファイルを走査して相互参照の表を作りなおす（[ADR 0062](adr/0062-reconstruct-broken-cross-reference-tables.md)）。正しい PDF では、ファイルを走査しない。

- `startxref` が無いか、その値が読めない。
- `startxref` か `Prev` の位置が、`xref` の表も xref ストリーム（`<番号> <世代> obj` の後の `/Type /XRef` の辞書と `stream`）も指さない。
- trailer に `Root` が無い。
- 型 1 の項目の位置が、その項目の番号と世代の `<番号> <世代> obj` のトークンの並びを指さない。各項目の位置のトークンを三つだけ読む。

これらのほかの誤り（表の行の形の誤り、`XRefStm` の位置の誤り、循環など）は、今のとおりエラーにする。

- ファイルの先頭から末尾まで一度だけ走査し、トークンの頭にある `<番号> <世代> obj` をオブジェクトの位置として集める。文字列とストリームの中身は字句の解析で読み飛ばす。ストリームの長さは、`Length` が直接の整数でファイルの中に収まればそれを使い、そうでなければ次の `endstream` までとする。走査の中では参照を引かない。
- 同じ番号が二つ以上あれば、位置がファイルの後ろにあるものを使う。
- 走査で集めた `/Type /ObjStm` のストリームを伸長し、中のオブジェクトを型 2 の項目にする。型 2 の項目の位置は、その ObjStm の位置とみなして、上の規則に入れる。伸長が上限を超えるか壊れている ObjStm、復号できない ObjStm（AES の詰め物が壊れているなど）は、その ObjStm だけを飛ばす。
- trailer の決め方と鍵を開く時点は、`Root` を持つ trailer が走査で見つかるかどうかで、次の二つの道に分かれる（[ADR 0079](adr/0079-decrypt-object-streams-in-rebuilt-tables.md)）。どちらの道でも、ファイルの走査は一度だけである。
  - `trailer` の辞書と `/Type /XRef` のストリームの辞書のうち、ファイルの後ろから探して最初に `Root` を持つものを trailer とする。その trailer が `Encrypt` を持てば、ObjStm を伸長する前に、走査で集めた型 1 の項目だけの表で鍵を開き、ObjStm を復号してから伸長する。`Encrypt` と `ID` の参照先が ObjStm の中にしか無ければ、表にない番号として `null` に解くので、`Encrypt` は `Encrypt is not a dictionary` のエラーに、`ID` は空のバイト列になる。パスワードの誤りは、ObjStm を伸長する前に[暗号化](#暗号化)のエラーにする。
  - `Root` を持つ trailer が無ければ、ObjStm を復号せずに伸長した後に、`/Type /Catalog` の辞書を持つ、位置が最も後ろのオブジェクトを `Root` とする。それも無ければ `no catalog in a rebuilt cross-reference table` のエラーにする。この道では `Encrypt` の手がかりが無いので、鍵を開かず、暗号化していない文書として読む。
- 走査で集めた項目と ObjStm の中の項目は、合わせて 2^22 個までとし、超えると `more than 4194304 xref entries` のエラーにする。
- 再構築した文書は、警告 `rebuilt the cross-reference table` を持つ。`Document::warnings()` は文書を読む時点の警告を返す。CLI は[コマンド](#コマンド)の形で書き、wasm は警告を返さない。描いた画像のバイト列は、警告の有無によらない。
- バイト列のフィルタは `ASCIIHexDecode`、`ASCII85Decode`、`RunLengthDecode`、`LZWDecode`、`FlateDecode` を扱う。フィルタの配列は先頭から適用し、`DecodeParms` の辞書を該当する段に渡す。LZW の `EarlyChange` と、Flate および LZW の TIFF・PNG 予測子を扱う。Flate の Adler-32 の不一致、外部ストリーム、壊れたデータや未対応の引数はエラーにする（[ADR 0035](adr/0035-decode-pdf-filter-chains.md)）。
- `CCITTFaxDecode` も、フィルタの配列のどの段にも置ける。`DecodeParms` の `K` が負なら T.6（G4）、0 なら T.4 の一次元の符号（MH）、正なら T.4 の二次元の符号（MR）として読む。読む項目は `K`（既定 0）、`Columns`（既定 1728、1 以上 2^16 以下）、`Rows`（既定 0、0 以上）、`EndOfLine`（既定 false）、`EncodedByteAlign`（既定 false）、`EndOfBlock`（既定 true）、`BlackIs1`（既定 false）、`DamagedRowsBeforeError`（既定 0、0 以上）で、`null` は既定の値とする。範囲の外の値、型の違う値、ほかの項目は `unsupported DecodeParms <キー> of CCITTFaxDecode` のエラーにする（[ADR 0069](adr/0069-ccittfax-decoder.md)）。
- `CCITTFaxDecode` の出力は、一行を `ceil(Columns / 8)` バイトとし、行の端の余りのビットを白にする。`BlackIs1` が false なら 0 が黒、true なら 1 が黒である。ストリームの辞書に `Height` があるとき（画像）は、出力を `Height` 行とし、データから読む行を、`Rows` が正なら `Rows` と `Height` の小さいほう、0 なら `Height` までとする。`Height` がなければ、`Rows` が正なら `Rows` 行を、0 ならデータの終わりまでの行を出す。データの終わり、EOFB、RTC（続けて二つの EOL）で読むのをやめ、足りない行は白で埋める。`EndOfBlock` が false でも、EOFB と RTC では止まる（[ADR 0069](adr/0069-ccittfax-decoder.md)）。
- `EndOfLine` が true で `K` が 0 以上のとき、`CCITTFaxDecode` の壊れた行は、次の EOL まで読み飛ばして前の行（一行目なら白の行）の写しにする。写した行の数の合計が `DamagedRowsBeforeError` を超えるか、この条件に当たらない壊れた行は、`corrupt CCITT data at row <行>` のエラーにする。行の番号は 1 から数える。T.4 の非圧縮のモードは `unsupported CCITT uncompressed mode` のエラーにする（[ADR 0069](adr/0069-ccittfax-decoder.md)）。
- `CCITTFaxDecode` の出力のバイト数も、ほかの段と同じ伸長の上限に数える。行の数が先に決まるときは確保の前に、決まらないときは一行ごとに上限と比べ、超えれば `decoded data larger than <上限> bytes` のエラーにする（[ADR 0021](adr/0021-limits-on-hostile-input.md)、[ADR 0069](adr/0069-ccittfax-decoder.md)）。
- ページの木をたどり、`Resources`、`MediaBox`、`CropBox`、`Rotate` を継承する。木の循環はエラーにする。`Contents` の配列は、ストリームの間に空白を一つ挟んでつなぐ。`Annots` の扱いは[注釈](#注釈)で定める。
- `Rotate` は 90 の整数倍を時計回りの角度として 0、90、180、270 に正規化し、省略時は 0 とする。`UserUnit` はページ自身の正の数とし、省略時は 1 とする（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
- `crop` で `CropBox` がなければ `MediaBox` を使う。`bleed`、`trim`、`art` はそれぞれページ自身の `BleedBox`、`TrimBox`、`ArtBox` を使い、省略時は `crop` と同じ範囲を使う。選択した矩形を `MediaBox` と交差させ、面積が 0 ならエラーにする。選択と既定値を求めるために読んだ矩形だけを検査する（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。

### 暗号化

trailer に `Encrypt` を持つ PDF は、標準のセキュリティハンドラーで復号して読む（[ADR 0063](adr/0063-read-encrypted-pdf-with-passwords.md)）。

- `Filter` が `Standard` で、`V` と `R` の組が 1 か 2 と 2 か 3（RC4、鍵は 40〜128 ビット）、4 と 4（暗号フィルタの `V2` の RC4 と `AESV2` の AES-128）、5 と 5 か 6（`AESV3` の AES-256）のものを読む。`Standard` 以外のハンドラーは `unsupported Encrypt Filter <名前>`、知らない `V` は `unsupported Encrypt V <値>`、`V` に合わない `R` は `unsupported Encrypt R <値>` のエラーにする。
- `V` 4 と 5 の暗号フィルタは、`StmF`、`StrF`、`EFF` の名前で `CF` から引く。`Identity` と `CFM` の `None` は暗号化なしとする。フィルタの先頭の `Crypt` は、`DecodeParms` の `Name`（既定は `Identity`）の暗号フィルタでそのストリームを復号し、展開では何もしない。
- 文字列とストリームを、オブジェクトの番号と世代から求めた鍵で、読むときに復号する。xref ストリームと、`Encrypt` の辞書の中の文字列は復号しない。オブジェクトストリームの中のオブジェクトは、オブジェクトストリームを復号した後に読み、個別に復号しない。`EncryptMetadata` が `false` なら、`/Type /Metadata` のストリームを復号しない。
- AES は CBC で、先頭の 16 バイトを初期化ベクトルとし、末尾の PKCS#5 の詰め物を除く。長さが 16 の倍数でないか、詰め物が壊れていれば、`malformed AES padding in object <番号>` のエラーにする。空のデータは空とする。
- パスワードが空なら、空の利用者のパスワードだけを試し、開けなければ `a password is required` のエラーにする。空でないパスワードは、利用者のパスワードとして、次に所有者のパスワードとして試し、どちらでもなければ `wrong password` のエラーにする。どれも、画像を書く前のエラーである。
- `R` 2〜4 のパスワードは、すべての文字を PDFDocEncoding に直せればそのバイト列を、直せなければ UTF-8 のバイト列を使う。先頭の 32 バイトを使い、足りなければ規格の詰め物で埋める。`R` 5 と 6 は、UTF-8 のバイト列の先頭の 127 バイトを使い、SASLprep による正規化はしない。
- 権限の `P` は鍵を求めるのに使い、描くかどうかには使わない。印刷を禁じた PDF も描く。
- MD5、RC4、AES-128、AES-256、SHA-256、SHA-384、SHA-512 は、依存を足さずにクレートの中に書き、整数の演算だけを使う。

### ページの内容の演算子

解釈する演算子は `q Q cm w J j M d i gs ri m l c v y h re f F f* S s B B* b b* n W W* g G rg RG k K cs CS sc SC scn SCN BT ET Tf Tz Tc Tw TL Ts Tm Td TD T* Tr Tj TJ ' " Do BI ID EI sh BMC BDC EMC MP DP BX EX` である。`BI`、`ID`、`EI` は[インライン画像](#インライン画像)の規則で読む（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。
その他の演算子は `unsupported operator <演算子>` のエラーにする。`BX` と `EX` に囲まれた未知の演算子の扱いは後述する。
`d0` と `d1` は、Type3 のフォントのグリフの手続きの最初の演算子としてだけ解釈し、ページと Form の内容では `unsupported operator d0` のようにエラーにする（[Type3 フォント](#type3-フォント)、[ADR 0075](adr/0075-type3-fonts.md)）。
`J`、`d`、`l`、`S` は、Golem が角丸の囲みの枠を線で描くために読む（[ADR 0025](adr/0025-strokes-of-paths-with-round-caps-and-dashes.md)）。
`j`、`M`、`2 J`、`f*`、`B`、`B*`、`n`、`W`、`W*`、`CS`、`sc`、`SC` は、Golem の図版の Form が書くために読む（[ADR 0027](adr/0027-images-and-figures.md)）。

- 被演算子の数と型が合わなければ `wrong operands of <演算子>` のエラーにする。`w` の負の値もエラーにする。`Tr` は 0〜7 の整数を認める。範囲外の整数は `unsupported Tr <値>` のエラーにする（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
- `J` は整数 1 で、0（butt）、1（round）、2（square）を認め、ほかの整数は `malformed J <値>` のエラーにする。
- `j` は整数 1 で、0（miter）、1（round）、2（bevel）を認め、ほかの整数は `malformed j <値>` のエラーにする。`M` は数 1 で、1 未満は `malformed M` のエラーにする。初期値は `0 j` と `10 M` である。
- `d` は配列 1 と数 1 で、配列の要素は 0 以上の数、位相は 0 以上の数とする。負の数と数でない要素は `wrong operands of d`、空でない配列の要素がすべて 0 なら `malformed d` のエラーにする。空の配列は実線を表す。
- `sc` と `SC` は 1 個から 4 個の数を、`scn` と `SCN` は 1 個から 32 個の数を取る（[ADR 0065](adr/0065-color-spaces-and-pdf-functions.md)）。`scn` と `SCN` は、最後の被演算子にパターンの名前も取り、その前に 0 個から 32 個の数を置ける（[ADR 0072](adr/0072-shadings-and-patterns.md)）。`CS` は名前 1 を取る。
- `q/Q`、`BT/ET`、`BMC/EMC` または `BDC/EMC`、`BX/EX` は、最後に開いた対を先に閉じる。
  実効バージョンが PDF 1.6 または PDF 1.7 の文書では、グラフィックス状態の `q/Q` とマーク付き区間だけが互いに交差できる。
  どちらの区間も同じ種類で最後に開いた対を閉じ、テキストや互換セクションをまたぐ交差はエラーにする。
  実効バージョンはヘッダーとカタログから求める。
  バージョンを持たない単独の内容ストリームの解析では、すべての対を入れ子にする（[ADR 0095](adr/0095-read-legacy-crossed-marked-content.md)）。
- マークの属性の型を検査し、マーク付き区間と `MP` および `DP` の点は画素を変えない。ただし、タグが `OC` で属性が名前の `BDC` の区間は、[オプショナルコンテンツ](#オプショナルコンテンツ)として、見えなければ塗らない（[ADR 0074](adr/0074-optional-content.md)）。開いた `BX` の内側では未知の演算子だけを被演算子ごと捨てる。既知の未対応演算子と壊れた入力はエラーにする（[ADR 0037](adr/0037-read-marked-content-and-compatibility-sections.md)）。
- テキストオブジェクトの中では `cm Do sh BT` とパスの演算子を、パスの途中では `m l c v y h re W W*` とパスを終える演算子 `f F f* S s B B* b b* n` 以外を、エラーにする。`l`、`c`、`v`、`y`、`h`、`W`、`W*` は現在点を要る。`i` は `w` と同じ場所に置ける（[ADR 0038](adr/0038-draw-pdf-path-aliases-and-device-colors.md)）。
- テキストオブジェクトの中の `q` と `Q` は、有効な版が PDF 2.0 以降のときに使える。両方のテキスト行列をグラフィックス状態とともに保存し、同じテキストオブジェクトの中で復元する（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
- `W` と `W*` の直後には、パスを終える演算子だけを置ける。ほかの演算子は `<演算子> after W` のエラーにする。
- `Tf`、`Do` の名前は `Resources` の `Font`、`XObject` から引く。`cs` と `CS` は組み込みのデバイス色空間か、`ColorSpace` の資源名を取る。
- `sh` は名前を一つ取り、ページまたは Form の `Resources` の `Shading` から引く（[ADR 0033](adr/0033-draw-golem-gradient-shadings.md)）。

### グラフィックス状態の辞書

`gs` は名前を一つ取り、ページまたは Form の `Resources` の `ExtGState` から辞書を引いて、その項目を今のグラフィックス状態に設定する。
`ri` は名前を一つ取り、レンダリングインテントを設定する。
どちらも `w` と同じ場所に置け、設定した値は `q` と `Q` で保存と復元する（[ADR 0064](adr/0064-graphics-state-dictionaries-and-device-parameters.md)）。

- 資源に無い名前の `gs` は `no ExtGState <名前>` のエラーにする。
- 辞書の項目は、書かれた順によらず、次の規則で設定する。`LW`、`LC`、`LJ`、`ML`、`FL`、`RI` は、それぞれ `w`、`J`、`j`、`M`、`i`、`ri` と同じに、`D` の `[配列 位相]` は `d` と同じに扱う。`Font` の `[フォントの辞書への間接参照 大きさ]` は、名前ではなく参照でフォントを引き、`Tf` と同じに扱う。値の型と範囲の誤りは、対応する演算子と同じエラーにする。
- `SM`、`SA`、`OP`、`op`、`OPM`、`BG`、`BG2`、`UCR`、`UCR2`、`TR`、`TR2`、`HT`、`HTO` は、印刷の装置に依存する項目である。出力は 8 ビットの RGB の連続階調で色分解をしないので、型だけを検査し、画素を変えない。型の誤りは `malformed ExtGState <項目>` のエラーにする。`UseBlackPtComp` は名前の `ON`、`OFF`、`Default` を認め、ほかの値は同じ形のエラーにする。`ON` は ICC のプロファイルの色に黒点の補正をかけ、`OFF` と `Default` はかけない（[ADR 0066](adr/0066-icc-color-management-and-rendering-intents.md)、[ICC のプロファイル](#icc-のプロファイル)）。
- 透明の項目の `CA`、`ca`、`BM`、`SMask`、`AIS`、`TK` は、[透明](#透明)の規則で読む（[ADR 0073](adr/0073-transparency-groups-soft-masks-and-blend-modes.md)）。既定値は、`CA` と `ca` が 1、`BM` が `Normal`、`SMask` が `None`、`AIS` が `false`、`TK` が `true` である。`CA` と `ca` は数を 0 から 1 に切り詰める。`BM` は名前か名前の配列とし、配列なら知っている最初の名前を使い、知らない名前と、知っている名前を持たない配列は `Normal` とする。`SMask` は名前の `None` か辞書、`AIS` と `TK` は真偽値とする。これらの型の誤りは `malformed ExtGState <項目>` のエラーにする。
- `Type` と、ほかの知らない項目は読み飛ばす。
- レンダリングインテントは、`AbsoluteColorimetric`、`RelativeColorimetric`、`Saturation`、`Perceptual` を読み、知らない名前を `RelativeColorimetric` として扱う。初期値は `RelativeColorimetric` である。インテントは ICC のプロファイルの色だけを変え、ほかの色空間の色を変えない（[ADR 0066](adr/0066-icc-color-management-and-rendering-intents.md)、[ICC のプロファイル](#icc-のプロファイル)）。

### 入れ子、フォントの解釈、伸長の上限

小さな入力でスタック、時間、メモリを使い尽くす入力は、次の上限を超えたところで止める（[ADR 0021](adr/0021-limits-on-hostile-input.md)）。
上限を超える入力は範囲の外として扱い、描く前の検査でエラーにする。

- 配列と辞書の入れ子は 64 段までとする。trailer、オブジェクトの本体、内容のストリームの被演算子のどれも同じで、65 段目を開く `[` か `<<` の位置で `arrays and dictionaries nested deeper than 64` のエラーにする。
- ページの木は、根の `Pages` を 1 段目として 64 段までとする。65 段目のノードのオブジェクトの番号で `page tree nested deeper than 64` のエラーにする。循環の検査はそのまま行う。
- CFF の一つのグリフの解釈は、本体とサブルーチンの数と演算子を一つずつ数えて 65,536 段までとし、超えれば `charstring longer than 65536 steps` のエラーにする。呼び出しの深さ（10）と引数のスタック（48）の上限は変わらない。
- TrueType の一つのアウトラインが読むグリフは、自身と部品を合わせて 256 個までとし、超えれば `composite glyph of more than 256 glyphs` のエラーにする。入れ子の深さ（8）の上限は変わらない。
- 内容やフォントなどのストリームの各復号段は 2^26 バイト（64 MiB）までとする。画像の最終段には期待する標本のバイト数を、中間段にはその数と 2^26 バイトの大きいほうを使う。予測子は、元の標本列に戻した大きさを上限と照合する。`Contents` の配列は、ストリームごとに上限を当てる（[ADR 0035](adr/0035-decode-pdf-filter-chains.md)）。
- 一つのページで置く Form は、入れ子の中のものも数えて 4,096 回までとし、超えれば `more than 4096 forms in a page` のエラーにする。一つのページで解釈する Form の内容は合計 2^26 バイトまでとし、超えれば `form contents larger than 67108864 bytes in a page` のエラーにする（[ADR 0030](adr/0030-limits-on-forms-clips-and-jpeg-scans.md)）。
- `q` の入れ子は、ページと Form を通して（Form の `Do` の `q` を含めて）64 段までとし、超えれば `q nested deeper than 64` のエラーにする。同時に残る切り抜きは 16 個までとし、超えれば `clips nested deeper than 16` のエラーにする。`W`、`W*`、Form の `BBox`、ページボックスの初期クリップ、`ET` で適用した文字のクリップを含み、覆いを作らない検査でも数える（[ADR 0030](adr/0030-limits-on-forms-clips-and-jpeg-scans.md)、[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)、[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
- 一つの JPEG の走査は 256 個までとし、超えれば `JPEG with more than 256 scans` のエラーにする（[ADR 0030](adr/0030-limits-on-forms-clips-and-jpeg-scans.md)）。
- Form の入れ子は、ページを 0 段目として 8 段までとし、9 段目の Form で `forms nested deeper than 8` のエラーにする（[ADR 0027](adr/0027-images-and-figures.md)）。Type3 のグリフの手続きの中で Type3 のフォントを使う入れ子は 8 段までとし、9 段目のグリフで `Type3 fonts nested too deeply` のエラーにする（[ADR 0075](adr/0075-type3-fonts.md)）。一つの画像の標本は `Width × Height × 成分の数` が 2^26 までとし、超えれば標本を読む前に `image larger than 67108864 samples` のエラーにする。画像の標本の伸長は、標本の大きさで打ち切る。
- 一つの文書で読む xref の項目は、すべての節を合計して 2^22（4,194,304）個までとする。
  古典的な xref の表、xref ストリーム、混在形式の `XRefStm` のストリーム、`Prev` をたどった先の節を合計に含める。
  項目を表に入れる前に数え、超えれば `more than 4194304 xref entries` のエラーにする（[ADR 0057](adr/0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)）。

## 描画

パスを画素にするまでの計算は、整数と固定小数点だけで行う（[ADR 0003](adr/0003-paths-fill-stroke-and-antialiasing.md)）。

- 装置の空間は左上を原点とし、x を右、y を下に向ける。選択した描画範囲を `[llx lly urx ury]` とすると、回転 0 度の初期 CTM は `[s 0 0 −s −s·llx s·ury]`（`s = UserUnit × dpi / 72`）となる。ほかの角度では同じ範囲を時計回りに回して装置の原点に合わせる。`cm` は `CTM ← M × CTM` とする。
- ページ画像の寸法は、描画範囲の各辺に `UserUnit` を掛けて Q32.32 に丸め、さらに `dpi / 72` を掛けて切り上げる。90 度と 270 度では幅と高さを入れ替える。桁があふれるか、面積が 0 になるか、画素の数が 2^28 を超えればエラーにする。範囲が `MediaBox` より狭いときは初期クリップにも使い、同時に残る切り抜きの上限に含める（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
- パスの点は、作るときに CTM で装置の空間に写し、画素の 1/256 の整数に丸める。`l` は現在の点から線分を加え、`re` は `m`、三つの `l`、`h` と同じとする。
- `v` は第一制御点を現在点とし、`y` は第二制御点を終点として `c` と同じ曲線を作る。`s`、`b`、`b*` はサブパスを閉じてから描く。`F` は `f` と同じ塗りを行う（[ADR 0038](adr/0038-draw-pdf-path-aliases-and-device-colors.md)）。
- ページと Form のパスで、`i` は 0〜100 画素の平坦度を設定する。0 は既定の 1/16 画素に戻し、正の値は既定値との小さいほうを使う。設定は `q` と `Q` で保存と復元する（[ADR 0038](adr/0038-draw-pdf-path-aliases-and-device-colors.md)）。
- 3 次のベジエ曲線は、制御点の二階差分の大きいほうが 1/16 画素以下になるまで中点で二分し、線分の列にする。深さは 16 までとする。
- 塗りは `f` と `B` で nonzero の規則、`f*` と `B*` で偶奇の規則とする（[ADR 0027](adr/0027-images-and-figures.md)）。覆いは ftgrays と同じく、セルごとの cover と area を整数で積み、行ごとに左から累積して求め、`(v × 255 + ONE/2) / ONE` で 0 から 255 の不透明度にする。製版では、覆いの代わりに[製版で塗る画素](#製版で塗る画素)の規則を使う。
- ページは白で始まる。塗る色 `c` は、不透明度 `a` で画素 `p` に `(c × a + p × (255 − a) + 127) / 255` として合成する。塗りの演算子ごとに、パス全体の覆いを求めてから一度だけ合成する。
- `B` と `B*` は、パスを塗ってから線として描く。`n` は何も描かずにパスを空にする（[ADR 0027](adr/0027-images-and-figures.md)）。
- 線は、区間ごとの四角形と継ぎ目の多角形を、向きを正にそろえて nonzero で塗る。線端は `J`（0 butt、1 round、2 square）、角は `j`（0 miter、1 round、2 bevel）で選ぶ（[ADR 0027](adr/0027-images-and-figures.md)）。miter の点は、二つの区間の方向から `half · (N1 + N2) / (1 + cos θ)`（`N1` と `N2` は単位の法線、`θ` は方向の間の角）として求め、方向の成分を 2^28 未満にシフトし、長さを 2^−32 の精度にした整数の計算で丸める。頂点からの距離は、線の幅の半分の 16 倍以内である（[ADR 0023](adr/0023-miter-points-within-the-limit.md)）。線の幅は利用者の空間の値に `sqrt(|det CTM|)` を掛ける。幅 0 は 1 画素とする。
- miter の上限は `M` とする。二つの区間の方向の内積を `dot`、長さの積を `lens` として、`M² · (lens + dot) ≥ 2 · lens` なら miter、そうでなければ bevel とする。`M` の 2 乗は Q32.32 の値の 2 乗（2^64 倍した整数）のまま、256 ビットの積で厳密に比べる。`M` が 10 なら `100 · dot + 98 · lens ≥ 0` と同じである（[ADR 0027](adr/0027-images-and-figures.md)）。
- `1 j` の継ぎ目は、頂点を中心とする半径 `half` の円板とする。向きが逆になる頂点にも円板を置く。`2 J` の線端は、開いた部分パスと破線の両端を、区間の向きに `half` だけ延ばした butt の線端とする。延ばす量は、法線と同じ丸めで求める。長さ 0 の破線は `2 J` でも描かない。
- `S` は、現在のパスを線の色（`K`、`SC`）で線として描き、パスを空にする（[ADR 0025](adr/0025-strokes-of-paths-with-round-caps-and-dashes.md)）。`h` で閉じた部分パスは閉じたまま、閉じていない部分パスは開いたまま描く。`J`、`j`、`M`、`d` の値はグラフィックスの状態に入り、`q` と `Q` で保存と復元をする。初期値は `0 J`、`0 j`、`10 M`、`[] 0 d` である。文字の線にも同じ線の設定を使う（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
- `1 J` の線は、開いた部分パスと破線の一つ一つの両端に、端点を中心とする半径 `half` の円板を加える。円板は、原点を中心とし、制御点の距離を `k = div_round(half · 36195, 65536)` とする第一象限の四分円の 3 次のベジエ曲線を、曲線と同じ平坦化で線分の列にし、軸で反転して四つの四分円にした多角形である（[ADR 0026](adr/0026-corrections-to-round-caps-and-dashes.md)）。円板は一つの `S` で一度だけ作り、各端点へ平行移動する。
- 点が一つの閉じた部分パス（`m h`）と、すべての点が同じ部分パスは、`1 J` ならその点に円板を描き、`0 J` なら何も描かない。点が一つの開いた部分パス（`m` だけ）は何も描かない（ISO 32000-1 の 8.5.3.2）。
- 破線は、平坦化した装置の空間の線分の列の上で長さを測って切る。長さは、装置の単位の 2^−16 を単位とする整数で、配列の要素と位相は利用者の空間の値に `sqrt(|det CTM|)` を掛けてこの単位に丸め、線分 (a, b) の長さは `isqrt((dx² + dy²) · 2^32)` とする。奇数の要素の配列は二回つないだものとして扱い、周期は二回つないだ配列の和とする（[ADR 0026](adr/0026-corrections-to-round-caps-and-dashes.md)）。部分パスごとに配列の最初から位相（周期で割った余り）だけ進めた位置で始め、「描く」要素の区間を、区間の中の頂点に継ぎ目、両端に線端を付けた開いた部分パスとして線にする。線分の上の距離 t の点は `a + div_round((b − a) · t, L)` とする。長さ 0 の「描く」要素は `1 J` なら円板になる。ただし、部分パスの終点にちょうど重なる長さ 0 の要素は、開いた部分パスでも閉じた部分パスでも描かない（[ADR 0026](adr/0026-corrections-to-round-caps-and-dashes.md)）。閉じた部分パスの最後の破線と最初の破線は継がない。
- 配列の和（周期）が装置の空間で 1/16 画素（2^20 単位）未満なら、`S` を `dash pattern shorter than 1/16 pixel` のエラーにする。
- `S` のパスの平坦化した点の x と y の絶対値に余白 `16 · half + 16` を足した値が `2^31 − 1` を超えれば、`stroke outside the range of coordinates` のエラーにする。これらのエラーは、画素を描かない検査で見つける。
- ここまでの線の規則は、CTM が角を保つ（`a == d && −b == c` か `−a == d && b == c`）ときのものである。角を保たない CTM での線は、利用者の空間で線の多角形を作り、その点を CTM で装置の空間に写して丸める（[ADR 0027](adr/0027-images-and-figures.md)）。利用者の空間の点は Q32.32 の値（2^−32 単位の整数）で持ち、`half` は線の幅の半分、破線の要素と位相は利用者の空間の値のままとする。線端の円板と継ぎ目は利用者の空間の円で作るので、装置の空間では楕円になる。
- 角を保たない CTM での曲線は、利用者の空間で、制御点の二階差分が `2^60 / S` 以下になるまで中点で二分する。`S` は `isqrt(a² + b² + c² + d²) + 1`（Q32.32 の値の整数の平方根に 1 を足した、拡大率の上界）である。キャンバスの外の平坦化は省かない。破線の周期は、`S` を掛けた値が 1/16 画素未満（`周期 · S < 2^60`）なら `dash pattern shorter than 1/16 pixel` のエラーにする。
- 角を保たない CTM での線は、継ぎ目と法線の計算のために、区間の方向の成分を 2^28 未満にシフトする（[ADR 0028](adr/0028-details-left-open-by-images-and-figures.md)）。利用者の空間の点の絶対値が 2^62 以上なら `stroke outside the range of coordinates` のエラーにする。多角形の点を装置の空間に写した値が `2^31 − 1` を超えても同じエラーにする。ページと Form のパスで幅が 0 の線は、破線の位置を利用者の空間で決め、装置の空間で幅 1 画素に描く（[ADR 0038](adr/0038-draw-pdf-path-aliases-and-device-colors.md)）。これらのエラーも、画素を描かない検査で見つける。
- 線分の交点は、キャンバスの行（y が 0 以上、高さ以下）と列（x が 0 以上、幅以下）の中だけを求める（[ADR 0022](adr/0022-no-work-for-geometry-off-the-canvas.md)）。キャンバスの右と上下のセルは捨て、左のセルは行ごとに列 −1 の一つのセルにまとめて cover だけを足す。
- 曲線の二分は、部分の曲線の四つの制御点がすべてキャンバスの上（y が −m 以下）、下（y が高さ + m 以上）、右（x が幅 + m 以上）、左（x が −m − 1 以下）のどれか一つの領域にあれば、そこで止めて部分の曲線を一本の線分にする。文字の輪郭でも、線を描かないときの余白は 0、線ではページのパスと同じ余白または平坦化の規則を使う（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
- ページのパスの `c` の余白は、`c` を読んだときのグラフィックスの状態で決める（[ADR 0025](adr/0025-strokes-of-paths-with-round-caps-and-dashes.md)）。実線（空の配列）で CTM が角を保てば `16 · half + 16`、破線なら平坦化を省かず、CTM が角を保たなければ 0 とする。`f` の画素は余白によらない。
- 破線を切るとき、両端が同じ一つの外の領域（余白は `16 · half + 16`）にある線分は、多角形を作らず、破線の位置だけを進める。その線分で描いている区間を終え、継ぎ目も線端も作らない。
- 文字の線の座標は、CTM に応じてページの線と同じ範囲を検査する。装置の空間で線にする場合は、アウトラインの制御点にも線の余白を見込む。範囲を超える場合は、描く前に `glyph stroke outside the range of coordinates` を返す（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。

## 切り抜き

切り抜きは、グラフィックスの状態に入れ、`q` と `Q` で保存と復元をする（[ADR 0027](adr/0027-images-and-figures.md)）。
ページボックスで範囲を狭めた場合はその範囲を初期クリップとし、それ以外では初期クリップを持たない（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
`W` と `W*` は、直後のパスを終える演算子（`f`、`f*`、`S`、`B`、`B*`、`n`）がパスを描いた後に、そのパスで切り抜きを狭める。
パスは、塗りと同じ覆い（`W` は nonzero、`W*` は偶奇）で 0 から 255 の値にする。製版では、覆いの代わりに[製版で塗る画素](#製版で塗る画素)の規則を使う。
新しい切り抜きの各画素は、今の切り抜きとの積 `div_round(c × p, 255)` とする。
塗りと線は、覆いに切り抜きの値を `div_round(a × c, 255)` で掛けてから合成する。
文字の塗りと線、画像にも切り抜きを掛ける。
`Tr` 4〜7 で表示したグリフの輪郭は、一つのテキストオブジェクトにつき一つの非ゼロ規則のパスとして `ET` でクリップに適用する。輪郭がなければ既存のクリップを保つ（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
`sh` のグラデーションは、切り抜きの値を不透明度として画素に重ねる（[ADR 0033](adr/0033-draw-golem-gradient-shadings.md)）。
Form の `BBox` は、`Do` の中だけ、切り抜きを狭める（[画像と図版](#画像と図版)）。
切り抜きの値は、それが 0 でない画素の外接矩形の中だけに持ち、外接矩形の外は 0 とする。
0 でない画素がなければ、何も描かない。
切り抜きの作業用の領域は、スレッドの `Workspace` で使い回す（[ADR 0013](adr/0013-fewer-allocations-for-musl-threads.md)）。
`Q` で戻った状態より後に作った切り抜きの領域は、次の切り抜きに使う。
切り抜きの計算は、画素を描かない検査では省く。
同時に残る切り抜きの数は、描画前に検査する。文字のクリップは、一つのテキストオブジェクトにつき平坦化後の点を 2^20 個までとする。超えると `text clip exceeds the outline point limit` のエラーになる（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。

## シェーディング

`sh` は、`ShadingType` 1〜7 のシェーディングを描く（[ADR 0033](adr/0033-draw-golem-gradient-shadings.md)、[ADR 0072](adr/0072-shadings-and-patterns.md)）。
色空間は、`Pattern` のほかの[色](#色)の色空間のどれでもよい。`Pattern` は `unsupported shading ColorSpace Pattern` のエラーにする。
`ICCBased` の色空間は、`sh` の時点のレンダリングインテントと黒点の補正で、画素ごとにプロファイルで変換する（[ADR 0066](adr/0066-icc-color-management-and-rendering-intents.md)）。
`Function` があれば、位置の値を[関数](#関数)に通して色空間の成分にする。
`BBox` は、シェーディングを置く空間のクリップとして掛ける。`Background` は[シェーディングのパターン](#パターン)でだけ使い、`sh` では使わない。`AntiAlias` は読み、使わない。
`ShadingType` 8 以上は `unsupported ShadingType <値>` のエラーにする。

各画素は、中心を CTM の逆で利用者の空間に写して色を決め、クリップの覆いで重ねる。
型ごとの位置の決め方は次のとおりである。

- 型 1 は、`Matrix` の逆で中心を `Domain` の空間に写し、二つの入力の関数の値を色にする。`Domain` の外は描かない。
- 型 2 は、軸への射影を、型 3 は二つの円の補間の `s` を、`Domain` の `t` にする。`Extend` の偽の側で範囲の外になる画素は描かない。型 3 で二つの円を満たす `s` が二つあれば、ISO 32000-2 8.7.4.5.4 の規則で大きいほうを選び、半径が負になる `s` は使わない。`s` は、シェーディングごとに数の桁をそろえてから、二次方程式を i128 の整数で解いて求める。
- 型 4〜7 のメッシュは、三角形とパッチを画素の中心で評価する。ストリームの後の三角形とパッチを上に描く。
  - 型 4 と 5 は、三角形の重心の座標で色の値を補間する。三角形の辺の上の中心は、辺の向きで一方の三角形にだけ属させる。型 4 は頂点ごとにバイトの境界にそろえて読み、型 5 は `VerticesPerRow` の格子の各四角を二つの三角形にする。
  - 型 6 と 7 は、パッチを `2^d × 2^d` の四角に分け、四角を二つの三角形にして、四隅の色の値を双一次で補間する。`d` は、制御点の装置の空間での境界の箱の長いほうの辺を `e` 画素として、`ceil(log2(4e))` と 8 の小さいほう（0 以上）である。型 6 の内側の制御点は ISO 32000-2 の式で求める。
  - 頂点とパッチの数は合わせて 2^20 までとし、超えれば `shading too complex` のエラーにする。ストリームの最後に読み切れない頂点とパッチがあれば捨てる。フラグが範囲の外か、前の三角形やパッチが無いのに続きのフラグがあれば、`malformed mesh shading: <内容>` のエラーにする。

色は、型 2 と 3 で、`Domain` が `[0 1]` で関数が `FunctionType 2` か、`FunctionType 2` を区間に持つ `FunctionType 3` なら、割合を 32 ビットの小数部の固定小数点で区間の中で補間する。区間の境界では後ろの区間を選ぶ（[ADR 0033](adr/0033-draw-golem-gradient-shadings.md)）。ほかの関数は、`t` で関数を評価する。
CTM が特異なら資源を検査して描画を省く。
範囲の外または壊れたシェーディングは事前検査でエラーにする。

## パターン

`cs` と `CS` で `/Pattern` か、資源の `[/Pattern]` または `[/Pattern 基の色空間]` を選ぶと、色は無くなり、`scn` と `SCN` でパターンの名前を指定するまで塗らない（[ADR 0072](adr/0072-shadings-and-patterns.md)）。
`Pattern` の色空間で、名前のない `sc`、`SC`、`scn`、`SCN` は `<演算子> without a pattern in a Pattern color space` のエラーにし、`Pattern` でない色空間でパターンの名前を使えば `<演算子> with a pattern in a color space that is not Pattern` のエラーにする。
パターンは、塗り、線、文字の塗りの領域を、パターンの色で埋める。
パターンの `Matrix` は、パターンを使う内容の流れの既定の空間（ページ、Form の `Matrix` の後、Type3 のグリフの空間）に掛ける。

- シェーディングのパターン（`PatternType 2`）は、`Background` があれば領域を塗ってから、シェーディングを塗りの領域をクリップにして描く。`ExtGState` は[グラフィックス状態の辞書](#グラフィックス状態の辞書)の規則で読む。
- タイルのパターン（`PatternType 1`）は、`BBox` を装置の空間に写した大きさの画像にセルの内容を一度だけ描き、その画像を並べる。`TilingType` 1〜3 は、どれも同じ方法で描く。
  - 各セルの位置は、最初のセルからの `XStep`、`YStep` のずれを装置の画素の整数に丸めた（最も近い整数、同じ近さなら偶数）ものとする。最初のセルの原点の小数部は、セルの画像を描くときに入れる。
  - セルの画像は白と黒の背景に描き、二つの差から画素ごとの不透明度を求めて、領域の覆いと重ねる。
  - `PaintType 2`（色なし）のセルは、内容の色を使わず、`scn` の基の色空間の色で塗る。基の色が無ければ `<演算子> with an uncolored pattern without a color` のエラーにする。
  - セルの画像が 2^24 画素を、並べるセルの数が 2^20 を超えれば、セルの画像を作らず、領域の画素ごとにセルの内容を求める。画素は同じになる。
- パターンの入れ子は 8 段までとし、超えれば `patterns nested too deeply` のエラーにする。

## 文字

フォントは、一つの CIDFont を持つ Type 0 フォントと、TrueType、Type1C または `FontFile` の Type 1 を埋め込んだ単純フォントと、グリフを内容の手続きで描く Type3 フォント（[Type3 フォント](#type3-フォント)）を扱う。`MMType1` は `Type1` と同じに読む。プログラムを埋め込まないフォントは、同梱の代替で描くか、エラーにする（[埋め込まないフォントの代替](#埋め込まないフォントの代替)）。ほかの `Subtype` は `unsupported font Subtype <値>` のエラーにする。アウトラインは自前で読み、ヒンティングはしない（[ADR 0004](adr/0004-glyph-outlines-cid-mapping-and-vertical-writing.md)、[ADR 0047](adr/0047-render-embedded-simple-truetype-fonts.md)、[ADR 0050](adr/0050-render-embedded-type1c-fonts.md)、[ADR 0051](adr/0051-render-embedded-type1-fontfiles.md)、[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。

埋め込みフォントのストリーム（`FontFile`、`FontFile2`、`FontFile3`）は、フォントの記述子の中のストリームへの参照ごとに、フォントのキャッシュの中で、プログラムの種類（TrueType、CFF、Type1C、Type 1）ごとに、多くとも一度伸長して読む。
同じストリームを参照するフォントは、そこから読んだ表を共有する。
TrueType の表は、伸長したバイト列をそのまま持つ。
CFF、Type1C、Type 1 の表は、要るものを写して持ち、伸長したバイト列は表を読み終えた後に捨てる。
共有するかどうかで、出力は変わらない（[ADR 0057](adr/0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)、[ADR 0060](adr/0060-keep-shared-font-programs-within-their-former-memory.md)）。

### Type 0 フォント

- `Encoding` は ISO 32000-1 の表 118 の定義済み CMap、または埋め込み CMap のストリームを扱う。名前で指定した Identity では、文字列を 2 バイトずつの CID とし、長さが奇数ならエラーにする。他の定義済み CMap には[同梱 CMap](#同梱-cmap)の規則を使う。
- `CIDFontType0` は `FontFile3 /Subtype /CIDFontType0C` の裸の CFF を読む。CFF が二つ以上のフォントを持てば、Name INDEX の名前が `BaseFont`（接頭辞 `ABCDEF+` を除いたもの）と合うフォントを、無ければ最初のフォントを使う（[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。Top DICT に `ROS` があれば charset（形式 0、1、2）で CID からグリフ ID を引き、なければ CID をグリフ ID とする。CID-keyed の CFF は `FDArray` と `FDSelect`（形式 0、3）で局所のサブルーチンを選ぶ。`FontMatrix` は `[0.001 0 0 0.001 0 0]` だけを認める。
- Type 2 charstring は、パスの演算子、`endchar`、サブルーチンの呼び出し、ヒントの演算子（数えるだけ）を解釈する。算術と記憶の演算子、`random`、`seac` の形の `endchar` はエラーにする。スタックは 48、呼び出しの深さは 10 までとする。
- `CIDFontType2` は `FontFile2` の `head`、`maxp`、`loca`、`glyf` を読む。2 次の曲線は 3 次に直す。複合のグリフは、点の合わせをエラーにし、入れ子は 8 段までとする。`SCALED_COMPONENT_OFFSET` の部品は、位置 (dx, dy) にも部品の 2×2 の変換を掛けてから足す（[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。
- TrueType Collection と CFF の輪郭（`OTTO`）の `FontFile2` は、[埋め込み OpenType](#埋め込み-opentype) の規則で読む（[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。
- `CIDToGIDMap` を省略するか `/Identity` を指定すると、CID をそのままグリフ ID にする。ストリームの場合は、復号した先頭から CID 0、1、2 の順に 2 バイトのビッグエンディアン整数を読み、グリフ ID にする。復号後の長さは正の偶数で 131,072 バイトまでとする。使う CID の項目が欠ける場合は、埋め込み CMap で定めた代替規則を適用する。名前で指定した Identity での項目の欠落や、明示のグリフ ID がフォントの範囲外なら、描画前にエラーにする（[ADR 0043](adr/0043-read-stream-cid-to-gid-maps.md)、[ADR 0044](adr/0044-read-embedded-cid-cmaps.md)）。
- グリフ ID で選んだ輪郭は、同じグリフ ID を指す CID の間で共有する。横書きの幅と縦書きの位置ベクトル、字送りは各 CID の値を使う（[ADR 0043](adr/0043-read-stream-cid-to-gid-maps.md)）。
- `W` と `W2` の範囲は、読んだときに、重ならない区間の並びに作りなおし、CID を二分探索で引く。
  範囲が重なるところは、配列で先に書かれた範囲の値を使う。
  始めが終わりより大きい範囲は、どの CID も含まない（[ADR 0057](adr/0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)）。

### 文字の配置と描画モード

- 文字の描画の行列は `Trm = [Tfs·Th 0 0 Tfs 0 Ts] × Tm × CTM` とする。縦組みでは、グリフを位置ベクトル `v` だけ戻して置く。`v` は `W2` か、`DW2`（既定は `[880 −1000]`）の `vy` と `W`（既定は `DW`、1000）の半分の `vx` とする。
- `BT` はテキスト行列と行頭の行列を初期化し、`Tm` は両方を置き換える。`Td` は行頭から移動して両方を更新する。`TD` は第 2 被演算子の符号を反転した値を行送りに設定してから同じ移動をする。`T*` は行送りの符号を反転した値だけ、行頭から y 方向に移動する。現在位置を進める字送りは行頭を変えない（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
- `Tc`、`Tw`、`TL`、`Ts` はそれぞれ字間、単語間、行送り、浮かし量を設定する。初期値は 0 で、グラフィックス状態に含める。`Tc` は横書きと縦書きの字送りに加える。`Ts` は描画位置にだけ加える。`Tw` は変換前の文字コードが 1 バイトで値 32 の場合にだけ字送りに加える。横書きでは字間と単語間を足してから `Tz` の倍率を掛ける（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)、[ADR 0044](adr/0044-read-embedded-cid-cmaps.md)）。
- `TJ` は文字列と数を順に処理する。文字列は `Tj` と同様に表示し、数はフォントサイズの千分の一単位で、横書きでは `Tz` の倍率も掛けて x から、縦書きでは y から引く。`'` は改行して表示する。`"` は `Tw` と `Tc` を設定してから同じ処理をする（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
- `Tr` 0、1、2、3 はそれぞれ塗り、線、塗りと線、非表示とする。4〜7 は同じ処理に加えて輪郭をクリップに使う。描画モードによらず字送りは同じである。`ET` の前に `Tr` または `Q` で 4〜7 から 0〜3 に変えるとエラーになる（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。Type3 フォントのグリフはクリップに足さない（[Type3 フォント](#type3-フォント)）。

### 埋め込み CMap

CMap のストリームを復号し、コードスペース、通常の CID 対応、未定義文字用の対応を読む。本文ではテーブルと宣言を読み、定型句も構文として検査する。辞書の `Type` は `/CMap` とし、`CMapName` と `CIDSystemInfo` を本文の宣言と照合する。`Registry` と `Ordering` は CIDFont とも一致させる。`WMode` は辞書と本文で一致する 0（横書き）または 1（縦書き）で、省略時は 0 とする（[ADR 0044](adr/0044-read-embedded-cid-cmaps.md)）。

- `begincodespacerange`、`begincidchar`、`begincidrange`、`beginnotdefchar`、`beginnotdefrange` と対応する終端を扱う。コードスペースを先に定義し、各ブロックでは宣言した 0〜100 件の項目を読む。`usefont` の引数は 0 を受け入れる。対応表の範囲では最終バイトだけを変え、CID は 0〜65,535 に収める。通常の対応と未定義文字用の対応では、それぞれ後の規則を優先する。
- 文字列を 1〜4 バイトのコードに分ける。コードスペースは上下限の対応するバイト同士を比べる。重複や先頭の衝突、コードスペース外の値、末尾で途切れたコードはエラーにする。`TJ` 内の文字列をまたいで一つのコードを作らない。
- 通常の対応でグリフを得られなければ未定義文字用の対応を使い、そこでも得られなければ CID 0 を使う。明示のグリフ ID 0 は通常のグリフとして扱う。明示のグリフ ID が範囲外の場合、または最後に選んだ CID 0 のグリフを得られない場合はエラーにする。字送りと位置ベクトルは実際に選んだ CID から読む。

#### CMap の継承

辞書の `UseCMap` は基底の CMap を指定する。値は埋め込み CMap のストリームか、ISO 32000-1 の表 118 にある定義済み CMap の名前とする。本文にも `usecmap` を書く場合は、範囲を宣言する前に一度だけ置き、名前を辞書が指定する基底の名前に一致させる（[ADR 0045](adr/0045-inherit-cid-cmaps.md)、[ADR 0046](adr/0046-load-predefined-cjk-cmaps.md)）。

コードスペースは基底から継承する。`UseCMap` を指定した CMap でコードスペースを宣言するとエラーにする。通常の CID 対応と未定義文字用の対応は、それぞれ参照元から基底の順で調べる。Identity を基底とする場合は、2 バイトの文字コードをその値の CID に対応させる。書字方向は、フォントの `Encoding` が直接参照する CMap の `WMode` で決める。

継承鎖は最初の CMap と名前で指定した基底を含めて 5 段までとする。復号する埋め込み CMap の合計は 2^26 バイトまでとする。不正な参照、循環、上限の超過は描画前にエラーにする。

### 同梱 CMap

ISO 32000-1 の表 118 のうち、Identity 以外の 59 種をネイティブ版と Wasm に同梱する。PDF のバージョンにかかわらず、名前から同じ同梱資源を引く。同梱資源は `CMapName` を登録名と照合し、本文の `usecmap` で基底の同梱資源を指定する（[ADR 0046](adr/0046-load-predefined-cjk-cmaps.md)）。

`Registry` と `Ordering` は CIDFont と一致させる。`Supplement` の差は許容し、対応するグリフがない場合は埋め込み CMap と同じ代替規則を使う。`Encoding` が参照する CMap の `WMode` を使い、書字方向を決める。

### 単純 TrueType フォント

`/Subtype /TrueType` で、`FontDescriptor` の `FontFile2` に埋め込んだ TrueType を使う。`Flags` は符号なし 32 ビットの整数とし、`Symbolic` と `Nonsymbolic` の一方が設定されていることを求める（[ADR 0047](adr/0047-render-embedded-simple-truetype-fonts.md)、[ADR 0048](adr/0048-render-symbolic-simple-truetype-fonts.md)）。
TrueType Collection と CFF の輪郭（`OTTO`）の `FontFile2` は、[埋め込み OpenType](#埋め込み-opentype) の規則で読む（[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。

文字列は一文字につき 1 バイトとし、横書きで描く。`FirstChar` と `LastChar` は 0〜255 の整数とする。`Widths` の配列には `FirstChar` から `LastChar` までのコードの幅が順に一つずつ必要である。その範囲外のコードの幅は `MissingWidth` を使う。省略時は 0 とする。同じグリフ ID を指すコードの輪郭は共有し、幅と `Tw` の適用は元のコードで決める。

#### PDF のエンコーディングでグリフ名を選ぶ場合

`Nonsymbolic` が設定されているフォントの `Encoding` は、名前付きの `/WinAnsiEncoding`、`/MacRomanEncoding`、`/MacExpertEncoding` とエンコーディング辞書を扱う。名前付きのエンコーディングでは、ISO 32000-1 Annex D の対応からグリフ名を引く。

エンコーディング辞書に `Type` があれば `/Encoding` とする。`BaseEncoding` で三つの名前付きエンコーディングのいずれかを基底にする。省略時は対応がない状態から始める。`Differences` は、0〜255 の開始コードと一つ以上の名前の組を順に適用する。組の順序は任意とし、コードの重複や範囲外、開始コードのない名前、名前のない開始コード、整数と名前以外の要素はエラーにする。省略か空の配列なら基底に差分を適用しない。最後に未定義のコードだけを `StandardEncoding` で補う（[ADR 0049](adr/0049-read-simple-truetype-encoding-dictionaries.md)）。

PDF の対応で得たグリフ名からフォント内のグリフを選ぶ。TrueType の `cmap` が `(3, 1)` を持つ場合は Adobe Glyph List の一つの Unicode 値を使う。`(3, 1)` がなく `(1, 0)` があれば、表 115 を反映した Mac OS Roman のコードを使う。同じ名前に複数のコードがあれば最小のコードを使う。どちらのサブテーブルもなければエラーにする。選んだサブテーブルは形式 0、4、6 を扱う。

`cmap` でグリフが得られない場合は、`post` バージョン 1 または 2 のグリフ名を調べる。`post` がないかバージョン 3 の場合、または `post` でも見つからない場合はグリフ ID 0 を使う。補完後もグリフ名が未定義のコードと、明示的に `/.notdef` を割り当てたコードにもグリフ ID 0 を使う。必要な辞書やテーブルの破損、使用時の範囲外のグリフ ID は描画前にエラーにする。

#### フォント内の対応を直接使う場合

`Symbolic` が設定されていれば `Encoding` を解決せず、TrueType の `cmap` を使う。`Nonsymbolic` が設定されていても、`Encoding` が省略されていれば同じ規則を使う。`(3, 0)` を優先し、なければ `(1, 0)` を使う。どちらもなければ描画前にエラーにする。選んだサブテーブルは形式 0、4、6 を扱う（[ADR 0048](adr/0048-render-symbolic-simple-truetype-fonts.md)）。

`(3, 0)` ではグリフ ID 0 以外を指すコードが、一つの上位バイト `0x00`、`0xF0`、`0xF1`、`0xF2` のいずれかにそろうことを確かめる。その値を PDF の元の 1 バイトの前に付けてからサブテーブルを引く。値が許可された範囲から外れるか、対応が複数の範囲にまたがれば、描画前にエラーにする。`(1, 0)` は元の 1 バイトで引く。選んだサブテーブルに対応がなければ、グリフ ID 0 を使う。

### 単純 Type 1 フォントの Type1C

`/Subtype /Type1` の `FontDescriptor` から `FontFile3 /Subtype /Type1C` を読み、CFF 1 の名前付きフォントを一つ使う。CFF が二つ以上のフォントを持てば、`CIDFontType0` と同じく `BaseFont` の名前でフォントを選ぶ。Type 2 charstring と `FontMatrix` には CIDFont と同じ輪郭の規則を適用する。Top DICT の PostScript（演算子 `12 21`）は読み飛ばす（[ADR 0050](adr/0050-render-embedded-type1c-fonts.md)、[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。

CFF の `charset` は、定義済みの ISOAdobe、Expert、ExpertSubset と、フォント固有の形式 0、1、2 を扱う。`charset` の SID は、CFF の定義済みの文字列かフォントの `String INDEX` からグリフ名に変換する。グリフ数を超える範囲、文字列の欠落、グリフ名の重複は描画前にエラーにする。

フォント内蔵のエンコーディングは CFF の Standard、Expert とフォント固有の形式 0、1 を扱う。内蔵の指定を省略した場合は CFF の Standard を使う。形式 0、1 はグリフ ID 1 から順にコードを割り当てる。補足エントリでは、主表でコードを割り当てたグリフを SID で参照する。不正な参照や文字コードの重複は描画前にエラーにする。

PDF の `Encoding` を省略した場合はフォント内蔵の対応を使う。名前付きの `/WinAnsiEncoding`、`/MacRomanEncoding`、`/MacExpertEncoding` とエンコーディング辞書を扱う。辞書では、`BaseEncoding` が指定する名前付きの対応か、省略時は内蔵の対応に `Differences` を適用する。差分の構文は [ADR 0049](adr/0049-read-simple-truetype-encoding-dictionaries.md) と同じとする。適用後に未定義のコードや、フォントに存在しない名前にはグリフ ID 0 の `.notdef` を使う。

一文字につき 1 バイトを横書きで描く。元のコードが `FirstChar` から `LastChar` までなら `Widths` で字送りを決める。その範囲外では `MissingWidth` を使い、省略時は 0 とする。値が `0x20` の元のコードに `Tw` を適用する。輪郭は同じグリフ ID を指すコードの間で共有する。

### 単純 Type 1 フォントの FontFile

`/Subtype /Type1` の `FontDescriptor` から `FontFile` を読み、PDF のフィルタを適用する。`Length1`、`Length2`、`Length3` は非負の整数とし、合計がフィルタを適用した後のストリームの長さと一致することを確かめる。三つの長さは平文部、バイナリの暗号部、固定内容部を表す。平文部の `currentfile eexec` に続く暗号部を復号する。固定内容部の長さは 0 でもよい（[ADR 0051](adr/0051-render-embedded-type1-fontfiles.md)）。

フォントプログラムは `FontType 1` と `FontMatrix [0.001 0 0 0.001 0 0]` を扱う。内蔵の `Encoding` は `StandardEncoding`、または `.notdef` で初期化した 256 要素の配列へのコードごとの割り当てを扱う。暗号部の `Subrs` と `CharStrings` は宣言した長さのバイナリを読む。各 charstring は独立に復号し、先頭から `lenIV` の指定分を除く。省略時は 4 バイトを除く。重複したグリフ名、欠けた `.notdef`、不正な長さは描画前にエラーにする。

Type 1 の charstring は、`hsbw` と `sbw` でサイドベアリングを読み、相対移動、線、3 次曲線、`closepath`、`endchar` で輪郭を作る。`closepath` の後の相対移動は閉じる直前の座標を基準にする。`div` は固定小数点で計算する。局所サブルーチンと本体は同じスタックを使う。スタックは 24 要素、呼び出しの深さは 10 段までとする。本体とサブルーチンで解釈した数と演算子を合算し、65,536 個までとする。ヒントの引数を検査し、輪郭の座標には反映しない。

グリフの選択と字送りは [Type1C と同じ規則](#単純-type-1-フォントの-type1c)を使う。`PaintType` の値にかかわらず、塗り、線、クリップは PDF の `Tr` で決める。フォントプログラム内の手続きは実行しない。

`seac` はグリフの終端で基底とアクセントを合成する。部品は Adobe StandardEncoding のコードに対応するグリフ名で選ぶ。基底のサイドベアリング点に指定した差を足した位置に、アクセントのサイドベアリング点を合わせる。合成グリフのサイドベアリングと幅を基底に、`asb` をアクセントの x 側のサイドベアリングに照合する。欠落した部品、部品内の `seac`、不正な引数は描画前にエラーにする。解釈した数と演算子は二つの部品も含めて合算し、字送りと `Tw` は元の PDF の文字コードで決める（[ADR 0052](adr/0052-compose-type1-seac-glyphs.md)）。

Type 1 の `callothersubr` は Flex の 0〜2 番とヒント置換の 3 番を扱う。Flex の開始から七つの点を記録する。終点の指定座標を最後の記録点と照合し、高さのしきい値にかかわらず、基準点に続く六つの点から二本の 3 次曲線を作る。`pop pop setcurrentpoint` を順に読み、その終点を後続の相対移動の基準にする。

ヒント置換は 3 番の引数で指定した局所サブルーチンの番号を `pop` でスタックに戻し、`callsubr` でその中のステムヒントを検査する。ヒント置換は輪郭や字送りを変えない。未対応の番号、呼び出し順や引数の誤り、Flex の点数の過不足は出力前にエラーにする。Flex やヒント置換で処理した数と演算子も、グリフ当たりの処理数に含める（[ADR 0054](adr/0054-decode-type1-flex-and-hint-replacement.md)）。

### 埋め込み OpenType

有効な PDF の版が 1.6 以上の場合は、フォント記述子の `FontFile3` のうち、ストリーム辞書で `/Subtype /OpenType` を指定したフォントを扱う。
`TrueType` と `CIDFontType2` の辞書には `glyf` の輪郭を使い、`Type1` と `CIDFontType0` の辞書には `CFF ` の CFF 1 の輪郭を使う。
`CIDFontType0` の辞書は、`CFF ` が無ければ `CFF2` の輪郭を使う（[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。
テーブルのタグは 4 バイトで、`CFF ` の最後の 1 バイトは空白である。
単純フォントは既存のエンコーディングの規則でグリフを選び、CIDFont は既存の CID からグリフ ID への変換を使う。
字送りと縦書きの位置は PDF の幅と縦書き用メトリクスで決まる。

ストリーム復号後にテーブルの範囲とタグの重複を検査する。
TrueType の輪郭では `head`、`hhea`、`hmtx`、`maxp`、`loca`、`glyf` を必要とする。
`cmap` は単純 TrueType と CFF 1 で必要とし、単純 TrueType の場合にグリフ選択に使う。
OpenType の CFF 1 は `CFF ` テーブルの範囲内で読み取る。
カラーやビットマップのテーブルを併せ持つフォントも、対応するモノクロの輪郭を描く。
`Type1` では `FontFile`、`TrueType` と `CIDFontType2` では `FontFile2` が解決でき、値が `null` 以外なら、そのキーを優先する。
キーの解決または選んだ値の型やデータに誤りがあれば、そのエラーを返す。

必須テーブルが欠けている場合や復号済みストリームの外を参照する場合は、事前検査でエラーを返す。
`Type1` の辞書の `CFF2` は、グリフの名前を持たないので、事前検査でエラーを返す。
事前検査でフォントのエラーが出た場合は、`--on-unsupported mark` を指定しても画像は出力しない（[ADR 0055](adr/0055-render-embedded-opentype-fonts.md)）。

`fvar` のある可変フォントは、既定のインスタンスで描く。`gvar` と `HVAR` は読まない。
`CFF2` の charstring は既定のインスタンスで描く。`vsindex` と Private DICT の `vsindex`（既定は 0）で選んだ VariationStore の項目の領域の数 k から、`blend` の被演算子 n×(k+1)+1 個のうち既定の値の n 個を残して差分を捨てる。
`CFF2` の charstring は幅を持たず、`endchar` が無くても終わりでパスを閉じる。スタックは 513 までとする。
`CFF2` の `FDSelect` は形式 0、3、4 を読み、`FDSelect` の無い一つの Font DICT のフォントはすべてのグリフにその辞書を使う（[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。

`FontFile2` は、PDF の版によらず、次のとおり読む（[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。
TrueType Collection（`ttcf`）なら、`name` の PostScript 名（名前 ID 6）が `BaseFont`（接頭辞を除いたもの）と合うフォントを、無ければ最初のフォントを使う。
選んだフォントが CFF の輪郭（`OTTO`）を持てば、辞書の種類（`TrueType` か `CIDFontType2`）によらず、`CFF ` か `CFF2` の輪郭をグリフ ID で、charset を通さずに引く。
グリフ ID は、`CIDFontType2` では `CIDToGIDMap` で、単純フォントでは[単純 TrueType フォント](#単純-truetype-フォント)の `cmap` の規則で求める。
`fvar` のある可変フォントは、`FontFile3` と同じく既定のインスタンスで描く。

### 埋め込まないフォントの代替

プログラム（`FontFile`、`FontFile2`、`FontFile3`）を持たないフォントは、バイナリと wasm に同梱した代替のフォントで描く（[ADR 0067](adr/0067-substitute-fonts-and-remaining-font-programs.md)）。
代替は、Liberation 2.1.5 の Serif、Sans、Mono の 12 のファイル（`fonts/liberation/`）と、Noto CJK の 4 つの OpenType Collection（`fonts/noto-cjk/`）と、Noto Sans Devanagari 2.007、Noto Sans Bengali 3.011、Noto Naskh Arabic 2.021 の Regular と Bold の 6 つのファイル（`fonts/noto/`、[ADR 0077](adr/0077-shape-complex-scripts-for-substituted-fonts.md)）である。
同梱のフォントは、プロセスで一度だけ読み、文書の間で共有する。
代替の輪郭のキャッシュは、文書の中で同じ代替を使うフォントの間で共有する。

単純フォント（`Type1`、`TrueType`、`MMType1`）は、Liberation の代替で描く。
標準の 14 のフォントは、`Times-Roman`、`Times-Bold`、`Times-Italic`、`Times-BoldItalic`、`Helvetica`、`Helvetica-Bold`、`Helvetica-Oblique`、`Helvetica-BoldOblique`、`Courier`、`Courier-Bold`、`Courier-Oblique`、`Courier-BoldOblique`、`Symbol`、`ZapfDingbats` の名前を `BaseFont` に持つフォントである。
`FontDescriptor` が無いフォントは、標準の 14 のフォントに限り代替を使い、ほかは今と同じエラーにする。

代替を選ぶ前に、次のフォントを除く。除いたフォントは Liberation の代替を使わず、[システムフォントによる代替](#システムフォントによる代替)で描く。システムフォントで描けなければ、今と同じエラー（`font program not embedded` など）にする。

- `BaseFont` の名前（接頭辞と、`,` か `-` から後ろを除いたもの）が `Symbol` か `ZapfDingbats` のフォント。
- `Flags` の `Symbolic` が立ち、`Encoding` を持たないフォント。

残りのフォントは、次の順で代替を選ぶ。

1. `BaseFont` から接頭辞（`ABCDEF+`）と、`,` か `-` から後ろを除いた名前が、`Times`、`TimesNewRoman`、`TimesNewRomanPS`、`TimesNewRomanPSMT` なら Serif、`Helvetica`、`Arial`、`ArialMT` なら Sans、`Courier`、`CourierNew`、`CourierNewPS`、`CourierNewPSMT` なら Mono とする。名前は大文字と小文字を区別して比べる。
2. 表に無ければ、`Flags` の `FixedPitch` なら Mono、`Serif` なら Serif、どちらでもなければ Sans とする。
3. 名前が `Bold` を含むか `FontWeight` が 600 以上なら太字とする。名前が `Italic` か `Oblique` を含むか、`ItalicAngle` が 0 でないか、`Flags` の `Italic` が立てば斜体とする。

文字のコードは、`Encoding`（無ければ StandardEncoding）でグリフの名前にし、Adobe Glyph List で Unicode にして、代替の `cmap` の `(3, 1)` でグリフを引く。
引けないコードは、[Unicode による代替](#unicode-による代替)で描く。
送りは `Widths` を使う。
`Widths` の無い標準の 14 のフォントは、代替の `hmtx` の幅を 1000 em の単位にして使い、グリフの無いコードには `MissingWidth`（省略時は 0）を使う。
標準の 14 でないフォントに `Widths` が無ければ、今と同じエラーにする。


`CIDSystemInfo` の `Ordering` が `Japan1`、`GB1`、`CNS1`、`Korea1` の CIDFont は、Noto CJK の代替で描く。
ほかの `Ordering` の CIDFont は、Type0 のフォントが `ToUnicode` を持てば[Unicode による代替](#unicode-による代替)ですべてのコードを描き、持たなければ `font program not embedded` のエラーにする。
地域は、`Japan1` を `jp`、`GB1` を `sc`、`Korea1` を `kr` とし、`CNS1` は Type0 の `Encoding` の CMap の名前が `HKscs` で始まれば `hk`、そうでなければ `tc` とする。
字体は、CIDFont の `BaseFont`（名前の `#XX` を戻したバイト列）から接頭辞を除いた名前と `FontDescriptor` で、次の順に選ぶ。
名前が語を含むとは、語の ASCII（UTF-8）のバイト列、UTF-16BE のバイト列、地域の符号化（`jp` は Shift_JIS、`sc` は GBK、`tc` と `hk` は Big5、`kr` は UHC）のバイト列のどれかを、大文字と小文字を区別して含むことをいう。

1. 名前が地域の Serif の語を含めば Serif とする。語は、`jp` が `Mincho`、`Ryumin`、明朝、`sc` が `Song`、`Sun`、`Kai`、宋、楷、`tc` と `hk` が `Ming`、`Sung`、`Kai`、明、宋、楷、`kr` が `Batang`、`Myeongjo`、바탕、명조である。
2. そうでなく、`Flags` の `FixedPitch` が立つか名前が `Mono` を含めば、`NotoSansMonoCJK` とする。
3. そうでなく、名前が地域の Sans の語を含めば Sans とする。語は、`jp` が `Gothic`、`Maru`、ゴシック、`sc`、`tc`、`hk` が `Hei`、黑、`kr` が `Dotum`、`Gulim`、`Gothic`、돋움、굴림、고딕である。
4. そうでなく、`Flags` の `Serif` が立てば Serif、立たなければ Sans とする。
5. 名前が `Bold` を含むか、`W` の直後の十進の数字の並びの値が 6 以上か、`FontWeight` が 600 以上なら Bold、そうでなければ Regular とする。

文字のコードから CID までは、今の CMap の規則（未定義文字用の対応と CID 0 を含む）を使う。
ただし、CMap の通常の対応で得た CID は、代替がグリフを引けなくても、グリフを持つものとして扱う。
CID の Unicode の候補は、`Ordering` の `UniJIS-UTF16-H`、`UniGB-UTF16-H`、`UniCNS-UTF16-H`、`UniKS-UTF16-H` の対応を逆に引いて集める。`WMode` によらず、H の対応だけを使う。
候補は、U+2E80〜U+2FDF の部首でないものを先に、それぞれの中では値の小さい順に試し、代替の `cmap` の形式 12（`3, 10`）、無ければ `(3, 1)` で最初に引けたグリフを使う。
`WMode` 1 では、そのグリフに `GSUB` の `vert` の単一置換（型 1）を当てる。`vert` は、文字体系 `kana`、`hani`、`hang`、`DFLT` の順に既定の言語系を探し、最初に見つかったものを使う。
どの候補も引けない CID は、Type0 のフォントが `ToUnicode` を持てば[Unicode による代替](#unicode-による代替)で描き、持たなければグリフを描かず、送りだけを進める。
輪郭は CFF の charset を通さず、グリフ ID で直に引く。
送りと縦書きの位置は、今と同じく `W`、`DW`、`W2`、`DW2` を使う。

代替で描いたフォントは、ページの警告 `substituted <代替> for <BaseFont>` を持つ。
`<代替>` は、Liberation と `fonts/noto/` の Noto ではファイルの名前（`LiberationSans-Regular.ttf`、`NotoSansDevanagari-Regular.ttf` など）、Noto CJK では PostScript 名（`NotoSerifCJKjp-Regular` など）である。
`<BaseFont>` は単純フォントではフォントの、CIDFont では CIDFont の `BaseFont` で、0x21〜0x7E でないバイトを `#XX`（大文字の 16 進）で書く。
警告は、フォントを `Tf` か `gs` で選んだ演算子の順に、[コマンド](#コマンド)の形で書く。ライブラリと wasm は、この警告を返さない。

製版（`rip`、`rip-check` と `rip::TiffJob::render_pdf`）では、代替で文字を描かず、空白でも[エラーにする](#製版で止める文字)（[ADR 0139](adr/0139-stop-rip-on-fonts-that-are-not-embedded.md)、[ADR 0140](adr/0140-stop-rip-on-notdef-and-every-use-of-unembedded-fonts.md)）。

### Unicode による代替

代替で描くフォントのうち、上の規則でグリフを引けないコードは、コードの Unicode の文字列で代替のフォントを選んで描く（[ADR 0077](adr/0077-shape-complex-scripts-for-substituted-fonts.md)）。
文字列は、単純フォントでは、`Encoding` のグリフの名前から決め、決まらなければフォントの辞書の `ToUnicode` から決める。
グリフの名前は、Adobe Glyph List の `glyphlist.txt` の名前と、`uniXXXX`（大文字の 4 桁の十六進の並び）、`uXXXX`〜`uXXXXXX` の名前を、`_` で区切った部分ごとに引き、`.` から後ろを除いて読む。
この読み方は代替だけが使い、埋め込んだ TrueType の `cmap` の経路は変えない。
Adobe の文字集合の CIDFont と、そのほかの CIDFont では、Type0 のフォントの `ToUnicode` から決める。
`ToUnicode` は `beginbfchar` と `beginbfrange`（値の形と配列の形）を読み、同じコードには後の項目を使う。
値が 512 バイトを超える項目と、サロゲートの組が壊れた項目は、無いものとする。
文字列が決まらないコードは、グリフを描かず、送りだけを進める。
製版では、この代替で描く文字も、グリフの無い文字も、[エラーにする](#製版で止める文字)（[ADR 0139](adr/0139-stop-rip-on-fonts-that-are-not-embedded.md)）。

文字列の文字体系は、`Script` が `Common` でも `Inherited` でもない最初の文字の `Script` とする。
そのような文字が無ければ、最初の文字の `Script_Extensions` が一つの値ならそれとし、二つ以上なら、直前に隣り合うグリフの文字体系を含めばそれ、含まなければ `Devanagari`、`Bengali`、`Arabic`、`Han`、`Hiragana`、`Katakana`、`Hangul`、`Bopomofo` の順で最初に含まれるものとする。
直前は、左から右の文字体系では左隣り、`Arabic` では右隣りである。
Unicode の文字のデータは、Unicode 17.0.0 の表から使う範囲だけを `src/font/shape/ucd.rs` に置く。

文字体系ごとに、次のフォントを使う。

| 文字体系 | フォント |
| --- | --- |
| `Devanagari` | Noto Sans Devanagari |
| `Bengali` | Noto Sans Bengali |
| `Arabic` | Noto Naskh Arabic |
| `Han`、`Hiragana`、`Katakana`、`Hangul`、`Bopomofo` | Noto CJK |
| そのほか | Liberation（単純フォントの規則で選ぶ） |

Noto Sans Devanagari、Noto Sans Bengali、Noto Naskh Arabic は、CJK の代替と同じ規則（名前の `Bold`、`W` の後の 6 以上の数、`FontWeight` が 600 以上）で Bold を選ぶ。
Noto CJK の字体と太さは CJK の代替の規則で選び、地域は、Adobe の文字集合の CIDFont では `Ordering` の規則で、そのほかでは CIDFont の `FontDescriptor` の `Lang`、無ければ文書のカタログの `Lang` で決める。
`Lang` は、`-` で区切った最初の部分が `ja` なら `jp`、`ko` なら `kr`、`zh` で後の部分に `HK` か `MO` があれば `hk`、`Hant` か `TW` があれば `tc`、そのほかの `zh` なら `sc`、どれでもなければ `jp` とする。
大文字と小文字は区別しない。
漢字とラテン文字などは、選んだフォントの `cmap` で文字列の最初の文字だけを引いて描き、`WMode` 1 では Noto CJK のグリフに `vert` を当てる。
Devanagari、Bengali、Arabic は、下のとおり整形して描く。
送りは、どの文字体系でも PDF の幅で決める。

整形するグリフを描くかもしれない文字（Devanagari、Bengali、Arabic と、それらを `Script_Extensions` に含む文字）を描くテキストオブジェクトは、描く前に一度、描かずに読み、グリフの原点と送りの終わりと文字列を求める。
読むのは、このオブジェクトか、その前に選んだフォントが Unicode による代替を持つときに限る。
一つのテキストオブジェクトで求める文字の数は 65,536 までとし、整形するグリフを含んで超えれば `too many characters in a text object` のエラーにする。
隣りのグリフは、同じテキストオブジェクトの中で、原点のテキスト空間の y 軸の方向の成分がデバイス空間の 1/64 画素の単位で等しいグリフを、x 軸の方向の成分の順に並べて決める。
並びの続く二つは、前のグリフの幅の終わりから後ろのグリフの原点までの隙間が、論理の順で後ろのグリフのフォントの大きさ（デバイス空間）の 1/10 以下のとき、隣り合う。
空白などのほかの文字体系のグリフも並びに入り、隣りを切る。

Arabic の文字列は、表示形（U+FB50〜U+FDFF、U+FE70〜U+FEFF）だけなら `cmap` のグリフをそのまま描く。
そのほかは、`ArabicShaping.txt` の結合の型で形を決める。
論理の順で前に隣り合う Arabic のグリフの尾（型が `T` でない最後の文字）が `D`、`L`、`C` で、このグリフの頭が `D`、`R`、`C` なら前と結び、後ろとも同じく決める。
その結びを境界にして、文字ごとに `isol`、`fina`、`medi`、`init` を決め、`ccmp`、`isol`、`fina`、`medi`、`init`、`rlig`、`liga` の順に、文字体系 `arab` の既定の言語系の lookup を当て、`GPOS` の `mark` と `mkmk` を当てる。
整形したグリフは右から左へ置き、並びの左の端を PDF のグリフの原点に合わせる。

Devanagari と Bengali の文字列は、`dev2` と `bng2` の手順（音節の切り出し、基字の決定、レフと前に置く母音記号の並べ替え）で整形する。
機能は、`locl`、`nukt`、`akhn`、`rphf`、`rkrf`、`pref`、`blwf`、`abvf`、`half`、`pstf`、`vatu`、`cjct`、次に `init`（Bengali で、論理の順で前に隣り合う Bengali のグリフが無いとき）、`pres`、`abvs`、`blws`、`psts`、`haln`、`rclt`、`rlig`、最後に `GPOS` の `dist`、`abvm`、`blwm`、`mark`、`mkmk` を当てる。
一つのグリフの文字列が音節の一部なら、隣りを見て補ってから整形する。
`Ra` と `Virama` だけの文字列は、前に子音か従属の記号で終わるグリフが隣り合い、後ろに子音で始まるグリフが隣り合わないとき、レフにする。
そうでなく `Virama` で終わり、後ろに子音で始まるグリフが隣り合えば ZWJ を足し、従属の記号で始まる文字列には前に U+25CC を足す。
整形の後、補った文字だけから来たグリフは描かない。
整形したグリフは左から右へ置き、並びの左の端を PDF のグリフの原点に合わせる。

整形の器械は、`GDEF` のグリフの種類と記号の付き方と記号の集合、`GSUB` の型 1〜6、`GPOS` の型 1、2、4、5、6、8 を読み、lookup の印を守る。
位置の値はフォントの単位の整数で持ち、固定小数点で拡大する。
一つの文字列の整形で当てる lookup は 4,096 回まで、描くグリフは 64 までとし、超えれば `too much shaping for a glyph` のエラーにする。
`src/font/shape/expected/` の文字列の表（各文字体系に 50 以上）の整形の結果は、HarfBuzz 14.5.1 の `hb-shape` の結果と同じグリフ ID の並びになる。
表は `scripts/shaping-expectations.sh` で作り直せる。

代替で描いたグリフは、使った代替のフォントごとに、上と同じ警告 `substituted <代替> for <BaseFont>` を一つ持つ。
同梱した代替がグリフを一つも引けない文字列は、[システムフォントによる代替](#システムフォントによる代替)で描く。

### システムフォントによる代替

同梱した代替で描けないものは、shem を動かす機械にあるフォント（システムフォント）で描く（[ADR 0078](adr/0078-substitute-system-fonts.md)）。
システムフォントを使うのは、次の二つの場合である。

1. [Unicode による代替](#unicode-による代替)で、文字列が決まり、同梱した代替がその文字列のグリフを一つも引けなかった。表の「そのほか」の文字体系で Liberation に無い文字（Tamil、Thai など）も、これに当たる。
2. 埋め込まない単純フォントのうち、[埋め込まないフォントの代替](#埋め込まないフォントの代替)で除いたもの（`Symbol`、`ZapfDingbats` と、`Encoding` の無い記号のフォント）。

同梱した代替で描けるコードには、システムフォントを使わない。名前の一致するシステムフォントがあっても使わない。そのため、同梱した代替だけで描ける PDF の出力は、機械によらない。

システムフォントで描けなければ、システムフォントの無いときと同じ振る舞い（送りだけを進めるか、`font program not embedded` などのエラー）にする。

探すディレクトリは、ライブラリには呼び出し元が渡す（[ライブラリ](#ライブラリ)）。
CLI は、環境変数 `SHEM_SYSTEM_FONT_DIRS` があればその値を `:` で区切ったディレクトリを、無ければ次の既定の場所を渡す。
`SHEM_SYSTEM_FONT_DIRS` が空の文字列なら、どこも探さない。

- macOS: `/System/Library/Fonts`、`/System/Library/Fonts/Supplemental`、`/Library/Fonts`、`$HOME/Library/Fonts`
- Linux: `$XDG_DATA_HOME/fonts`（無ければ `$HOME/.local/share/fonts`）、`$HOME/.fonts`、`$XDG_DATA_DIRS` の各ディレクトリの `fonts`（無ければ `/usr/local/share/fonts` と `/usr/share/fonts`）
- そのほかの OS: どこも探さない。

wasm のモジュールは、システムフォントを使わない。

ディレクトリは、一覧の順に、それぞれの中を深さ優先でたどる。
一つのディレクトリの中は、項目の名前のバイト列の昇順にたどり、シンボリックリンクはたどらない。
深さは、一覧のディレクトリの直下の項目を 1 とし、8 までのファイルを読む。
拡張子が `ttf`、`otf`、`ttc`、`otc`（大文字と小文字を区別しない）のファイルだけを数え、すべてのディレクトリを合わせて、たどる順に 20,000 個めまで読む。
256 MiB を超えるファイルは読まない。
上限を超えたものと読めないファイルは、エラーにせず、黙って除く。
読めるのは、TrueType と CFF の輪郭を持つフォントと、その TrueType Collection である。

索引は、システムフォントが初めて要るときにディレクトリの一覧ごとに一度だけ作り、プロセスの中で使い回す。
索引には、フォントごとに、パス、コレクションの中の番号、PostScript 名（`name` の ID 6）、ファミリー名（ID 16、無ければ ID 1）、`OS/2` の `usWeightClass`（無ければ 400）と `fsSelection` の斜体の印、`post` の `isFixedPitch`、`cmap` が引ける Unicode の範囲を持つ。
`name` の記録は、`(3, 1, 0x409)`、`(3, 10, 0x409)`、`(1, 0, 0)` の順で最初にあるものを使い、`(3, *)` は UTF-16BE、`(1, 0)` は Mac OS Roman で読む。
`cmap` は、`(3, 10)`、`(3, 1)`、`(0, 4)`、`(0, 3)` の順で最初に読めるサブテーブルを使う。
フォントは、パスのバイト列の昇順、同じパスではコレクションの番号の昇順に並べる。この順を索引の順という。
選んだフォントは、プロセスで一度だけ、最後のテーブルの終わりまでを読み、プロセスの終わりまで持つ。

フォントは、次の順に探し、最初に見つかったものを使う。

1. `BaseFont` から接頭辞と、`,` から後ろを除いた名前が、PostScript 名と一致するフォント。
2. 同じ名前の `-` より前が、ファミリー名と一致するフォント。
3. 引く文字を `cmap` で引けるフォント。

1 と 2 では、比べる両方の名前から空白（0x20）を除いてから、ASCII の大文字と小文字を区別せずに比べる。
除くのは 0x20 だけで、タブや U+00A0 などのほかの空白の文字と `-` は除かない。そのため、`BaseFont` の `ZapfDingbats` は、ファミリー名 `Zapf Dingbats` と一致する（[ADR 0080](adr/0080-ignore-spaces-in-system-font-names.md)）。
1 の名前と 2 の `-` より前は、空白を除いて空になれば、その手順で何とも一致しない（[ADR 0080](adr/0080-ignore-spaces-in-system-font-names.md)）。
同じ順位に二つ以上あれば、字体の希望に最も近いものを、同じなら索引の順で先のものを使う。
最も近いとは、太さの差（希望の 400 か 700 と `usWeightClass` の差の絶対値）、斜体の不一致、等幅の不一致の順に比べて最も小さいことをいう。
字体の希望は、単純フォントでは Liberation の代替と同じ規則で太字と斜体を決め、等幅を `Flags` の `FixedPitch` で決める。
CIDFont では、Noto CJK と同じ規則で太字を決め、斜体を `ItalicAngle` が 0 でないか `Flags` の `Italic` で、等幅を `Flags` の `FixedPitch` で決める。

場合 1 の文字列では、引く文字は、文字体系を決めた文字（`Common` でも `Inherited` でもない最初の文字、無ければ最初の文字）とし、1 と 2 でもその文字を引けるフォントだけを使う。
Devanagari、Bengali、Arabic の文字列は、[Unicode による代替](#unicode-による代替)と同じ手順で、システムフォントのグリフを整形する。
ほかの文字体系は、文字列の最初の文字のグリフを一つ描く。
グリフは、索引と同じ順の `cmap` で引く。

場合 2 のフォントは、1 と 2 だけで探す。
フォントの辞書に `Encoding` が無ければ、文字のコードを `cmap` の `(1, 0)` で直に引く。
`Encoding` があれば（名前でも辞書でも）、[埋め込まないフォントの代替](#埋め込まないフォントの代替)と同じくコードをグリフの名前にし、`post` の形式 2 の名前で引く。
引けないコード（`post` が形式 2 でないときを含む）は、グリフを描かず、送りだけを進める。
送りは `Widths` を使い、`Widths` の無い標準の 14 のフォントは、システムフォントの `hmtx` の幅を 1000 em の単位にして使う。

システムフォントで描いたフォントは、ページの警告 `substituted system font <パス>#<番号> for <BaseFont>` を、使ったシステムフォントごとに一つ持つ。
`<番号>` はコレクションの中の番号で、コレクションでなければ 0 とする。
パスと `BaseFont` は、0x21〜0x7E でないバイトと `#` を `#XX`（大文字の 16 進）で書く。
文書で一度でもシステムフォントを使えば、加えて、最初のシステムフォントの警告の後に `output depends on the system fonts of this machine` を一度書く。

### Type3 フォント

`/Subtype /Type3` のフォントは、各グリフを `CharProcs` の内容のストリーム（グリフの手続き）で描く（[ADR 0075](adr/0075-type3-fonts.md)）。
フォントの辞書からは、`FontMatrix`（六つの数）、`FontBBox`（四つの数の矩形）、`CharProcs`、`Encoding`、`FirstChar`、`LastChar`、`Widths`、`Resources` を読む。
`Encoding` は `Differences` を持つエンコーディング辞書でなければならず、ほかは `a Type3 font without an Encoding with Differences` のエラーにする。
文字のコードは 1 バイトとし、`Differences`、無ければ `BaseEncoding` でグリフの名前にして、`CharProcs` から手続きを引く。
名前が無いコードと、名前が `CharProcs` に無いコードは、何も描かずに送りだけを進める。

字送りは、`Widths`（範囲の外は `FontDescriptor` の `MissingWidth`、無ければ 0）に `FontMatrix` の第 1 成分を掛け、文字の大きさを掛けたものとし、手続きの `d0` と `d1` の `wx` は使わない。
`Tc`、`Tw`、`Tz` は、ほかの単純フォントと同じく字送りに加えて掛ける。

グリフを描くときは、`q` をして、CTM を `FontMatrix × [Tfs·Th 0 0 Tfs 0 Ts] × Tm × CTM` にし、手続きを実行して `Q` をする。
手続きの中で `q` と `Q` が釣り合わなければ `unbalanced q in a Type3 glyph` のエラーにする。
手続きは、文字のオブジェクトの外（ページの直下と同じ位置）の内容として解析する。
そのため、手続きの中ではパスの演算子と `Do` を使え、`BT` から `ET` は手続きの中の別の文字のオブジェクトになる。
手続きの演算子は、フォントのキャッシュにグリフの名前ごとに一度だけ解析して持ち、画素は描くたびに求める。

手続きの最初の演算子は `d0 wx wy` か `d1 wx wy llx lly urx ury` でなければならず、どちらでもなければ `Type3 glyph without d0 or d1` のエラーにする。
`d0` のグリフは、手続きの中の色の演算子を使う。
`d1` のグリフは、手続きの中の色の演算子（`g G rg RG k K cs CS sc SC scn`）を読み飛ばし、今の塗りの色と線の色で描く。`d1` のグリフの手続きの中で `Do` かインライン画像で置く画像は、`ImageMask true` のもの（ステンシルマスク）だけを[ステンシルマスク](#ステンシルマスク)の規則で今の塗りの色で塗り、ほかは読み飛ばす（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。
`d1` の `llx lly urx ury` でグリフを切り抜くことはしない。

手続きは、フォントの `Resources` があればそれを、無ければフォントを使う内容（ページか Form）の資源を使う。
手続きの中で Type3 フォントを使う入れ子は 8 段までとし、9 段目で `Type3 fonts nested too deeply` のエラーにする。

`Tr` が 0、1、2、4、5、6 なら手続きを実行し、3 と 7 なら実行しない。
クリップに足す描き方（4〜7）でも、Type3 のグリフはクリップに足さない。
そのため、Type3 フォントだけで文字のクリップを作る文字のオブジェクトは、クリップを掛けない。ほかのフォントと混ぜれば、クリップはほかのフォントのグリフだけになる。

## 画像と図版

画像と図版（Form XObject）は、中身を復号し、解釈して描く（[ADR 0027](adr/0027-images-and-figures.md)）。
範囲の外の画像と Form は、出力前の検査でエラーにする。
`Do` の名前は、ページか Form の `Resources` の `XObject` から引く。
`Subtype` が `PS` の XObject は、内容を復号せず、画素や描画の状態を変えずに次の演算子へ進む（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
対応する `Subtype` は `Image`、`Form`、`PS` であり、ほかの値は `unsupported XObject Subtype <値>` のエラーにする。
画像と Form のエラーは、`page <番号>: object <XObject のオブジェクトの番号>: <内容>` の形で示す。

### Form XObject

- `Do` の Form は、`q`、`Matrix`（省略時は単位行列）を CTM に掛ける、`BBox` の矩形で切り抜く、内容を解釈する、`Q` の順に描く（ISO 32000-1 の 8.10.1）。グラフィックスの状態は `Do` のときのものを受け継ぎ、`Do` の後に戻る。
- 内容は、ページの内容と同じ規則で読む。名前は Form の `Resources` から引く。省略時は、PDF 1.x では Form を置いたページの資源を使い、PDF 2.0 以降では空の辞書を使う。入れ子でも PDF 1.x の参照先はページである（[ADR 0039](adr/0039-render-page-boxes-and-resolve-form-resources.md)）。
- `BBox` のない Form は `a form without a BBox`、6 個の数でない `Matrix` は `malformed Matrix <値>` のエラーにする。
- Form の中では、`Do` で画像と Form を置ける。入れ子は、ページを 0 段目として 8 段までとし、9 段目の Form は `forms nested deeper than 8` のエラーにする。自身を置く Form も、このエラーで止まる。
- Form の文字はページと同じ演算子で描く。文字には Form の `Matrix` と `BBox` のクリップを適用する。呼び出し前に選んだフォントと文字の状態を受け継ぎ、Form 内の `Tf` の名前は Form に適用される資源から引く。`Do` から戻るときは、呼び出し元のフォント、文字の状態、クリップを復元する（[ADR 0041](adr/0041-render-text-in-form-xobjects.md)）。
- `OC` を持つ Form は、[オプショナルコンテンツ](#オプショナルコンテンツ)の規則で見えなければ、内容を解釈して検査し、塗らない（[ADR 0074](adr/0074-optional-content.md)）。
- `Group` の `S` が `Transparency` の Form は、[透明](#透明)の規則で透明グループとして描く（[ADR 0073](adr/0073-transparency-groups-soft-masks-and-blend-modes.md)）。`S` がほかの値の `Group` は読み飛ばす。辞書でない `Group` は `malformed Group <値>` のエラーにする。
- `Ref` を持つ Form は `unsupported Ref <値>`、`FormType` が 1 でない Form は `unsupported FormType <値>` のエラーにする。
- Form の内容のエラーは、`offset` に Form の内容の中のバイトの位置を示す。
- `BBox` の切り抜きは、ほかの切り抜きと同じく、塗りの覆いで縁をアンチエイリアスする。面積が 0 の `BBox` の Form は何も描かない。製版では、[製版で塗る画素](#製版で塗る画素)の規則で切り抜くので、面積が 0 の `BBox` は 1 画素の線か点の範囲を残す。

### 画像の XObject

- 読む辞書の項目は、`Width`、`Height`、`BitsPerComponent`、`ColorSpace`、`Filter`、`DecodeParms`、`Decode`、`SMask`、`Mask`、`ImageMask`、`Intent` である。`Type`、`Subtype`、`Length`、`Interpolate`、`SMaskInData`（`JPXDecode` のほか）、`Alternates`、`Name`、`StructParent`、`ID`、`OPI`、`Metadata`、`Measure`、`PtData`、`AF` は読み飛ばす（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。`Interpolate` が `true` でも、`false` と同じ補間で同じ画素に描く。`OC` は、[オプショナルコンテンツ](#オプショナルコンテンツ)の規則で見えなければ、画像を復号して検査し、`Do` で描かない（[ADR 0074](adr/0074-optional-content.md)）。ほかの項目は `unsupported <キー> <値>` のエラーにする。
- `Width` と `Height` は正の整数とする。`Width × Height × 成分の数` は 2^26 以下とし、超えれば標本を読む前に `image larger than 67108864 samples` のエラーにする。
- バイト列のフィルタと予測子はほかの PDF ストリームと同じ規則で読む。`DCTDecode` は最後の段に置ける。`JPXDecode` も最後の段に置け、辞書は [JPEG 2000](#jpeg-2000) の規則で読む（[ADR 0071](adr/0071-jpx-decoder.md)）。`JBIG2Decode` も最後の段に置け、標本は [JBIG2](#jbig2) の規則で読む（[ADR 0070](adr/0070-jbig2-decoder.md)）。JPEG より前の段はバイト列を復号する（[ADR 0035](adr/0035-decode-pdf-filter-chains.md)）。
- 色空間は、[色](#色) の節の色空間のどれでもよい（[ADR 0065](adr/0065-color-spaces-and-pdf-functions.md)）。`Pattern` とほかの色空間は `unsupported ColorSpace <値>` のエラーにする。`Indexed` の表は、[色](#色) の節と同じ規則で読む。`hival` は 0 から 255 とする。
- `BitsPerComponent` は、JPEG 以外なら、どの色空間でも 1、2、4、8、16 とする（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。`DCTDecode` なら JPEG の SOF の精度と同じ 2、4、8、12、16 のどれかとする。ほかの値は `unsupported BitsPerComponent <値>` のエラーにする。
- JPEG 以外の復号済み標本は、行ごとに `ceil(Width × 成分の数 × BitsPerComponent / 8)` バイトを取り、行の端はバイトの境目にそろえる（ISO 32000-1 の 8.9.3）。標本のバイト数は `Height` 行の分と等しくなければならない。
- `b` ビットの標本 `v` は `div_round(v × 255, 2^b − 1)` で 0 から 255 にする（16 ビットは `div_round(v × 255, 65535)`）。JPEG の標本は、色の変換の後の 8 ビットの値をそのまま使う。
- `Decode` は、成分ごとに数の組 `[Dmin Dmax]` を取り、組の数が成分の数と合わなければ `unsupported Decode <配列>` のエラーにする（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。デバイス色空間では、8 ビットにした成分 `c` を `Dmin × 255 + c × (Dmax − Dmin)` にし、最も近い整数に丸めて（同じ近さなら偶数）0 から 255 に切り詰める。既定の `[0 1]` は `c` を変えず、`[1 0]` は `255 − c` にする。`Indexed` では、標本 `v` を `Dmin + v × (Dmax − Dmin) / (2^b − 1)` の最も近い整数（同じ近さなら偶数）の番号にする。`[0 hival]` と `[0 2^b − 1]` は標本をそのまま番号にする。CIE、`ICCBased`、Separation、DeviceN では、8 ビットの成分を `[Dmin Dmax]` に線形に写す。`Decode` が無ければ、各成分の既定の範囲に写す。
- 8 ビットにした成分は、[色](#色) の変換で RGB にする。DeviceGray の `v` は `(v, v, v)`、DeviceRGB はそのまま、DeviceCMYK は 0 から 255 のまま `R = 255 − min(255, C + K)` に入れる。`Indexed` は、標本の番号で表を引いた色にする。0 より小さい番号と `hival` を超える番号は `index <番号> out of range of an Indexed color space of hival <hival>` のエラーにする。CIE、`ICCBased`、Separation、DeviceN は、写した値を変換し、同じ標本の色を一度だけ求める。求めた色は、画像ごとに 2^16 組まで覚え、それを超えた組は毎回求める（[ADR 0066](adr/0066-icc-color-management-and-rendering-intents.md)）。`ICCBased` と、それを基や代替に持つ色空間の画像は、画像の `Intent` があればそのインテントで、無ければ `Do` の時点のインテントで変換する。黒点の補正は `Do` の時点のものを使う。色材の名前がどれも `None` の色空間の画像は、何も描かない。
- `SMask` は、`ColorSpace` が `DeviceGray`、`BitsPerComponent` が 1、2、4、8、16 の画像を認める（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。標本は画像と同じ式で 8 ビットにし、`Decode` を画像の DeviceGray と同じ規則で掛けて不透明度にする。バイト列のフィルタは画像と同じ規則で読む。`ColorSpace` のほかの値は `unsupported ColorSpace <値> of an SMask`、`DCTDecode` は `unsupported Filter DCTDecode of an SMask`、`JPXDecode` は `unsupported Filter JPXDecode of an SMask` のエラーにする。`SMask` の大きさは、画像と違ってよい。`SMask` のエラーは、`SMask` のオブジェクトの番号で示す。
- `SMask` の `Matte` は、画像の色空間の成分の数の数の配列とする。配列でなければ `unsupported Matte <値>`、数が成分の数と違えば `Matte of <数> components for an image of <成分の数>`、`Indexed` の画像では `unsupported Matte of an Indexed image` のエラーにする。`Matte` があれば、8 ビットにして `Decode` を掛けた成分 `c'` を、その標本の不透明度 `α`（`SMask` の大きさが違えば下の表の値）で `c = m + (c' − m) × 255 / α` に戻してから色に変換する（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。`m` は `Matte` の値を成分の範囲（デバイス色空間では `[0 1]`）の 8 ビットに写したものである。計算は整数で、最も近い整数に丸め（同じ近さなら偶数）、0 から 255 に切り詰める。`α` が 0 なら色は `m` とする。
- `Mask` が配列なら色キーのマスクとし、成分の数の 2 倍の整数 `[min0 max0 …]` を取る（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。`Decode` を掛ける前の標本の値（JPEG は 8 ビットの値、`Indexed` は番号）の各成分が、両端を含めて範囲の中にある標本を透明（不透明度 0）にし、ほかを不透明にする。長さの違う配列と整数でない要素は `unsupported Mask <値>` のエラーにする。
- `Mask` がストリームなら明示のマスクとし、[ステンシルマスク](#ステンシルマスク)と同じ規則で読む。ステンシルマスクが塗る標本を不透明度 255、ほかを 0 として、`SMask` と同じ規則（大きさが違えば下の表）で描く（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。`ImageMask` が `true` でないストリームは `a Mask whose ImageMask is not true: <値>` のエラーにする。`Mask` のエラーは、`Mask` のオブジェクトの番号で示す。
- `SMask` と `Mask` を両方持つ画像は、`SMask` を使い、`Mask` を読まない（ISO 32000-2 の 8.9.6.1）。

### ステンシルマスク

`ImageMask` が `true` の画像は、ステンシルマスクとして描く（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。

- 読む辞書の項目は、`Width`、`Height`、`ImageMask`、`BitsPerComponent`、`Decode`、`Filter`、`DecodeParms` である。`Type`、`Subtype`、`Length`、`Interpolate`、`Intent` と、画像の XObject で読み飛ばす項目は読み飛ばす。`OC` は画像の XObject と同じく読む。ほかの項目は `unsupported <キー> <値>` のエラーにする。
- `BitsPerComponent` は省略か 1 とし、ほかの値は `unsupported BitsPerComponent <値>` のエラーにする。標本は 1 ビットで、行の端はバイトの境目にそろえる。
- `Decode` が省略か `[0 1]` なら標本 0 を、`[1 0]` なら標本 1 を塗る。ほかの配列は `unsupported Decode <配列>` のエラーにする。
- `DCTDecode` は `unsupported Filter DCTDecode of a stencil mask`、`JPXDecode` は `unsupported ImageMask with JPXDecode` のエラーにする。
- 塗る標本を不透明度 255、ほかを 0 とし、画素の中心で `SMask` と同じ双線形の補間をした値を覆いとする。画像の単位正方形の覆いとクリップに、この覆いを掛け、今の塗りの色で塗る。塗りの色はどの色空間の色でもよく、パターンなら[パターン](#パターン)の規則で塗る。透明の規則は塗りと同じとする。

### インライン画像

`BI`、`ID`、`EI` のインライン画像は、画像の XObject と同じ規則で描く（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。

- `BI` から `ID` までは、名前と値の組の辞書とする。略した名前（`W`、`H`、`BPC`、`CS`、`F`、`DP`、`D`、`IM`、`I`、`L`）は、それぞれ `Width`、`Height`、`BitsPerComponent`、`ColorSpace`、`Filter`、`DecodeParms`、`Decode`、`ImageMask`、`Interpolate`、`Length` に直す。`ColorSpace` の値（配列の中を含む）の `G`、`RGB`、`CMYK`、`I` は `DeviceGray`、`DeviceRGB`、`DeviceCMYK`、`Indexed` に、`Filter` の値の `AHx`、`A85`、`LZW`、`Fl`、`RL`、`CCF`、`DCT` はそれぞれのフィルタの名前に直す。
- `ColorSpace` の名前がデバイス色空間の名前でなければ、内容に適用される資源の `ColorSpace` から引く。無ければ `no color space <名前> in the resources` のエラーにする。
- `ID` の後の空白の文字 1 つの次からがデータである。データの終わりは次の順で決める。
  1. `Length` があれば、その長さとする。
  2. フィルタがあれば、最初のフィルタのデータの終わりとする。`ASCIIHexDecode` は `>`、`ASCII85Decode` は `~>`、`RunLengthDecode` は 128、`LZWDecode` は EOD の符号（最後のバイトを含む）、`FlateDecode` は zlib の流れの Adler-32 の後、`DCTDecode` は EOI の印の後、`CCITTFaxDecode` は復号の読んだバイトの後である。`ASCIIHexDecode`、`ASCII85Decode`、`RunLengthDecode` の終わりが無ければ `<フィルタ> data without its end` のエラーにし、ほかのフィルタはそれぞれの復号のエラーにする。`JPXDecode` と `JBIG2Decode` は `unsupported Filter <名前> of an inline image` のエラーにする。
  3. フィルタが無ければ、`ceil(Width × 成分の数 × BitsPerComponent / 8) × Height` バイトとする（`ImageMask` が `true` なら成分 1、1 ビット）。
- データは 2^20 バイトまでとし、超えれば `inline image too large (over 1048576 bytes)` のエラーにする。
- データの終わりの後は、任意の空白、`EI`、空白か区切りの文字か内容の終わり、の順でなければならない。違えば `malformed inline image` のエラーにする。`ID` の後に空白が無いときと、`BI` から `ID` までに名前と値の組でないものがあるときも同じエラーにする。`BI` の前に被演算子があれば `wrong operands of BI` のエラーにする。
- インライン画像は、`Do` と同じく、ページの記述の水準にだけ置ける。画像のキャッシュには入れない。

### JPEG

`DCTDecode` の標本は、自前の JPEG の復号器で読む（[ADR 0027](adr/0027-images-and-figures.md)）。

- ベースライン（SOF0）、拡張の順次（SOF1、ハフマン符号、8 ビットと 12 ビット）、プログレッシブ（SOF2、8 ビットと 12 ビット）を読む。算術符号の順次（SOF9）とプログレッシブ（SOF10）も読む（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。算術符号は ISO/IEC 10918-1 の付録 D の QM-coder で、DAC の条件づけ（既定は DC の `L` 0 と `U` 1、AC の `Kx` 5）を読み、libjpeg の `jdarith.c` と同じ手順で係数を求める。成分の数は 1、3、4、標本化の係数は 1 から 4 とし、リスタートの間隔（DRI と RSTn）を読む。
- ハフマン符号の可逆（SOF3）と算術符号の可逆（SOF11）を同じ範囲で読む（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)、[ADR 0085](adr/0085-decode-jpeg-sof11-with-a-test-encoder.md)）。精度は 2 から 16、標本化の係数はどの成分も 1 とし、ほかは `unsupported JPEG lossless frame with sampling factors over 1` のエラーにする。予測子 1〜7 と点変換を ISO/IEC 10918-1 の付録 H のとおりに読み、標本は 2^16 を法として求める。リスタートの間隔は行の数の倍でなければならず、違えば `unsupported JPEG lossless restart interval that is not a number of rows` のエラーにする。点変換で左にずらした標本を `2^精度 − 1` までに切り詰め、色の変換の後に `div_round(v × 255, 2^精度 − 1)` で 8 ビットにする。
- 階層 JPEG は、8 ビットの 1、3、4 成分について、基準フレーム（SOF0、SOF1、SOF2、SOF3、SOF9、SOF10、SOF11）と差分フレーム（SOF5、SOF6、SOF7、SOF13、SOF14、SOF15）を読む（[ADR 0106](adr/0106-decode-hierarchical-jpeg.md)、[ADR 0115](adr/0115-decode-multicomponent-hierarchical-jpeg.md)、[ADR 0129](adr/0129-decode-remaining-hierarchical-jpeg-frames.md)）。DHP で完成画像の寸法と成分を決め、後続のフレームは DHP と同じ成分数、成分 ID、順序、サンプリング係数を持つ。EXP が指定した軸を水平、垂直の順に展開する。元の画素の間は切り捨て平均とし、右端と下端は端の画素を複製する。差分 DCT フレーム（SOF5、SOF6、SOF13、SOF14）の DC 値は直接読み、レベルシフトを省いた IDCT の結果を 2^16 を法として成分ごとに前段の画素に加える。差分可逆フレーム（SOF7、SOF15）は空間予測子を 0（`Ss = 0`）として復号した符号付き 16 ビット差分を点変換で左シフトし、同じく 2^16 を法として前段の画素に加える。可逆フレーム（SOF3、SOF7、SOF11、SOF15）のサンプリング係数は 1×1 に限る。最終フレームの各成分の標本を 0 から 255 に切り詰めたうえで、非階層 JPEG と共通の色差の補間と色の変換を行う。各フレームは既存の標本数上限および走査数上限に従い、8 ビット以外の精度や DHP 外の差分フレームは対応外のエラーにする。
- SOF の高さが 0 なら、最初の走査の後の DNL の印の高さを使う（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。最初の走査を読む前に、走査のデータの中の RST でない最初の印まで進み、それが DNL でなければ `corrupt JPEG data: no DNL marker after the first scan of a frame of height 0`、DNL の高さが 0 なら `corrupt JPEG data: DNL with height 0` のエラーにする。高さは 2^16 − 1 までである。高さのある SOF の後の DNL は `corrupt JPEG data: DNL marker in a frame with a height` のエラーにする。
- 逆 DCT は、libjpeg の `jidctint.c` の整数の式（`CONST_BITS` 13、`PASS1_BITS` は 8 ビットで 2、12 ビットで 1）と同じ計算で、標本を 0 から `2^精度 − 1` に切り詰める。色差の補間は、標本化が 2×1 と 2×2 の成分では `jdsample.c` の fancy upsampling と同じ式、ほかの比は標本の繰り返しとする。
- 色の変換は、APP14（Adobe）の `transform` が 1 なら YCbCr、2 なら YCCK、0 なら変換なしとする。APP14 がなければ、成分 3 は YCbCr、1 と 4 は変換なしとする。`transform` が 2 を超えれば、成分の数によらず `unsupported JPEG APP14 transform <t>` のエラーにする。成分 1 では、`transform` が 0、1、2 のどれでも変換をしない（[ADR 0031](adr/0031-corrections-to-image-range-and-app14.md)）。YCbCr から RGB への変換は、`jdcolor.c` の整数の表（`SCALEBITS` 16）と同じ式とする。YCCK は、YCbCr を RGB にした値を `2^精度 − 1` から引いて CMY とし、K はそのままとする。
- 12 ビットの標本は、色の変換の後に `div_round(v × 255, 4095)` で 8 ビットにする。可逆の標本は上の式で 8 ビットにする。
- 画像の辞書の `Width`、`Height`、`BitsPerComponent` が復号した JPEG の寸法と精度に合わなければ `<キー> <辞書の値> of the image does not match the JPEG frame (<SOF の値>)`、色空間の成分の数が SOF と合わなければ `the color space of the image has <n> components but the JPEG frame <m>` のエラーにする。
- 壊れた JPEG（途中で切れたもの、表のない符号など）は `corrupt JPEG data: <内容>` のエラーにする。Adobe の反転した CMYK の JPEG は、`Decode [1 0 1 0 1 0 1 0]` で反転してから CMYK の変換に入れる。

### JPEG 2000

`JPXDecode` の標本は、自前の JPEG 2000 の復号器で読む（[ADR 0071](adr/0071-jpx-decoder.md)）。
計算はすべて整数で行う。

- 符号は、`jP  ` の箱で始まる JP2 のファイルと、`FF4F` で始まる生の符号の流れを読む。箱は、`jp2h` の中の `colr`、`pclr`、`cmap`、`cdef` と、符号の流れの `jp2c` を読み、ほかの箱は読み飛ばす。
- 符号の流れは、ISO/IEC 15444-1 の第 1 部を読む。全ての進行の順（LRCP、RLCP、RPCL、PCRL、CPRL）と `POC`、タイル、区画（precinct）、コードブロックの分け方、コードブロックの形式（`BYPASS`、`RESET`、`TERMALL`、`VSC`、`PTERM`、`SEGMARK`）、`SOP` と `EPH`、`PPM` と `PPT`、最大のずらしの関心領域（`RGN`）を読む。復号するのは、最高の解像度と全ての質の層である。データが途中で切れたタイルは、そこまでのパケットで描く。
- 算術符号の復号器（MQ-coder）は、JBIG2 と共有する作りにする（[ADR 0070](adr/0070-jbig2-decoder.md)）。
- 可逆の 5/3 のウェーブレットは整数で行う。非可逆の 9/7 は、標本を Q16、持ち上げの定数を Q20 の固定小数点で行い、積は半分を足して切り捨てる。成分の変換は、可逆なら RCT、非可逆なら ICT（Q16 の固定小数点）とする。量子化は、なし、スカラーの導出、スカラーの明示を読む。
- 成分の精度は 1〜16 ビットとし、17 ビット以上は `unsupported JPEG 2000 precision <p>` のエラーにする。符号付きの成分は、符号なしの成分と同じく `2^(p − 1)` を足して 0 から `2^p − 1` にする。精度 `p` の標本は `div_round(v × 255, 2^p − 1)` で 8 ビットにする。
- `XRsiz`、`YRsiz` でサブサンプリングした成分は、画像の各標本の位置を覆う成分の標本（参照の格子の座標を `XRsiz` で割って切り捨てた番号）で広げる。
- 画像の辞書に `ColorSpace` があれば、それを使い、`colr` の箱を使わない。`ColorSpace` が `Indexed` なら、`pclr` の箱も使わず、成分の値をそのまま番号にする。`ColorSpace` が無ければ、`colr` の箱の列挙の色空間（sRGB、灰色、sYCC、CMYK）か、埋め込んだ ICC のプロファイルの色空間（`GRAY`、`RGB `、`CMYK`）で色空間を決め、どちらも無ければ色の成分の数（1 と 2 は灰色、3 は RGB、4 は CMYK）で決める。sYCC は RGB に変換してから描く。`pclr` の箱は、`cmap` の箱に従ってパレットとして引く。
- `cdef` の箱があれば、色の成分を関連の番号の順に並べ、関連が 0 の不透明度（種類 1 か 2）の成分を不透明度とする。色空間の成分の数より色の成分が少なければ `the color space of the image has <n> components but the JPEG 2000 image <m>` のエラーにする。多い分は使わない。
- `SMaskInData` が 1 なら、不透明度の成分を画像と同じ大きさの `SMask` として描く。2 なら、さらに色の各成分を 8 ビットで `min(255, div_round(c × 255, α))`（`α` が 0 なら 0）に戻す。不透明度の成分が無ければ、`SMaskInData` を 0 として描く。`SMaskInData` が 0 でなく `SMask` もあれば `SMask with SMaskInData` のエラーにする。
- `BitsPerComponent` と `Decode` は読み飛ばす。`ImageMask` が `true` なら `unsupported ImageMask with JPXDecode` のエラーにする。ほかの項目は[画像の XObject](#画像の-xobject)と同じく読み、`SMask` も不透明度の成分も無ければ `Mask` を読む。色キーのマスクは、符号の流れの標本の値で比べる（[ADR 0068](adr/0068-inline-images-masks-and-remaining-image-forms.md)）。辞書の `Width`、`Height` が符号の流れの画像と合わなければ `<キー> <辞書の値> of the image does not match the JPEG 2000 image (<符号の値>)` のエラーにする。
- 画像の幅と高さは 2^16 まで、タイルの数は 2^16 まで、コードブロックの数は区画（precinct）の数と合わせて 2^22 までとし、超えれば `JPEG 2000 image too large` のエラーにする。全ての成分の標本の数は 2^26 以下とし、超えれば標本を作る前に `image larger than 67108864 samples` のエラーにする。
- 第 2 部以降の拡張（`CAP`、`CPF`、`FF70` から `FF7F` の標記、`COD` の多成分の変換と任意のウェーブレット、第 2 部の形式の値）は `unsupported JPEG 2000 extension` のエラーにする。壊れた符号は `corrupt JPEG 2000 data: <内容>` のエラーにする。

復号器は、ISO/IEC 15444-4 の適合の試験の符号の流れと参照の画像で確かめる（[ADR 0082](adr/0082-download-jpeg-2000-conformance-codestreams.md)）。
試験のファイルは、条件が JPEG 2000 の規格のほかの用途に権利を与えないので、リポジトリに置かない。
`scripts/fetch-jpx-conformance.sh` が、openjpeg-data の固定の commit から 73 本を取得し、`tests/fixtures/jpx/conformance.sha256` の SHA-256 で確かめて、`tests/fixtures/jpx/conformance/` に置く。
テスト `tests/jpx_conformance.rs` は、全体の解像度で復号して比べられる項目を比べる。

- クラス 1 の、p0_08 のほかの 22 本の全成分（p0_13 は第 0 から第 3 成分）を比べる。p0_08 は、解像度を下げる復号が要るので比べない。
- クラス 0 の参照とは比べず、取得もしない。クラス 0 の参照は、全体の解像度と全体の精度で復号した画像ではないものを含み、残りはクラス 1 の第 0 成分の参照と同じ標本だからである（[ADR 0084](adr/0084-drop-jpeg-2000-class-0-comparisons.md)）。
- 成分ごとに、幅、高さ、精度が参照の PGX と合い、標本の差の絶対値の最大（PEAK）と平均二乗誤差（MSE）が許容の値以下であれば通る。符号付きの参照は、`2^(p − 1)` を足してから比べる。MSE は千分の一を単位にした整数で比べる。
- クラス 1 の 22 本は、すべて通る。
- このテストは `#[ignore]` を付けており、通常の `cargo test` では走らない。CI の `rust (ubuntu-24.04)` は、ファイルを取得して必ず走らせ、ファイルが無ければ失敗する。

### JBIG2

`JBIG2Decode` の標本は、自前の JBIG2（ITU-T T.88）の復号器で読む（[ADR 0070](adr/0070-jbig2-decoder.md)）。
計算はすべて整数で行い、算術符号の復号器（MQ-coder）は JPEG 2000 と共有する。

- ストリームは、PDF に埋め込む形（ISO 32000-2 の 7.4.7）として読む。ファイルの頭を持たない、一つのページのセグメントの並びである。`DecodeParms` の `JBIG2Globals` のストリームがあれば、そのフィルタで復号したセグメントを先に読む。`DecodeParms` のほかの項目は `unsupported DecodeParms <キー> of JBIG2Decode` のエラーにする。
- 読むセグメントは、記号の辞書（0）、文字の領域（4、6、7）、パターンの辞書（16）、ハーフトーンの領域（20、22、23）、一般の領域（36、38、39）、一般の精細化の領域（40、42、43）、ページの情報（48）、ストライプの終わり（50）、表（53）である。記号の辞書と文字の領域は算術符号と Huffman の両方を、一般の領域はテンプレート 0〜3 の算術符号（TPGDON を含む）と MMR を読む。ページの終わり（49）、プロファイル（52）、終わり（51）、拡張（62）は読み飛ばす。ほかの型は `unsupported JBIG2 segment <型>` のエラーにする。領域の色の拡張のフラグは `unsupported JBIG2 colour extension`、一般の領域の `EXTTEMPLATE` は `unsupported JBIG2 extended template` のエラーにする。
- 中間の領域（4、20、36、40）は、後のセグメントの参照のために取っておく。直接の領域は、ページの画像に重ねる。重ねる演算子は、ページの情報の演算子の上書きのフラグが立っていれば領域の演算子（OR、AND、XOR、XNOR、REPLACE）、立っていなければページの既定の演算子とする。参照する領域の無い一般の精細化の領域は、ページの同じ位置を参照の画像とする。
- ページの高さが `0xFFFFFFFF` なら、ページはストライプの終わりと領域の下の端まで、既定の画素で伸びる。長さが `0xFFFFFFFF` のセグメントは、直接の一般の領域（38、39）だけを認め、算術符号なら `FFAC`、MMR なら `0000` と領域の行の数が続く所までを長さとする。
- JBIG2 の画素は 1 が黒である。出力はページの画像の各バイトを反転し、DeviceGray の標本の 0 が黒になるようにする。行はバイトの境目にそろえる。
- 記号の辞書と文字の領域の記号の数、パターンの数は 2^20 まで、記号一つは 2^24 画素まで、参照をたどるセグメントの鎖の長さは 2^16 までとする。ページのほかの画像（記号、領域、パターン、置いた記号）のバイト数の合計は 2^26 までとする。ページの画像は 2^26 バイトまでとする。これらを超えれば、確保の前に `JBIG2 data too large` のエラーにする。ページの画像が呼び出し側の伸長の上限（画像の標本のバイト数）を超えれば、ほかの段と同じ `decoded data larger than <上限> bytes` のエラーにする（[ADR 0021](adr/0021-limits-on-hostile-input.md)）。
- 復号の一度の呼び出し（`JBIG2Globals` とストリームの両方）の仕事を一つの数で数え、すべての手続きで共有する（[ADR 0083](adr/0083-bound-jbig2-decoding-work.md)）。仕事には、算術符号の復号 1 回につき 1、一般の領域と精細化の領域の 1 行（予測で飛ばす行と幅 0 の行を含む）につき 1、MMR の一般の領域の高さ、画像を重ねるときの重ねる行の数 × (1 + 重ねる列の数)、ハーフトーンの格子のグレースケールの画像の復号とパターンを置くループのそれぞれに格子の高さ × (1 + 格子の幅) を足す。仕事の上限は、呼び出し側の上限（ページの画像のバイト数）を `limit` として `min(64 × limit + 2^20, 2^30)` である。足すと上限を超える仕事はせずに、`JBIG2 data too large` のエラーにする。参照するセグメントの記号を集めるときは、集めた数が 2^20 を超えた時点で同じエラーにする。
- 壊れたデータは `corrupt JBIG2 data: <内容>` のエラーにする。

### 画像を描く

- 画像は、画像の空間の単位正方形を CTM で写した平行四辺形を、塗りと同じ覆い（nonzero）で描く。縁のアンチエイリアスは、この覆いで決まる。製版では、覆いの代わりに[製版で塗る画素](#製版で塗る画素)の規則を使う。平行四辺形の四隅を装置の空間に写した面積が 0 のとき、または CTM の行列式が 0 のときは、何も描かない。
- 平行四辺形の中の各画素の色は、双線形の補間で求める。画素の中心 `(x + 1/2, y + 1/2)` を CTM の逆で画像の空間に写し、標本の単位の座標 `(u, v)` にする。標本 `(i, j)`（`j` は上の行から数える）の中心は `(i + 1/2, j + 1/2)` とする。逆の写像は、CTM の成分（Q32.32 の値）から有理数として厳密に求め、2^−16 標本の単位に切り捨てる。
- `u − 1/2` と `v − 1/2` の整数部（床）を `i0`、`j0`、端数を `fx`、`fy`（2^−16 単位）とし、四つの標本 `(i0, j0)`、`(i0 + 1, j0)`、`(i0, j0 + 1)`、`(i0 + 1, j0 + 1)` を、画像の縁の外は縁の標本に切り詰めて引く。
- 四つの標本の値 `s00`、`s10`、`s01`、`s11` の双線形の補間の値は、`(s00 · (2^16 − fx) + s10 · fx) · (2^16 − fy) + (s01 · (2^16 − fx) + s11 · fx) · fy` を 2^32 で割って丸めた値（同じ近さなら偶数）とする。
  この式の `w00 = (2^16 − fx)(2^16 − fy)`、`w10 = fx (2^16 − fy)`、`w01 = (2^16 − fx) fy`、`w11 = fx fy` を、補間の重みと呼ぶ（和は 2^32）。
- `SMask` の不透明度は、`SMask` の大きさで、その標本の双線形の補間の値とする。
- 標本 `(i, j)` の不透明度 `α(i, j)` は、`SMask` が画像と同じ大きさなら `SMask` の標本 `(i, j)` とし、`SMask` が無ければ 255 とする（[ADR 0061](adr/0061-interpolate-image-colors-weighted-by-opacity.md)）。
  `SMask` の大きさが画像と違えば、点 `((2i + 1) · MW / (2W), (2j + 1) · MH / (2H))` を 2^−16 標本の単位に切り捨て、そこでの `SMask` の補間の値を `α(i, j)` とする（`W`、`H` は画像の、`MW`、`MH` は `SMask` の幅と高さ）。
  この `α` の表は、画像を読んだときに一度だけ求め、画像と一緒に持つ。
- 画素の色（重ねる前の RGB）は、四つの標本の RGB に、補間の重みと `α` の積で重みを付けた平均とする（[ADR 0061](adr/0061-interpolate-image-colors-weighted-by-opacity.md)）。
  補間は 8 ビットの RGB にした後の標本で行う。
  成分ごとに、四つの標本について `N = Σ w · α · c` と `D = Σ w · α` を整数で求め、`N / D` を最も近い整数に丸めた値（同じ近さなら偶数）を色とする。
  途中の値は丸めない。
  四つの標本の `α` がどれも 255 なら、この値は RGB の各成分の双線形の補間の値に等しい。
  `D` が 0 の画素の色は、RGB の各成分の双線形の補間の値とする。
  不透明度が 0 の標本の RGB は、`D` が 0 でない画素の色に効かない。
- 画素の不透明度は、覆いに `SMask` の不透明度を `div_round(a × m, 255)` で掛け、さらに切り抜きを同じ式で掛けた値とし、`(c × a + p × (255 − a) + 127) / 255` で重ねる。
- 定数の不透明度、ブレンドモード、ソフトマスクを持つ画像と、透明グループの中の画像は、前の項の不透明度を覆いとして、[透明](#透明)の規則で合成する（[ADR 0073](adr/0073-transparency-groups-soft-masks-and-blend-modes.md)）。
- 画像は、塗りと同じく、平行四辺形のうちキャンバスの中の画素だけを求める。行の中の画素の座標は、行の最初の画素の値から 1 画素ごとの差分を厳密に足して進める。CTM の成分の絶対値が 2^57（Q32.32 の生の値）を超えれば `image outside the range of coordinates` のエラーにする（四隅が装置の空間に収まる CTM では起きない。`Do` で置く画像の四隅を写せなければ、先に `arithmetic overflow` のエラーになる。[ADR 0031](adr/0031-corrections-to-image-range-and-app14.md)）。

### 検査とキャッシュ

- 画像の復号の誤り（壊れた Flate の標本、壊れた JPEG と JPEG 2000、大きさの不一致、範囲の外の番号）は、描く前の検査で見つける。通常描画の画像は最後まですべて復号する。[代替表示の対象](#静的コンテンツの代替表示)では未対応のコーデックより前の復号段を検査する。
- 復号した画像は、`Session` の中で、オブジェクトの番号ごとに一度だけ作って共有する。
  共有の大きさは、標本（`SMask` の標本を含む）と標本の不透明度の表（[ADR 0061](adr/0061-interpolate-image-colors-weighted-by-opacity.md)）のバイトで 2^28 バイトまでとし、超える画像は置くたびに復号する。
  共有するかどうかで、出力は変わらない。
  `render_page` と `check_page` は、一つのページの中だけで共有する。

## 透明

定数の不透明度、ブレンドモード、ソフトマスク、透明グループを、ISO 32000-2 の 11 の基本の合成の式で合成する（[ADR 0073](adr/0073-transparency-groups-soft-masks-and-blend-modes.md)）。
合成の色空間は、いつも RGB（[色](#色)の規則で求めた RGB）である。
グループの `CS` は色空間として読んで検査し、合成には使わない。
ページの辞書の `Group` は読まず、ページの内容は不透明な白の背景に直に合成する。

### 合成の計算

- 成分と不透明度は 0 から 65535 の整数で持つ。積と商は整数で厳密に求め、最も近い値に丸める（同じ近さなら偶数）。
- 8 ビットの成分と覆いは `v × 257` で、`CA` と `ca` の数 `q` は `round(q × 65535)`（同じ近さなら偶数）で、この範囲にする。ページの画像に書くときは `div_round(v × 255, 65535)` で 8 ビットにする。
- 源と背景の合成は、`αr = αb + αs − αb · αs`、`Cr = (1 − αs/αr) · Cb + αs/αr · ((1 − αb) · Cs + αb · B(Cb, Cs))` とし、成分ごとに一度だけ丸める。ページの背景の不透明度は 1 である。そのため、ページの直下の `Normal` でないブレンドモードは白を背景として効く。
- 一つの画素の源の不透明度は、8 ビットの覆い（画像の `SMask` と切り抜きを掛けたもの）、ソフトマスク、定数の不透明度の順に、`div_round(a × b, 65535)` で掛ける。`AIS` が `true` なら、ソフトマスクと定数の不透明度を形（shape）にも掛ける。形は、knockout のグループと、グループの形に使う。
- 不透明な塗り（不透明度 1、`BM` が `Normal`、ソフトマスクなし）は、グループの外では[描画](#描画)の規則で描き、この計算を通さない。そのため、透明を使わない PDF の画素は変わらない。

### 不透明度とブレンドモード

- `CA` は線の、`ca` はほかの塗り（文字、画像、シェーディング、グループ）の定数の不透明度とする。
- 透明に合成する塗りは、塗りの演算子ごとに、一時の画像に色と覆いを描いてから、一度だけ合成する。同じ塗りが一つの画素を二度描けば、後の色を前の色の上に重ねる。
- `BM` は、分離型の `Normal`（`Compatible` を含む）、`Multiply`、`Screen`、`Overlay`、`Darken`、`Lighten`、`ColorDodge`、`ColorBurn`、`HardLight`、`SoftLight`、`Difference`、`Exclusion` と、非分離型の `Hue`、`Saturation`、`Color`、`Luminosity` を、ISO 32000-2 の 11.3.5 の式で求める。分離型の式は、`SoftLight` の平方根を除いて有理数で厳密に求め、一度だけ丸める。`SoftLight` の平方根は整数の平方根で 2^−16 の単位まで求める。非分離型の式は、成分を 2^−20 の単位に広げた整数で求める。どちらも、有理数の値と 1 以内で合う。
- `TK` が `true` なら、一つの文字のオブジェクト（`BT` から `ET`）のグリフを一つの一時の画像に描き（重なりは大きいほうの覆いとその色）、`ET` で一度だけ合成する。途中で不透明度、ブレンドモード、ソフトマスク、`AIS` が変われば、それまでのグリフを先に合成する。`false` なら、グリフの塗りと線を一つずつ合成する。Type3 のグリフの手続きの塗りは、一つずつ合成する。

### 透明グループ

- 透明グループの Form は、`BBox` の切り抜きの後のクリップの境界の箱の大きさの一時の画像に内容を描き、`Do` のときの `ca`、ブレンドモード、ソフトマスクで一つの塗りとして合成する。内容は、`CA`、`ca` が 1、`BM` が `Normal`、ソフトマスクなしで始める。
- `I`（isolated）が `true` なら、一時の画像を透明から始める。`false` なら、背景の色と不透明度を写して始め、合成の後に `C = Cn + (Cn − C0) · (α0/αg − α0)` で背景の寄与を除く（ISO 32000-2 の 11.4.8）。
- `K`（knockout）が `true` なら、グループの中の各塗りを、グループの初めの背景に対して合成し、前の塗りとは、その形の分だけ置き換える（ISO 32000-2 の 11.3.7.3）。
- isolated でも knockout でもなく、`ca` が 1、`BM` が `Normal`、ソフトマスクなしで置くグループは、knockout のグループの中でなければ、一時の画像を使わず、内容を直に描く。これは ISO 32000-2 の式と同じ結果になる。
- グループの入れ子は、ソフトマスクのグループを含めて 16 段までとし、超えれば `transparency groups nested too deeply` のエラーにする。ただし、Form の入れ子が 8 段までなので、Form のグループだけではこの上限に届かない。
- 一つのページで作る一時の画像（グループとソフトマスク）の画素の合計は、ページの画素の 16 倍までとし、超えれば `transparency groups too large` のエラーにする。この上限は画素を描くときに数え、描く前の検査では数えない。
- `I` と `K` の真偽値でない値は `malformed Group <項目> <値>` のエラーにする。

### ソフトマスク

- `gs` の `SMask` の辞書の `G` を、`gs` のときの CTM で、今のクリップの境界の箱の大きさの一時の画像に、透明グループとして一度だけ描く。マスクは、`gs` で別の `SMask` を設定するまで、`q` と `Q` に従って残る。箱の外のマスクの値は 0 とする。
- `S` が `Alpha` なら、描いた不透明度をマスクの値とする。`Luminosity` なら、`BC` の色で不透明に塗った背景の上に描いた色の輝度 `div_round(30 R + 59 G + 11 B, 100)` をマスクの値とする。ほかの `S` は `unsupported SMask S <値>`、`G` の無い辞書は `an SMask without a form G` のエラーにする。
- `BC` は、`G` のグループの `CS` の成分として RGB にする。`CS` が無ければ、成分の数（1、3、4）で `DeviceGray`、`DeviceRGB`、`DeviceCMYK` とみなし、ほかの数は `SMask BC of <n> components` のエラーにする。`BC` が無ければ黒とする。
- `TR` が関数（[関数](#関数)）なら、マスクの値を 0 から 1 の数にして通し、`round(q × 65535)` で戻す。入力と出力が一つずつでない関数は `an SMask TR of other than one input and output` のエラーにする。`Identity` は通さない。
- タイリングパターンのセルの内容は、セルの画像をページとして、同じ規則で合成する。

### 範囲の外

- RGB 描画では、グループの `CS` による合成の色空間の切り替えと、不透明度を持つ出力を扱わない。分版経路の隔離 CMYK Form は [ADR 0105](adr/0105-composite-isolated-cmyk-rip-groups.md) の範囲で合成し、オーバープリントと隔離グループの組み合わせは RIP 未対応とする。

## オプショナルコンテンツ

オプショナルコンテンツ（レイヤー）は、文書の既定の設定で見えない区間、Form、画像の画素を捨てる（[ADR 0074](adr/0074-optional-content.md)）。
見えるかどうかは、カタログの `OCProperties` の `D`（既定の設定）で決める。
`OCProperties` を持たない PDF は、オプショナルコンテンツの無い PDF と同じに描く。
`OCProperties` は、それを要る区間、Form、画像に初めて出会ったときに一度だけ読み、その誤りはそこでエラーにする。

- OCG の状態は、次の順に決める。後の段は前の段を上書きする。
  1. `OCProperties` の `OCGs` の全ての OCG に、`BaseState`（`ON`、`OFF`、`Unchanged`。既定と `Unchanged` は `ON`）を当てる。
  2. `ON` の配列の OCG を見せ、次に `OFF` の配列の OCG を隠す。
  3. `AS` の配列のうち、`Event` が `View` で `Category` に `View` を含む項目の OCG に、その OCG の `Usage` の `View` の `ViewState`（`ON` か `OFF`）を当てる。`Print` と `Export` の項目、`Zoom` の範疇は使わない。
- `Configs`、`RBGroups`、`Intent`、`Order`、`Locked` は使わない。`OCProperties` の状態に無い OCG は見える。
- OCG は、間接参照で同じかどうかを見分ける。直接の辞書の OCG は見える。
- `OCMD` は、`VE` があれば、その論理式（`And`、`Or`、`Not`）の値で決める。`VE` の配列の入れ子は 16 段までとし、17 段目は `optional content expression nested too deeply` のエラーにする。`VE` が無ければ、`OCGs`（一つの OCG か配列）の状態を `P`（`AllOn`、`AnyOn`、`AnyOff`、`AllOff`。既定は `AnyOn`）で合わせる。`OCGs` が空なら見える。
- `Type` が `OCG` でも `OCMD` でもない値は `malformed OC <値>`、決まりの外の `BaseState`、`ViewState`、`P`、`VE` は `malformed <キー> <値>` のエラーにする。null は見えるものとする。
- `BDC /OC /名前` は、資源の `Properties` から名前の OCG か `OCMD` を引く。名前が無ければ `no property list /<名前> in the resources` のエラーにする。属性が辞書の `BDC /OC` は、ほかのマーク付き区間と同じに扱う。
- 見えない区間では、対応する `EMC` まで、画素を塗る結果だけを捨てる。グラフィックス状態の演算子（`q`、`Q`、`cm`、色、`gs` など）は実行し、クリップ（`W n` など）は当てる。文字の演算子は、文字の行列と送りを更新し、グリフを塗らない。文字のクリップ（`Tr` 4〜7）にもグリフを足さない。区間の画素は、塗る演算子を `n` に、文字を `Tr 3` に置き換えた区間と同じになる。
- 見えない区間の中の区間、Form、画像は、それ自身の状態によらず見えない。見えない Form の中も同じである。
- 隠した内容も、見えるときと同じく読んで検査し、同じエラーにする。`Properties` の名前と `OC` の値は、見えない区間の中でも引いて検査する。
- [代替表示](#静的コンテンツの代替表示)は、見えない内容には描かない。
- 注釈の `OC` は、[注釈](#注釈)の外観を描くかどうかに使う。動的な注釈の `OC` は読まない。

## 注釈

ページを描いた後で、ページの `Annots` の注釈を配列の順に重ねる。`Subtype` が `RichMedia`、`3D`、`Screen`、`Movie`、`Sound` の動的な注釈には代替表示を描き、ほかの注釈には保存済みの外観を描く（[ADR 0042](adr/0042-mark-dynamic-annotation-regions.md)、[ADR 0076](adr/0076-stored-annotation-appearances.md)）。`mark` でページ全体を代替画像にした場合、代替表示も外観も描かない（[ADR 0053](adr/0053-mark-unrenderable-static-content.md)）。

- `F` の `Hidden`（2）または `NoView`（32）が立っていれば描かない。省略や整数を得られない場合は 0 を使う。`Rect` では、各軸の二つの値のうち、小さいほうを下限、大きいほうを上限にする。`Annots` の配列、注釈の辞書、`Rect` が得られないときは、該当する配列または注釈だけを読み飛ばす。
- どちらも、ページの初期 CTM（`--dpi` の倍率とページの回転を含む）で描く。ページの内容が変更した CTM、クリップ、グラフィックス状態は使わない。`F` の `NoZoom` と `NoRotate` は読まない。

### 動的な注釈の代替表示

動的な注釈の保存済みの外観、メディア、アクション、`OC` は解釈しない（[ADR 0042](adr/0042-mark-dynamic-annotation-regions.md)）。

- 正の面積を持たない `Rect` の注釈は描かない。
- ページの初期 CTM で `Rect` を装置の空間に写し、選択したページ範囲で切る。
- 矩形を不透明な RGB (224, 224, 224) で塗る。元の矩形の角を結ぶ二本の対角線は RGB (96, 96, 96)、幅 1 画素、butt の線端で描き、矩形と選択したページ範囲で切る。出力範囲に交差する注釈の座標の上限は、描画前に検査する。

### 保存済みの外観

動的でない注釈は、`AP` の `N`（通常の外観）のフォームを描く（[ADR 0076](adr/0076-stored-annotation-appearances.md)、ISO 32000-2 12.5.5）。外観を持たない注釈の外観は作らない。`Link` の枠、`NeedAppearances` に頼るフォームのフィールド、`AP` の無い `Highlight` などは描かない。

- 次の注釈は描かない。`Popup`。`Subtype` が ISO 32000-2 の注釈の種類の表に無く、`F` の `Invisible`（1）が立っているもの。`OC` が[オプショナルコンテンツ](#オプショナルコンテンツ)の規則で見えないもの。`AP` が辞書でないもの、`N` を持たないもの。
- `N` がストリームならそれを使う。`N` が辞書（状態ごとの外観）なら、注釈の `AS` の名前で引く。`AS` が無いか、引いた値がストリームでなければ描かない。`R`（ロールオーバー）と `D`（押した状態）の外観は使わない。カタログの `AcroForm` の `NeedAppearances` は読まない。
- 外観のフォームの `BBox` の四隅をフォームの `Matrix` で写し、その境界の箱を求める。箱の幅か高さが 0 なら描かない。箱を `Rect` に合わせる行列 `A`（軸ごとの伸縮と平行移動）を求め、ページの初期 CTM に `A` を掛けた CTM で、[Form XObject](#form-xobject) と同じ規則（`Matrix` を掛け、`BBox` でクリップする）で描く。
- 外観は、初期のグラフィックス状態から描き、選択したページ範囲で切る。外観の中の透明とオプショナルコンテンツは、ページの内容と同じ規則で描く。
- `OC` の誤り、外観の読み込みと描画の誤りは、ページの内容の誤りと同じにページのエラーにする。

## 色

画素は 8 ビットの RGB で、紙は白とする。デバイス色空間には ICC のプロファイルを使わず、文書の `OutputIntents` も使わない（[ADR 0005](adr/0005-device-colors-and-cmyk-conversion.md)、[ADR 0066](adr/0066-icc-color-management-and-rendering-intents.md)）。`ICCBased` の色空間だけを、プロファイルで sRGB に変換する（[ICC のプロファイル](#icc-のプロファイル)）。

- 色の成分は 0 から 1 に切り詰め、`round(x × 255)`（同じ近さなら偶数）で 0 から 255 にする。
- DeviceGray の `G` は `(G, G, G)` とする（ISO 32000-1 の 10.3.2）。
- DeviceCMYK は `R = 255 − min(255, C + K)`、`G = 255 − min(255, M + K)`、`B = 255 − min(255, Y + K)` とする（10.3.5）。
- RGB は、各成分を同じ `round(x × 255)` で 0 から 255 にする（[ADR 0027](adr/0027-images-and-figures.md)）。
- `ICCBased` の色空間は、ストリームの ICC のプロファイルで sRGB にする（[ADR 0066](adr/0066-icc-color-management-and-rendering-intents.md)、[ICC のプロファイル](#icc-のプロファイル)）。`Range` は読まない。ストリームに `N` が無ければ `an ICCBased color space without N`、`N` が 1、3、4 のほかの値なら `unsupported ICCBased with N <値>`、配列が `[/ICCBased ストリーム]` の形でなければ `malformed ICCBased color space` のエラーにする。
- 色空間は、デバイス色空間と `ICCBased` に加えて、CalGray、CalRGB、Lab、Indexed、Separation、DeviceN を読む（[ADR 0065](adr/0065-color-spaces-and-pdf-functions.md)）。変換は整数と固定小数点（Q32.32、途中は i128）だけで行い、最後に `round(x × 255)` で 8 ビットにする。
- CalGray は `A^Gamma` を `WhitePoint` の X、Y、Z に掛けて、CalRGB は各成分を `Gamma` の冪にしてから `Matrix` で、Lab は成分を `Range`（省略時は `[−100 100 −100 100]`）に切り詰めてから CIE の式で、XYZ にする。XYZ は、Bradford の順応で `WhitePoint` から D65 に写し、IEC 61966-2-1 の行列と階調で sRGB にする。`WhitePoint` は X と Z が正で Y が 1 でなければならない。`BlackPoint` は読み、使わない。
- Indexed は、塗り、線、画像のどれでも使える。基の色空間は Indexed と Pattern のほかのどれでもよい。`lookup` は文字列かストリームで、長さが `(hival + 1) × 基の色空間の成分の数` バイトでなければエラーにする。番号は丸めてから 0 から `hival` に切り詰める。
- Separation と DeviceN は、濃度を関数（後述）で代替の色空間の色にする。代替の色空間は、Indexed、Separation、DeviceN、Pattern のほかのどれでもよい。関数の入力の数が色材の数と、出力の数が代替の色空間の成分の数と違えばエラーにする。Separation の名前が `All` なら、代替の色空間によらず、`[0 1]` に切り詰めた濃度 `t` を灰色 `1 − t` で描く。名前が `None` の Separation と、色材の名前がどれも `None` の DeviceN は、何も描かない。DeviceN の属性の辞書（`Colorants`、`Process`、`MixingHints`）は使わない。
- `cs` は塗りの色空間を、`CS` は線の色空間を、組み込みのデバイス色空間か、`Pattern` か、資源の `ColorSpace` の色空間にする（[パターン](#パターン)）。`g/G`、`rg/RG`、`k/K` は色空間と色を同時に設定する。
- 資源の `ColorSpace` に `DefaultGray`、`DefaultRGB`、`DefaultCMYK` があれば、デバイス色の演算子と、デバイス色空間を名前で選ぶ `cs` と `CS` は、その色空間を代わりに使う（ISO 32000-2 8.6.5.6）。成分の数がデバイス色空間と違えば `<Default の名前> of <数> components` のエラーにする。画像とシェーディングのデバイス色空間には使わない。
- 資源の `ColorSpace` が間接参照なら、その辞書は、一つのページの描画と検査のそれぞれで、参照ごとに一度だけ解決する。
  解決した辞書と、`DefaultGray`、`DefaultRGB`、`DefaultCMYK` の色空間は、参照を鍵にして持ち、同じ参照を持つ Form を何度置いても解決しなおさない。
  `ColorSpace` が資源の中の直接の辞書なら、その辞書をそのまま使う。
  どちらでも、エラーと出力は同じである（[ADR 0057](adr/0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)）。
- `scn` は塗りの色を、`SCN` は線の色を、どの色空間でもその成分の数の数（1 個から 32 個）で指定する。`sc` と `SC` も同じだが、Separation と DeviceN では `unsupported <演算子> with a <Separation か DeviceN> color space` のエラーにする。成分の数が違えば `<演算子> with <数> components for a color space of <成分の数>` のエラーにする。
- 色空間を選んだ直後の色は、デバイス色空間では黒、`ICCBased` では各成分 0（CMYK のプロファイルでは `[0 0 0 1]`）をプロファイルで変換した色、CalGray と CalRGB では各成分 0、Lab では `[0 0 0]` を `Range` に切り詰めたもの、Indexed では 0、Separation と DeviceN では各成分 1 とする。色と色空間の初期値は DeviceGray の黒で、`q` と `Q` で保存と復元をする。

### ICC のプロファイル

`ICCBased` の色空間は、ストリームの ICC のプロファイルを読み、色を sRGB に変換する（[ADR 0066](adr/0066-icc-color-management-and-rendering-intents.md)）。
プロファイルは、ストリームへの参照ごとに文書の中で一度だけ読み、変換を作って、ページと検査と描画で共有する。
変換は整数と固定小数点（Q32.32、途中は i128）だけで行い、同じ色と同じプロファイルとインテントには、どの機械でも同じ RGB を返す。

- 読むのは ICC.1 の版 2 から 4 のプロファイルである。データの色空間は Gray、RGB、CMYK、Lab で、その成分の数は `N` と同じでなければならない。PCS は XYZ と Lab を読む。
- 変換には、入力の向きのタグ `A2B0`、`A2B1`、`A2B2`（`lut8Type`、`lut16Type`、`lutAtoBType`）、RGB の行列と TRC（`rXYZ`、`gXYZ`、`bXYZ`、`rTRC`、`gTRC`、`bTRC`）、灰色の TRC（`kTRC`）を使う。曲線は `curveType`（表と冪）と `parametricCurveType`（関数の型 0 から 4）を読む。曲線の表と CLUT は多重線形補間し、CLUT は入力を一つずつ補間する。`lut8Type` と `lut16Type` の行列は、入力が XYZ のときだけ使うものなので使わない。`B2A` のタグは使わない。
- Lab の PCS は、`lut16Type` では版 2 の 16 ビットの符号化で、ほかでは版 4 の符号化で読む。XYZ の PCS は、`0x8000` を 1 とする。Lab の色空間のプロファイルの成分は `L*`（0 から 100）、`a*`、`b*`（−128 から 127）で、画像の既定の `Decode` もこの範囲とする。
- レンダリングインテントでタグを選ぶ。`Perceptual` は `A2B0`、`RelativeColorimetric` と `AbsoluteColorimetric` は `A2B1`、`Saturation` は `A2B2` を使う。そのタグが無ければ `A2B0` を、それも無ければ行列と TRC か灰色の TRC を使う。
- `AbsoluteColorimetric` は、PCS の XYZ の各成分に、媒体の白（`wtpt`）の成分と D50 の成分の比を掛ける。`wtpt` が無いプロファイルと、版 2 の表示装置のプロファイル（クラス `mntr`）の媒体の白は D50 とする。`chad` は、`sf32` の 9 個の数であることだけを確かめる。
- 黒点の補正（`UseBlackPtComp` の `ON`）は、`AbsoluteColorimetric` のほかのインテントで、PCS の XYZ を `(XYZ − b × D50) / (1 − b)` にする。`b` はプロファイルの黒点の Y で、選んだタグで最も暗い色（灰色と RGB と Lab は各成分 0、CMYK は各成分 1）を変換した Y とし、`L* = 50` より明るければ 0 とする。
- PCS の XYZ は、Bradford の順応で D50（ICC.1 の `0.9642 1 0.8249`）から D65 に写し、IEC 61966-2-1 の行列で線形の sRGB にする。8 ビットの値 `k` は、線形の値が、`(j + 1/2) / 255`（`j` は 0 から 254）を sRGB の階調で線形に戻した値の、いくつ以上かで決める。
- レンダリングインテントと黒点の補正は、色を設定した後で変えても、それより後の塗りと線に効く。`ICCBased` を基に持つ Indexed と、代替に持つ Separation と DeviceN の色も同じである。
- プロファイルが読めないとき、すなわち伸長できない、2^24 バイトを超える、ヘッダーかタグが壊れている、上のタグをどれも持たない、色空間の成分の数が `N` と違う、CLUT の格子点が 2^24 個を超えるときは、エラーにしない。`Alternate` が読めて成分の数が `N` と同じなら、それで描く。そうでなければ、`N` が 1 なら DeviceGray、3 なら RGB、4 なら DeviceCMYK と同じ変換で描く。
- 読めないプロファイルは、CLI が警告 `unreadable ICC profile in object <番号>` を[コマンド](#コマンド)の形で書く。ライブラリと wasm は、この警告を返さない。

### 関数

関数は、Separation と DeviceN の変換と、シェーディングの色に使う（[ADR 0065](adr/0065-color-spaces-and-pdf-functions.md)）。入力を `Domain` に、出力を `Range` に切り詰める。数はすべて Q32.32 の固定小数点で持つ。

- 型 0（標本）は、`Size`、`BitsPerSample`（1、2、4、8、12、16、24、32）、`Encode`、`Decode` を読み、多重線形補間する。`Order 3` は 1 と同じに扱う。
- 型 2（指数）は、`C0 + x^N × (C1 − C0)` を求める。`N` は整数でなくてもよい。
- 型 3（区間）は、`Bounds` で区間を選び、境界では後ろの区間を選び、`Encode` で写した値を下の関数に渡す。
- 型 4（PostScript の計算機）は、ISO 32000-1 の 7.10.5 の演算子をすべて読み、整数と実数を区別せずに固定小数点の数と真偽値で計算する。`cvi` は 0 に向けて切り捨て、`idiv` と `mod` は被演算子を整数に切り捨ててから行う。0 での割り算と、負の数の対数のように値の無い演算は `undefined result in a PostScript function` のエラーにする。
- 冪、指数、対数、平方根、三角関数は、クレートの中の固定小数点の関数で求め、結果を 2^−32 の単位に丸める。
- 関数の入れ子は葉を含めて 8 段まで、型 4 の演算は一つの呼び出しで 2^16 個まで、型 0 の標本は 2^24 個までとし、超えれば `function too complex` のエラーにする。同じ間接参照の関数は、一つのページの描画で一度だけ読む。

## 決定性

同じ入力と同じオプションから、x86-64 と aarch64、Linux と macOS で、バイト単位で同じ出力を出す（[ADR 0001](adr/0001-scope-golem-contract-and-determinism.md)）。
ただし、この約束は、システムフォントを使わない入力に限る。システムフォントは機械ごとに違うので、[システムフォントによる代替](#システムフォントによる代替)で描いた出力は、機械によって違いうる。そのとき CLI は `output depends on the system fonts of this machine` の警告を書く（[ADR 0078](adr/0078-substitute-system-fonts.md)）。同じディレクトリの中身と同じ入力には、同じフォントを選び、同じ出力を出す。

- 入力から画素までの経路で、浮動小数点数を使わない。CI は `src/` に `f32` と `f64` がないことを `scripts/ci/check-no-float.sh` で確かめる。
- 実数と行列の要素は Q32.32（符号付き 64 ビットの整数、小数部 32 ビット）で表す。
- 十進の数の文字列は、桁数によらず正確に、最も近い Q32.32 の値に丸める（同じ近さなら偶数）。整数部の絶対値は 2^31 未満とし、超えればエラーにする。
- 掛け算、割り算、行列の積と点の変換は、128 ビットの整数で計算してから一度だけ丸める（最近接の偶数への丸め）。平方根は切り捨てる。
- 桁あふれはエラーにする。黙って折り返さない。

速さの記録は `docs/benchmarks/` に置く（[2026-10-27-parallel-render.md](benchmarks/2026-10-27-parallel-render.md)、[2026-10-27-speed-up.md](benchmarks/2026-10-27-speed-up.md)、[2026-10-27-musl-threads.md](benchmarks/2026-10-27-musl-threads.md)、[2026-11-05-thread-workspaces.md](benchmarks/2026-11-05-thread-workspaces.md)、[2026-11-05-faster-png-render-and-decoding.md](benchmarks/2026-11-05-faster-png-render-and-decoding.md)）。フォントとグリフのアウトラインの使い回しなど、出力のバイト列を変えない高速化は、仕様の振る舞いを変えない（[ADR 0011](adr/0011-speed-up-without-changing-bytes.md)）。

musl のメモリ割り当ては一つの錠で守られ、割り当てのたびにスレッドが待ち合う。
そこで、ページの検査と描画の割り当ての回数は、グリフ、線分、曲線の数に比例させない（[ADR 0013](adr/0013-fewer-allocations-for-musl-threads.md)）。

- パスは、すべての点を一つの `Vec` に入れ、グリフのパス、線の多角形、塗りの作業用の場所（`raster::Scratch`）は、ページを描く間は使い回す。
- 内容のストリームの字句のキーワードと、`#` のない名前は、元のバイト列のスライスとして扱う。演算子 `cs`、`Tf`、`Do` の名前も、内容のバイト列を借りる。
- `shem render` の PPM は、画素を間に別の `Vec` を作らずにファイルへ書く。
- 結合テスト `tests/allocations.rs` が、同じグリフの 101 個と 1 個の割り当ての差がグリフあたり 4 回以下であることと、長方形、線分、曲線の数に比例しないことを確かめる。
- 結合テスト `tests/golden.rs` が（比べる手順は `tests/common/images.rs`、[ADR 0058](adr/0058-record-later-changes-and-number-acceptance-tests.md)）、Golem の kanikosen の fixture のすべてのページを 72 dpi と 150 dpi で描き、PNG と PPM のバイト列が v0.1.0-rc2 と同じであることを確かめる。
- 速さは、手動で起動するワークフロー Benchmark（`.github/workflows/benchmark.yml`）で、x86-64 の musl のビルドを ubuntu-24.04 で測る。

その後、残った割り当てと、スレッドの数によらない CPU の時間を減らした（[ADR 0014](adr/0014-thread-workspaces-and-faster-check-and-fill.md)）。どれも出力のバイト列とエラーを変えない。

- 字句は、16 進の文字列をスライスのまま返し、`Tj` の文字列は描くときに解きながら読む。
- CFF の charstring の引数のスタックは長さ 48 の固定の配列で、グリフのアウトラインはスレッドのバッファに解釈してから、キャッシュへ一度だけ写す。結合テスト `tests/allocations.rs` が、初めて解釈するグリフの割り当てがグリフあたり 4 回以下であることを確かめる。
- スレッドは、検査と描画のすべてのページで一つの `Workspace` を使い回す。
- 十進の数は、小数部が 19 桁以下なら一度の割り算と余りで丸める。20 桁以上は、小数部を 2 倍しては繰り上げて読む。どちらも、最も近い Q32.32 の値（同じ近さなら偶数）になる。
- W と W2 は、範囲の並びによらず二分探索で引く。
  引く値は、配列の先頭から探して最初に CID を含む範囲の値と同じである（[ADR 0057](adr/0057-bound-work-on-color-spaces-widths-xref-and-font-programs.md)）。
- 画素を描かない検査では、グリフの点をデバイス空間に写して桁あふれを確かめる。塗りだけの文字ではパスを作らない。文字の線やクリップを検査する場合は必要な輪郭を作る（[ADR 0040](adr/0040-position-text-and-render-its-outlines.md)）。
- 塗りでは、パスの点の外接矩形から、画素を変えうるセル（画像の中の行と、列 −1 から画像の右端までの列）を求める。その数が 2^16 以下なら、セルを密な格子に足し込み、超えれば並べ替えて同じセルを足す。画像の左のセルは列 −1 にまとめ、右と上下のセルは捨てる。

さらに、PNG の書き出し、描画、Flate の展開を速くした（[ADR 0015](adr/0015-faster-png-render-and-decoding.md)）。これも出力のバイト列とエラーを変えない。

- PNG の行のフィルタは、種別 0〜3 の 4 種類を番号の順に試し（[ADR 0125](adr/0125-limit-png-filter-candidates.md)）、費用が 0 の種類が出たら打ち切る（直前行と一致し費用が正の行は種別 2 を即決する、[ADR 0126](adr/0126-png-filter-fast-path-on-equal-row.md)）。どの種類も、最初の画素とそれ以降を別々のループで計算する。
- Deflate は、固定の Huffman の符号と、長さと距離の符号を表から引く。候補の、今の最長の一致の長さの位置のバイトが違えば、その候補の長さは数えない（候補を試した回数は 4 まで、[ADR 0123](adr/0123-reduce-deflate-max-chain.md)）。一致の後には、一致開始位置のみを連鎖へ登録する（[ADR 0124](adr/0124-skip-deflate-match-hash-updates.md)）。
- Adler-32 は 16 本の列で、CRC-32 は 8 バイトずつの表で計算する。
- 十進の数は、小数部が 9 桁以下なら u64 で割って丸める。整数で割る `Fixed::checked_div` は i64 で割る。どちらも値は同じである。
- 字句は、バイトの種類を表で引き、語の終わりと数の形を 1 回の走査で調べる。整数は文字列に直さずに読む。
- 検査では、グリフの座標の絶対値の最大と行列から、写した点が桁あふれしないことを上限で示せれば、点を写さない。描画では、示せたグリフの点を、同じ二度の丸めで、桁あふれの検査なしで写す。示せなければ、一つずつ検査して写す。
- 線分と行や列との交点は、積が i64 に収まれば i64 で割る。密な格子は、行ごとに左から足しながら、画素を直接画像に重ねる。曲線は再帰で分割する。
- Flate の Huffman の符号は、11 ビットまでを表で引き、それより長い符号とデータの終わりの近くでは 1 ビットずつ読む。

さらに、Deflate の探索、密な格子の掃き出し、演算子の数を速くした（[ADR 0019](adr/0019-faster-deflate-sweep-and-operands.md)）。これも出力のバイト列とエラーを変えない。

- Deflate は、探索前に計算した現在位置のハッシュを探索後の位置の登録に使い回し、一致の長さの 8 バイトに満たない残りは、等しいとわかっているバイトに重ねた 8 バイトの語一つで比べる（[ADR 0124](adr/0124-skip-deflate-match-hash-updates.md)）。
- PNG の行のフィルタの費用は、2^24 バイト以下の行では u32 で足す。Adler-32 の 16 本の列は、256 個の塊ごとに u16 で足してから畳む。
- 線分と行や列との交点は、最初の交点だけを割り、次からは商と余りを持ち越す。値と丸めは、交点ごとに i128 で割るものと同じである。座標の差が小さい線分（|db| ≤ 2^54、d ≤ 2^61）は i64 で、ほかは i128 で持ち越すので、i64 のどの座標でも正しい（[ADR 0020](adr/0020-carried-crossings-for-every-i64.md)）。
- 密な格子は、行ごとに、最初と最後に足された場所の間だけを掃く。その右の画素は、行の覆いの累積から一つの範囲として出す。掃いた場所は塗りの後で 0 に戻すので、格子は塗りの間で 0 である。黒の塗りは、色の項を省いた同じ式で重ねる。
- 内容の字句の数は、オブジェクトに包まずにオペランドのスタックに置く。

キャンバスの外の線分と曲線には、座標の幅に比例する時間をかけない（[ADR 0022](adr/0022-no-work-for-geometry-off-the-canvas.md)）。
これも出力のバイト列を変えない。
画素が変わらないのは、キャンバスの外のセルが画素に効く形が三つに限られるからである。
行の外（0 未満か高さ以上）のセルと右（幅以上の列）のセルはどの画素も変えず、左（0 未満の列）のセルはその行の cover に足されるだけで area は使われない。

- 線分は、キャンバスの行の中の交点だけを求める。端が行の外にある区間は行の外のセルだけを作るので、渡さない。範囲の最初の交点の座標は、その交点の積を割って求め、次からは商と余りを持ち越す（[ADR 0020](adr/0020-carried-crossings-for-every-i64.md)）。最初の交点が線分の始点から遠いと積が i64 を超えうるので、そのときは積だけを i128 で割る。値は交点ごとに割るものと同じである。
- 行の中の区間は、キャンバスの列の中の交点だけを求める。左の部分のセルの cover の和は、隣り合うセルの y の差の和なので、両端の y の差に等しい。これを列 −1 の一つのセルとして足す。
- 曲線の二分で、部分の曲線の制御点がすべて一つの領域にあれば、その部分の曲線を一本の線分にする。中点は両端の間にあるので、二分で生まれる点はすべて制御点の座標の範囲に収まり、置き換える前の線分の列も置き換えた線分も同じ領域にある。上、下、右の領域の線分は画素を変えず、左の領域では行に足す cover の和が始点と終点の y だけで決まるので、どちらも同じである。
- 装置の空間で描く文字の線の多角形は、区間の四角形が区間から `half`、継ぎ目の多角形が頂点から `16 · half` と数単位（[ADR 0023](adr/0023-miter-points-within-the-limit.md)）の範囲にあるので、余白 `16 · half + 16` の中にある。左の領域の多角形は閉じているので、行に足す cover の和は 0 である。余白を足しても i32 に収まる字だけを描くので、多角形の点は折り返さない。

## 配布

`v` で始まるタグを push すると、Linux の x86-64 と aarch64（musl で静的にリンク）と macOS の aarch64 のアーカイブ `shem-<タグ>-<ターゲット>.tar.gz` と `SHA256SUMS` を、GitHub の Releases に置く（[ADR 0001](adr/0001-scope-golem-contract-and-determinism.md)）。
同じリリースに、wasm のモジュール `shem.wasm` も置く。名前は版によらず同じで、`SHA256SUMS` にも入る（[ADR 0018](adr/0018-wasm-module-for-the-browser.md)）。
同梱 CJK CMap のライセンス文書 `LICENSE-Adobe-CMaps.md` をネイティブ版のアーカイブに含め、同じリリースに単独でも置く。単独の文書も `SHA256SUMS` に含める（[ADR 0046](adr/0046-load-predefined-cjk-cmaps.md)）。
Adobe Glyph List のライセンス文書 `LICENSE-Adobe-AGL.md` も同じように配布する（[ADR 0047](adr/0047-render-embedded-simple-truetype-fonts.md)）。
三つのアーカイブは、`NOTICE` と、組み込んだフォント、Rust の標準ライブラリ、musl のライセンス文書を集めた `THIRD_PARTY_LICENSES/` も含む（[ADR 0148](adr/0148-ship-the-licenses-of-bundled-fonts-and-libraries.md)）。
`shem.wasm` のためには、`LICENSE`、Adobe の二つの文書、`NOTICE`、`THIRD_PARTY_LICENSES/` を入れた `shem-licenses.tar.gz` を、同じリリースに置く。
文書は `scripts/release-licenses.sh` が集める。フォントのディレクトリに `LICENSE` が無いとき、`Cargo.lock` に shem のほかのパッケージがあるとき、musl か標準ライブラリの文書が無いとき、`licenses/musl/VERSION` がツールチェーンの musl の版と違うときは、終了コード 1 で止まる。通常の CI でも動かす。
公開の前に、三つのアーカイブと `shem-licenses.tar.gz` の文書が同じであることを確かめ、違えばリリースは失敗する。
タグと `Cargo.toml` の版が合わないか、タグのコミットが main の祖先でなければ、リリースは失敗する（[ADR 0024](adr/0024-provenance-and-pinning-for-ci-and-releases.md)）。

リリースの成果物（三つのアーカイブ、`shem.wasm`、`shem-licenses.tar.gz`、単独の二つの Adobe ライセンス文書）には、リリースのワークフローで、出自の attestation を付ける。
`gh attestation verify <ファイル> -R tett23/shem` で確かめられる。
`SHA256SUMS` は同じリリースに置くので、取得の破損を確かめるものであり、リリースの書き換えは防がない。
リポジトリの immutable releases を有効にしているので、公開したリリースの資産とタグは変えられない。
`v` で始まるタグには ruleset があり、付け替えと削除を禁じる（bypass できる者はいない）。

CI、リリース、benchmark のワークフローは、`rust-toolchain.toml` の版の Rust（1.99.1）でビルドする。
benchmark は、比べるすべての ref を、ワークフローを動かしたコミットの `rust-toolchain.toml` の版でビルドする。
ワークフローの action はコミットの SHA で参照し、リポジトリの設定でもそれを強制する。

## 文書の翻訳

README.md と CONTRIBUTING.md は英語を正とし、README.ja.md と CONTRIBUTING.ja.md をその機械翻訳とする（[ADR 0008](adr/0008-english-canonical-readme-and-contributing.md)）。

- 英語版を変えるコミットは、同じコミットで対応する翻訳も変える。翻訳だけを変えるコミットは認める。
- コミットメッセージの最後の段落に `Translation-Unchanged: <理由>`（キーの大文字と小文字は区別しない。理由は空でない）があれば、翻訳を変えなくてよい。
- 検査は `scripts/check-translations.sh` が行う。git の commit-msg の hook はステージされた変更を、CI は範囲のマージ以外の各コミットを検査する。違反は `check-translations: <コミット>: <英語版> changed without <翻訳> (...)` を出し、終了コード 1 で終わる。使い方の誤りは終了コード 64 で終わる。

## 校正と製版の受けいれ

校正と製版の実装は、ソフトウェアの受けいれ条件、回帰テストおよび CI で確かめる。
メンテナーは、実機の結果を対象の環境または案件ごとに記録する。
記録には機材、入力のハッシュ、検査の条件と範囲を記す。
実機の記録がない項目は[ロードマップの手作業の項目](roadmap.md#校正と製版の実機照合)で追跡する（[ADR 0096](adr/0096-separate-software-acceptance-from-device-qualification.md)）。

| 対象 | ソフトウェアの受けいれを確かめる記録 |
| --- | --- |
| [ADR 0086](adr/0086-webgl2-separation-preview-and-soft-proof.md) | [ブラウザでの色空間の切り替えと PNG の確認](https://github.com/tett23/shem/pull/117)、[確定 PNG の寸法、画素順、値と色空間のテスト](../src/png/proof.rs) |
| [ADR 0087](adr/0087-planar-rip-and-tiff.md) | [網点と加工版の出力テスト](../src/rip/tests.rs)、[独立した TIFF 読取器による見当、極性、解像度と標本の照合](../tests/rip_tiff.rs) |
| [ADR 0090](adr/0090-gpu-rip-preview.md) | [CPU の高さメッシュのテスト](../src/rip_preview/tests.rs)、[WebGL2 操作と分版の再利用のテスト](../wasm/relief_browser_test.ts)、[操作前後の PNG、分版と TIFF の照合記録](research/2026-12-13-ci-latency-and-rust-profile.md#rip-プレビューの計測)、[同じ Apple M1 Max での CPU と GPU の版切り替えの計測](research/2026-12-13-ci-latency-and-rust-profile.md#apple-m1-max-の-gpu) |
| [ADR 0092](adr/0092-verify-rip-output.md) | [同じジョブで TIFF と受領証跡の判定を個別に確かめる CLI テスト](../src/rip_input/check/cli/tests.rs) |
| [ADR 0094](adr/0094-delivery-evidence.md) | [合成証跡を使った案件、入力、版、測定条件および受領書原本の照合テスト](../tests/delivery_evidence.rs) |

ソフトウェアのテストで使う合成証跡は、テスト対象の計画と入力に結び付ける。
納品先の受領が必須の案件では、版 TIFF が一致しても、案件に対応する受領書の原本が欠けていれば受領は未確認となる。
別案件の受領書だけがある場合も、同じ判定となる。

## ADR の検査

ADR の検査には adr-guard の v0.14.0 を使う（[ADR 0017](adr/0017-update-adr-guard-to-v0.10.0.md)、[ADR 0091](adr/0091-update-adr-guard-to-v0.14.0.md)）。

- git の pre-commit の hook と CI は、コミット済みの ADR がステータスの行とリンクを除いて変わらないことを検査する。
- ADR のステータスの行は `Status: <トークン>` の形で書く。トークンは `proposed`、`accepted`、`accepted-pending`、`superseded-pending`、`rejected`、`discarded`、`deprecated`、または `superseded [<変更の JSON 配列>]` である。すべての ADR を、[ADR 0032](adr/0032-update-adr-guard-to-v0.13.1.md) でこの形に移した。
- git の pre-commit の hook と CI は、ステータスの状態の遷移も検査する。新しい ADR は `Status: proposed` で追加し、後のコミットで採択する。
- CI は、`docs/adr/` で番号が重複した ADR がないことも検査する。
- 文書の ADR の参照には、`adr-guard links --fix` でリンクを付ける。ほかのリポジトリの ADR を指すときは、外部リンクの中に書く。

## CI の実行と時間予算

文書だけの差分では、文書専用ワークフローで ADR と記録の不変性および翻訳の更新を検査する。
このワークフローでは、ビルドやテストを起動しない。
予算一覧の変更は、ほかの変更の有無にかかわらず検査する。
ビルドまたはテストの入力が変わった場合は、従来の環境で製品を検査する。
PNG と Wasm の検査は、同じ CI がビルドした Linux x86-64 のネイティブバイナリを共用する。

`rust (macos-15)` は、通常の `cargo test --locked` のステップだけに `CARGO_PROFILE_TEST_DEBUG=0` を渡す。
テスト用ビルドには最適化レベル 1 を使い、デバッグアサーションと整数オーバーフローチェックを有効にする。
macOS のネイティブ Rust キャッシュには、保存と復元の両方で `native-debug-test-debug0` の区分を使う（[ADR 0100](adr/0100-reduce-macos-ci-test-build-time.md)）。

プルリクエストの CI は、開始待ちを含め、ワークフローの作成から最後の必須チェックの完了までを測る。
取り消された試行を除き、作成時刻が 2026-12-06T02:54:33Z（実装を main に入れたマージの時刻）以降の初回試行を、作成時刻が新しい順に 20 件取る。
上限は、その第 95 百分位で 300 秒とする。
時刻がそろう試行が 20 件に満たない場合は参考値を報告する。
計測と報告はマージの必須チェックに加えない（[予算の一覧](budgets.md)、[ADR 0056](adr/0056-budget-ci-latency.md)、[ADR 0059](adr/0059-measure-the-ci-budget-after-its-implementation.md)）。

テストのスキップは、完了したコード変更プルリクエスト CI 実行のうち直近の 1 件を対象に、4 つの必須テストジョブ（`rust (ubuntu-24.04)`、`rust (ubuntu-24.04-arm)`、`rust (macos-15)`、`wasm`）の未実行テスト数を測る（[ADR 0135](adr/0135-budget-zero-skipped-tests.md)）。
`docs_only == 'true'` の試行と、必須テストジョブのすべてが起動したが前段の静的検査やビルドで失敗してテストサマリに到達しなかった試行は除外してさかのぼる。
通常 `cargo test` で `ignored` になったテストのうち同一試行内の `--ignored` または `--include-ignored` ステップで通過しなかった件数（サマリ超過分を含む）、Deno の `ignored`（サブステップを含む）と `skipped` の件数、必須テストジョブの `skipped` 件数、および `success` 時のテストサマリ欠落件数の合計を `0` 件以下に保つ。
計測は `.github/workflows/ci-budget.yml` が `scripts/ci/ci-test-skips.sh` で行い、違反時は `bin/budget-check` がラベル `budget-violation` の issue を立てて更新する。
`scripts/ci/test-ci-test-skips.sh` が `rust (ubuntu-24.04)` ジョブで算出規則を確かめ、`scripts/ci/validate-ci-budget.sh` が予算定義の計測をオフラインで確かめる。

定期のワークフローの失敗は、報告のワークフロー `.github/workflows/ci-failure.yml` が、ラベル `ci-failure` の issue にする（[ADR 0114](adr/0114-report-scheduled-fuzz-failures-in-issues.md)、[dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md)）。
報告のワークフローは、`on.workflow_run` で、`on.schedule` を持つすべてのワークフロー（今は `Fuzz` だけ）の完了を受ける。
動くのは、見張るワークフローの実行が `main` の上の `schedule` か `workflow_dispatch` の実行で、結論が `cancelled` でないときだけである。
ジョブの権限は `actions: read`、`contents: read`、`issues: write` だけで、打ち切りは 5 分である。
ジョブは、dotfiles を 40 桁のコミットに固定して `.ci-tools` にチェックアウトし、`bin/report-ci-failure --run <実行の番号> fuzz` を動かす。
このスクリプトは、実行の中で結論が `success`、`skipped`、`neutral` のどれでもないジョブごとに、issue を作るか、同じ題の開いた issue にコメントを足す。issue は閉じない。
shem のリポジトリはチェックアウトせず、ビルド、テスト、`cargo` は動かさない。
見張られるワークフローには、書き込みの権限も報告の段も足さない。
`scripts/ci/test-ci-failure-workflow.sh` が、通常の CI の `rust (ubuntu-24.04)` のジョブで、これらの性質を確かめる。

CI で確かめる受けいれ条件は、結果を待たずに ADR を採択し、満たさないことを issue で追う。
数の条件は予算の一覧の行にし、`ci-budget.yml` の `bin/budget-check` がラベル `budget-violation` の issue で追う。プルリクエストの CI の所要時間（[ADR 0056](adr/0056-budget-ci-latency.md) の A1）はこれにあたる。
定期のワークフローのジョブの成否で決まる条件は、上の `ci-failure` の issue で追う。
CI の構成を何組か並べて比べる条件は、この仕組みにつながず、比べた記録を `docs/benchmarks/` に残して確かめる。
[ADR 0100](adr/0100-reduce-macos-ci-test-build-time.md) の A2 は[キャッシュなしの記録](benchmarks/2026-12-13-macos-test-debug-ci.md)と[復元ありの記録](benchmarks/2026-12-15-macos-test-debug-warm-ci.md)で、[ADR 0108](adr/0108-trial-split-macos-ci.md) の A1 と A2 は[3 組の比較の記録](benchmarks/2026-12-15-macos-ci-split-trials.md)で確かめた。

## fuzzing

壊れた入力でパニックせず、時間とメモリを使い尽くさないことを、カバレッジを手がかりにする fuzzing で確かめる（[ADR 0081](adr/0081-coverage-guided-fuzzing.md)）。
fuzzer から入力を受けて shem の関数を呼ぶ関数を、ターゲットと呼ぶ。

- ターゲットの本体は `tests/fuzz/targets.rs` の八つの関数である。`fuzz/` の crate `shem-fuzz` の包みと、退行のテスト `tests/fuzz_regressions.rs` が、同じファイルを取り込む。`fuzz/` は自分の workspace と `fuzz/Cargo.lock` を持ち、shem の `Cargo.toml` と `Cargo.lock` は変えない。依存は `libfuzzer-sys` と、それが引く crate だけである。
- ターゲットは、`render`（`Document::parse` で開き、最初の 3 ページを 18 DPI で二つの `FontCache` で描き、ページごとに二つの結果が等しいことを表明する）、`inflate`、`ccitt`、`jbig2`、`jpeg`、`jpx`、`content`、`image` である。`ccitt` は先頭の 4 バイトを `Params` として、`jbig2` は先頭の 2 バイトを globals の長さとして読む。頭の長さに足りない入力は、足りない分を 0 として読む。`jbig2` は、ページの画像のバイト数の上限 `limit` に 2^16 を渡す。仕事の上限は 2^22 + 2^20 になり、大きな画像の仕事は `render` が PDF の `Width` と `Height` を通して試す（[ADR 0083](adr/0083-bound-jbig2-decoding-work.md)）。
- ビルドは、`rust-toolchain.toml` の版で `cargo fuzz build -O -a -s none` とする。デバッグの表明と整数のあふれの検査を有効にし、AddressSanitizer は付けない。
- 種の入力は、`scripts/ci/fuzz-seeds.sh` がリポジトリのファイルからターゲットごとに集める。`ccitt` の種は、`tests/fixtures/ccitt/` の符号に `Params` の 4 バイトを付けて `fuzz/seeds/ccitt/` に置く。`jbig2` と `content` は空から始める。
- 定期の CI（`.github/workflows/fuzz.yml`）は、毎日一度と `workflow_dispatch` で、`ubuntu-24.04` でターゲットごとのジョブを走らせる。各ジョブは `-max_total_time=600 -timeout=10 -rss_limit_mb=2048 -max_len=2097152` で走らせる。権限は `contents: read` だけで、このワークフローは issue やコメントを書かない。コーパスは `cargo fuzz cmin` で縮めてから、ターゲットごとに `actions/cache` に置く。
- パニック、時間切れ、メモリの超過、`render` の二つの結果の違いを見つけたジョブは失敗し、`fuzz/artifacts/<ターゲット>/` を成果物に上げる。
- 失敗したジョブは、報告のワークフロー（`.github/workflows/ci-failure.yml`）が、ラベル `ci-failure`、題 `定期の fuzz の失敗: fuzz (<ターゲット>)` の issue にする。同じ題の開いた issue があれば、番号の最も小さいものにコメントを足す。issue の本文の実行の URL から、成果物に上げた入力をたどれる。報告のワークフローの起動と権限は「CI の実行と時間予算」の節に書く（[ADR 0114](adr/0114-report-scheduled-fuzz-failures-in-issues.md)、[dotfiles ADR 0166](https://github.com/tett23/dotfiles/blob/master/docs/adr/0166-accept-adrs-with-measured-conditions.md)）。
- 見つけた入力は、`cargo fuzz run -O -a -s none <ターゲット> <入力>` で再現してから直す。パニックを仕様がすでに定めるエラーに直すだけの変更は [ADR 0081](adr/0081-coverage-guided-fuzzing.md) の下で行い、新しい上限を置く変更と振る舞いを変える変更は新しい ADR から始める。
- 直した入力は `tests/fixtures/fuzz/<ターゲット>/` に置き、退行のテストが通常の CI の `cargo test` でそこのすべてのファイルをターゲットの関数に通す。まだ直していない入力は `tests/fixtures/fuzz-pending/<ターゲット>/` に置き、退行のテストは読まない。

## 破棄した ADR

なし。
