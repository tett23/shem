# ADR 0130: 3D 製本プレビューの両ビュー回転とローカルプレビュー画面

Status: accepted-pending

## 文脈

[ADR 0111](0111-preview-book-spine-and-gutter.md) で導入したブラウザ製本プレビューでは、開いた状態を回転させてノドの奥行きを確かめられない。
現行の実装では、閉じた状態だけにスライダーによる水平回転と固定の傾きがあり、開いた状態は固定角の正面表示にとどまっている。
また、ポインタドラッグで画面を直接回す操作も備わっていない。

さらに、手元の本文 PDF と展開表紙 PDF をブラウザ上で選んで即座に見栄えを確認する画面がリポジトリにない。
現状ではテストハーネスからプレビュー部品を呼び出す経路しかなく、作成者が任意の PDF を読み込んで背やノドや展開図を連続して点検するには、呼び出し側の画面を自前で用意する必要がある。

そのため、本 ADR では閉じた状態と開いた状態の両方で左右回転と上下チルトおよびポインタドラッグを有効化し、あわせて手元の PDF を選んで確認できるローカルプレビュー画面を定める。

## 調査した事項

[wasm/book-view.ts](../../wasm/book-view.ts) の `mountBookPreview` は、`View` 型として `"closed"`（表示名 `Closed book`）、`"open"`（表示名 `Open book`）、`"cover"`（表示名 `Flat cover`）、`"spread"`（表示名 `Flat spread`）の 4 種類を定義している。
`closedBook` は 3D ルート要素へ `rotateX(-16deg) rotateY(${yaw.value}deg)` を適用し、`Rotate` スライダーの範囲を `-180` から `180`、初期値を左綴じで `-35`、右綴じで `35` としている。
一方、`spreadView` は `"open"` のときだけ `rotateX(13deg)` を適用し、平面の `"cover"` と `"spread"` には回転を付けない。
`draw` は `yawLabel.hidden = view !== "closed"` としており、`"open"` では `Rotate` スライダーが隠れ、上下の傾きを変えるスライダーと描画領域の `scene` 要素上のポインタドラッグ処理は存在しない。
また、`close` は操作欄の `controls` 要素の `input` リスナーと `ResizeObserver` を解除し、キャッシュを空にしてルート要素を削除する。

性能面の調査では、[wasm/book-view.ts](../../wasm/book-view.ts#L545) が `controls.addEventListener("input", draw)` で単一ハンドラを登録しているため、`Rotate` や `Opening angle` を動かすたびに `draw` が `scene.replaceChildren(frame)` を実行し、[paint](../../wasm/book-view.ts#L107-L130) で 2 倍解像度の `<canvas>` 生成と `drawImage` を毎回やり直す構造になっている。
さらに、[wasm/book-view.ts](../../wasm/book-view.ts#L227) の `picture` キャッシュ上限が `3` 枚であるため、表紙と見開きを往復しただけでキャッシュから追い出され、[wasm/book-pdf.ts](../../wasm/book-pdf.ts#L86-L132) の `shem_render` や WebGL2 コンテキスト生成・破棄が再実行される。
加えて、`scene` のページ表示高さは最大 `300 CSS px`（[wasm/book-view.ts](../../wasm/book-view.ts#L525)）であり、過剰に高い DPI を既定にすると Wasm 描画、RGBA バイト列の `slice()`、`putImageData` の負荷が DPI の 2 乗に比例して増大する。

次に、[wasm/book-pdf.ts](../../wasm/book-pdf.ts) の `openBookPreviewPdf` は、Wasm エクスポートと PDF バイト列と 1 以上 1200 以下の整数 DPI を受け取り、`PreviewPage` 配列と `close` 関数を返す。
[wasm/book.ts](../../wasm/book.ts) の `layoutBookPreview` は、1 ページ以上の本文と任意の展開表紙、綴じ方向 `binding`、任意の背幅 `spineMm`、左右のノド注意帯 `gutterMm`、開き角 `openingDegrees` を検証して配置情報を組み立てる。
[wasm/book_browser_test.ts](../../wasm/book_browser_test.ts) の `runBookBrowserTest` は、`mountBookPreview` の `Rotate` スライダー操作による `style.transform` 変化、各ビューの描画、および `close` を確かめている。

加えて、リポジトリの [CI ワークフロー](../../.github/workflows/ci.yml) は Deno 2.9 系を使い、`wasm/` 配下に `deno fmt --check`、`deno lint`、`deno check`、`deno test` を実行している。
手元の `deno 2.9.9` では、外部パッケージを追加せずにブラウザ向け単一ファイルを出力する `deno bundle --platform browser` が利用できることを確認した。
なお、現時点でリポジトリ内にブラウザプレビュー用の HTML ファイルは存在しない。

## 実装すること

### 用語とビューの分類

本 ADR では、左右の水平回転角を `yaw`（単位は度、範囲は `-180` 以上 `180` 以下）、上下のチルト角を `pitch`（単位は度、範囲は `-85` 以上 `85` 以下）と定義する。
4 つのビューのうち、`"closed"`（`Closed book`）と `"open"`（`Open book`）を 3D ビュー、`"cover"`（`Flat cover`）と `"spread"`（`Flat spread`）を平面ビューと呼ぶ。

### 3D ビューの両方での回転とスライダー

[wasm/book-view.ts](../../wasm/book-view.ts) の `mountBookPreview` は、`"closed"` と `"open"` の両方の 3D ビューで `yaw` と `pitch` による回転を有効にする。
既存の `Rotate` スライダー（`yaw` 用、範囲 `-180` から `180`）に加えて、`Tilt` スライダー（`pitch` 用、範囲 `-85` から `85`）を追加する。
両スライダーともポインタドラッグとの同期時に端数丸めで値がずれないよう `step` を `"any"` とする。
3D ルート要素の `style.transform` には、中央配置の `translate(-50%, -50%)` に続けて `rotateX(${pitch}deg) rotateY(${yaw}deg)` を適用する。

### ポインタドラッグによる回転とスライダー同期

`scene` 上でのポインタドラッグ（`pointerdown`、`pointermove`、`pointerup`、および `pointercancel`）により、3D ビューを自由回転できるようにする。
3D ビューの表示中に `scene` 上で主ポインタ（`isPrimary` かつマウス操作時は主ボタン）が押下されたとき、開始座標と開始時の角度を記録する。
ドラッグ中の水平移動量 `dx`（右方向が正）と垂直移動量 `dy`（下方向が正）から、`yaw` を `startYaw + dx * 0.5` 度、`pitch` を `startPitch - dy * 0.5` 度として算出し、それぞれ `[-180, 180]` と `[-85, 85]` にクランプする。
縦方向の符号を反転させるのは、CSS 3D 座標系（右が正 X、下が正 Y、手前が正 Z）において下方向へ引く動きを手前側の面が下に傾く回転と一致させるためである。

更新した `yaw` と `pitch` は、`draw()`（DOM 再生成、`paint` による `<canvas>` 作成、および `drawImage`）を呼び出さずに、既存の 3D ルート要素の `style.transform` と `Rotate` および `Tilt` スライダーの `value` へ同時に反映する。
同様に、`"open"` ビューで `Opening angle` スライダーを操作したときも、左右ページ要素が構築済みであれば各ページ要素の `style.transform`（`rotateY(±slant)`）と状態表示テキストだけを更新し、`draw()` を呼ばない。
3D ルート要素と `"open"` の左右ページ要素には `willChange: "transform"` を設定し、連続回転時のブラウザ合成レイヤー再生成を防ぐ。
また、`ResizeObserver` の再描画は `requestAnimationFrame` で 1 フレームに 1 回へ集約し、`close()` 時に保留中のアニメーションフレームを `cancelAnimationFrame` で取り消す。
ドラッグ操作とテキスト選択やページスクロールが競合しないよう、`scene` のスタイルに `userSelect: "none"` と `touchAction: "none"` を設定する。

### ページキャッシュ上限とローカルプレビューの既定 DPI

[wasm/book-view.ts](../../wasm/book-view.ts#L227) の `picture` LRU キャッシュ上限を `3` 枚から `16` 枚へ引き上げ、表紙と複数見開きを往復する際の `shem_render` およびソフトプルーフ WebGL2 コンテキストの再生成を抑止する。
また、`wasm/book-preview.html` と `wasm/book-preview.ts` の既定 DPI は、表示領域の最大ページ高さ `300 CSS px`（物理解像度約 `600 px`）に見合う `72` とし、細部の確認が必要な場合のみ利用者が `144` 等へ上げられるようにする。

### 平面ビューでの無効化とビュー切替時の角度規則

平面ビュー（`"cover"` と `"spread"`）では、`Rotate` と `Tilt` の両スライダーを `hidden` にして隠し、`scene` 上のポインタドラッグによる回転と `style.transform` 更新を無効化する。
平面ビューのルート要素には `rotateX` および `rotateY` を付与しない。

ビュー切替（`View` セレクトボックスの変更）で直前のビューから別のビューへ移ったときは、移動先が 3D ビューであればそのビューの既定俯瞰角へリセットする。
具体的には、`"closed"` への切替時は `pitch = -16`、`yaw = binding === "left" ? -35 : 35` に戻し、`"open"` への切替時は `pitch = 13`、`yaw = 0` に戻す。
一方、同一ビューの中で `Binding`、`Opening angle`、`Spread`、`Guides` を変更したとき、および `scene` がリサイズされたときは、操作中の `yaw` と `pitch` を保持する。

### イベント登録と解放

合成 `PointerEvent` を使う自動テストでは未登録の `pointerId` に対する `setPointerCapture` が例外を送出する場合があるため、捕捉呼び出しは `try` と `catch` で保護する。
ドラッグ中の領域外への移動と解放を確実に捕捉するため、`pointerdown` は `scene` に登録し、`pointermove`、`pointerup`、`pointercancel` は `window`（または `ownerDocument.defaultView`）に登録する。
`mountBookPreview` の `close()` は、既存の `controls` の `input` リスナーと `ResizeObserver` に加えて、`scene` と `window` に登録したすべてのポインタリスナーを解除し、進行中のドラッグ状態を破棄する。

### ローカルプレビュー画面

手元の本文 PDF と展開表紙 PDF をブラウザ上で選んで即座に `Closed book`、`Open book`、`Flat cover`、`Flat spread` を確認できるローカルプレビュー画面として、`wasm/book-preview.html`、画面コントローラ `wasm/book-preview.ts`、およびローカル配信スクリプト `scripts/book-preview.sh` を用意する。
画面とスクリプトには外部 CDN や外部 npm パッケージなどの外部依存を持ち込まず、TypeScript コードではクラス構文を使わない。

画面は、本文 PDF（必須）、展開表紙 PDF（任意、選択解除が可能）、綴じ方向（`left` または `right`）、解像度 DPI（1 以上 1200 以下の整数、既定 `72`）、背幅 mm（任意）、本文紙厚と表紙紙厚の μm（任意）、左右ノド注意帯 mm（任意）、初期開き角（0 以上 180 以下、既定 `110`）、および任意で Wasm ファイルを差し替える入力を備える。
ローカル配信スクリプトは Deno 標準の `deno bundle --platform browser` で `wasm/book-preview.ts` を変換し、`Deno.serve` で `wasm/book-preview.html`、変換後の JavaScript、および `shem.wasm`（環境変数 `SHEM_WASM` または [wasm/test.ts](../../wasm/test.ts) と同じ既定の `target/wasm32-unknown-unknown/release/shem.wasm`）を `127.0.0.1` 上に配信する。
コントローラは、PDF ファイルの変更、設定の更新、エラー発生、またはページ離脱（`pagehide`）の際に、以前の `mountBookPreview` インスタンスと以前開いた本文および表紙の PDF ハンドルを必ず `close()` で解放し、入力エラー時は診断メッセージを状態欄に表示する。

## 実装しないこと

WebGL2 による 3D メッシュ描画への置換は行わず、CSS 3D `preserve-3d` を継続する。
クォータニオン回転、Z 軸ロール、ズーム、平行移動のカメラ操作は実装しない。
プレビュー画面からの PNG や PDF 書き出し機能、および回転角のブラウザ保存は実装しない。
外部 npm パッケージや外部フレームワークの導入、および TypeScript クラス構文の使用は行わない。

## 型とデータ構造

[wasm/book-view.ts](../../wasm/book-view.ts) の公開関数 `mountBookPreview(host: HTMLElement, input: BookPreviewInput)` の引数と戻り値の型は既存の呼び出し互換性を保つため維持する。
ビュー内部の回転状態とローカルプレビュー画面コントローラが扱う設定および資源所有権の型は、次のようにクラスを使わない型定義として構成する。

```ts
type View = "closed" | "open" | "cover" | "spread";

type RotationState = Readonly<{
  yaw: number;   // -180 .. 180
  pitch: number; // -85 .. 85
}>;

type DragState = Readonly<{
  pointerId: number;
  startX: number;
  startY: number;
  startYaw: number;
  startPitch: number;
}>;

type ViewerSettings = Readonly<{
  binding: "left" | "right";
  dpi: number;
  spineMm?: number;
  bodyThicknessUm?: number;
  coverThicknessUm?: number;
  leftGutterMm?: number;
  rightGutterMm?: number;
  openingDegrees: number;
}>;
```

## 不変条件

- I1: 3D ビュー（`"closed"` と `"open"`）では、スライダーとポインタドラッグのいずれの操作でも `yaw` が `[-180, 180]` 度、`pitch` が `[-85, 85]` 度にクランプされ、3D ルート要素の `style.transform` の回転成分（`rotateX(<pitch>deg) rotateY(<yaw>deg)`）と `Rotate` と `Tilt` の両スライダーの値が一致する。
- I2: 平面ビュー（`"cover"` と `"spread"`）では `Rotate` と `Tilt` の両スライダーが `hidden` になりポインタドラッグによる回転と `style.transform` 更新が無効化され、ビューを切り替えたときは 3D ビューの既定俯瞰角（`"closed"` は `pitch = -16` で `yaw = -35` または `35`、`"open"` は `pitch = 13` で `yaw = 0`）に戻り、同一ビュー内の設定変更では現在の角度を保持する。
- I3: `mountBookPreview` の `close()` およびローカルプレビュー画面の差し替えまたは終了処理は、登録したすべてのポインタ、入力、リサイズ監視リスナー、保留中のアニメーションフレーム、および開いた PDF ハンドルを解放し、解放後のイベント送出で DOM 更新や解放済みハンドル参照を起こさない。
- I4: `"closed"` と `"open"` において `Rotate`、`Tilt`、ポインタドラッグ、または `Opening angle` を連続操作する間、既存の `scene` 内 `<canvas>` 要素が維持され（新規作成されず）、`PreviewPage.image()` の呼び出し回数が増えない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `"closed"` または `"open"` で左右へ大きくドラッグし `yaw` を `-180°` または `+180°` の境界および超過領域へ動かす | `yaw` が `-180` または `180` にクランプされ、`Rotate` スライダーと `rotateY(...)` が一致する | I1 |
| `"closed"` または `"open"` で上下へ大きくドラッグし `pitch` を `-85°` または `+85°` の境界および超過領域へ動かす | `pitch` が `-85` または `85` にクランプされ、`Tilt` スライダーと `rotateX(...)` が一致する | I1 |
| 3D ビューを回転した後に `"cover"` または `"spread"` へ切り替え、`scene` 上をドラッグする | 両回転スライダーが `hidden` になり、ドラッグしても角度と `style.transform` が変化しない | I2 |
| `"open"` を回転した後に `Spread`、`Opening angle`、`Binding` を変える操作と、`"closed"` と `"open"` のあいだでビューを切り替える操作 | 同一ビュー内の操作では角度を保持し、ビュー切替時は `"closed"`（`pitch = -16`、`yaw = ±35`）または `"open"`（`pitch = 13`、`yaw = 0`）に戻る | I2 |
| `preview.close()` の後またはローカルプレビュー画面で別 PDF を再読込した後に、`scene` と `window` へ `pointerdown`、`pointermove`、`pointerup` を送る | すべてのリスナーと旧ハンドルが解放済みであり、DOM 更新や例外が発生しない | I3 |
| `"closed"` と `"open"` で `Rotate`、`Tilt`、ドラッグ、または `Opening angle` を複数回連続操作する | 既存の `<canvas>` 要素が置き換わらず、`PreviewPage.image()` の呼び出し回数が増えない | I4 |

## 受けいれ条件

- A1: ブラウザ上の製本プレビューで、`Closed book` と `Open book` の両方を `scene` 上のポインタドラッグと `Rotate` および `Tilt` スライダーで回転させて背とノドを確認でき、`Flat cover` と `Flat spread` では回転スライダーが隠れてドラッグ回転が無効になる。
- A2: ローカルプレビュー画面（`wasm/book-preview.html`）で手元の本文 PDF と任意の展開表紙 PDF を選び、外部依存やページ再読み込みなしに `Closed book`、`Open book`、`Flat cover`、`Flat spread` を即座に切り替えて背幅とノドを確認できる。

## テスト設計

`adr0130_i1_3d_rotation_drag_and_clamp` は、[wasm/book_browser_test.ts](../../wasm/book_browser_test.ts) で `"closed"` と `"open"` の両方について `Rotate` と `Tilt` のスライダー操作および `scene` 上の `pointerdown`、`pointermove`、`pointerup` による回転、`yaw = ±180°` と `pitch = ±85°` を超える入力でのクランプ、スライダー値と `style.transform` の一致を確かめる。

`adr0130_i2_flat_views_disable_rotation_and_view_switch_resets` は、`"cover"` と `"spread"` へ切り替えた際に `Rotate` と `Tilt` の両スライダーが `hidden` になりドラッグ操作で `style.transform` が変わらないこと、同一ビュー内の操作（`Spread`、`Opening angle`、`Binding` の変更）で角度を保持すること、およびビュー切替時に既定俯瞰角へ戻ることを確かめる。

`adr0130_i3_close_removes_listeners_and_viewer_releases_handles` は、`preview.close()` 後に `scene` と `window` へポインタイベントを送ってもハンドラが動作せず DOM が変わらないこと、およびローカルプレビュー画面のコントローラ単体テスト（`wasm/book_preview_test.ts` を `wasm/test.ts` に組み込んで Deno で実行）で PDF 差し替え時と入力エラー時に旧プレビューと旧 PDF ハンドルが確実に `close()` されることを確かめる。

`adr0130_i4_rotation_and_opening_avoid_canvas_recreation` は、`"closed"` と `"open"` の描画完了後に `Rotate`、`Tilt`、ポインタドラッグ、および `Opening angle` を連続操作し、`scene.querySelectorAll("canvas")` の要素参照が変わらず、かつ `PreviewPage.image()` のスパイ呼び出し回数が増えないことを確かめる。

A1 と A2 は、ブラウザでの `runBookBrowserTest` 実行に加えて、ローカル配信スクリプトで `wasm/book-preview.html` をブラウザで開き、手元の本文 PDF と展開表紙 PDF を選んで全 4 ビューの切替と 3D ドラッグおよび外部通信が発生しないことを確かめる。

## トレードオフ

`yaw` と `pitch` を独立にクランプするオイラー角表現（`rotateX(pitch) rotateY(yaw)`）を採用すると、スライダーとの双方向同期とビュー切替時の既定角復元を単純に実装できる一方、大きく傾けた状態での横ドラッグは画面基準のトラックボール回転とは挙動が異なる。

ドラッグ中は感度を `0.5` 度/px に固定してページ画像の再描画を行わず `style.transform` のみを更新するため、描画負荷を抑えた滑らかな追従とテストにおける決定的な角度検証を両立できる。

ローカルプレビュー画面を静的 HTML とクラス不使用の TypeScript モジュールに分離し、Deno 標準のバンドルとローカル HTTP 配信を用いることで、外部パッケージを追加せずに `file://` の CORS 制約や Wasm 読み込み障害を回避できる。

## 参考文献

- [ADR 0111](0111-preview-book-spine-and-gutter.md)（3D 製本プレビューで背とノドを確認する）
- [wasm/book-view.ts](../../wasm/book-view.ts)（[コミット 0f9a8a6](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/wasm/book-view.ts) 時点の `mountBookPreview`）
- [wasm/book-pdf.ts](../../wasm/book-pdf.ts)（[コミット 0f9a8a6](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/wasm/book-pdf.ts)）
- [wasm/book.ts](../../wasm/book.ts)（[コミット 0f9a8a6](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/wasm/book.ts)）
- [wasm/book_browser_test.ts](../../wasm/book_browser_test.ts)（[コミット 0f9a8a6](https://github.com/tett23/shem/blob/0f9a8a61bea5c3c940f08f2c43fe3c48d12fb444/wasm/book_browser_test.ts)）
- W3C、[CSS Transforms Module Level 2](https://drafts.csswg.org/css-transforms-2/)（`rotateX()` と `rotateY()` および座標系）
- W3C、[Pointer Events Level 3](https://w3c.github.io/pointerevents/)（`pointerdown`、`pointermove`、`pointerup`、`pointercancel`、および `setPointerCapture`）
