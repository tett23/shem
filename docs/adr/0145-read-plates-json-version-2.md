# ADR 0145: `plates.json` の version 2 を読み、刷らない線の版を TIFF に書かない

Status: accepted-pending

## 文脈

Golem は、箔の種類、デボス、抜き型の線を版として書けるようにする。
golem root ADR 0839「箔の種類とデボスを版に書く」は、`plates.json` を version 2 に上げ、`material` のキーと `deboss` の用途を足す。
golem root ADR 0843「変形断裁と角丸と窓」は、`cut`、`crease`、`perforate` の用途を足す。
この ADR は、その二つと対にして採択する。

しかし、今の shem は version 2 を読まず、`shem rip` と `shem rip-check` が止まる。
そのため、shem の対応を Golem より先に入れる。

また、断裁、折り、ミシン目の線は、ほかの加工版と扱いが違う。
これらは抜き型の形を伝える線であり、インキも箔も載せない。
ほかの版と同じに TIFF を書くと、線を刷る版として製版に渡る。

## 調査した事項

本節の事実は、main の a59c2b1 のソースで確かめた。

- `PlateRole` は 9 種で、`parse` は知らない用途を `unknown role` のエラーにする（[src/rip/plates.rs L10-L37](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip/plates.rs#L10-L37)）。
- `PlateFile::parse` は、`version` が 1 でないとき `version must be 1` のエラーにする（[src/rip/plates.rs L58-L60](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip/plates.rs#L58-L60)）。版の項目は `name`、`role`、`cmyk`、`maxUm` の四つに限り、余分なキーも欠けたキーも拒む（[src/rip/plates.rs L80-L82](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip/plates.rs#L80-L82)）。
- 製版は、`plates.json` の版名の集合と、PDF の特色の集合が等しいことを求める。続けて、名前ごとに代替色を照合する（[src/rip/pdf.rs L100-L113](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip/pdf.rs#L100-L113)）。
- `spot` でない版が一つでもあれば、Separation `All` の描画が領域にかかったときに止める（[src/rip/pdf.rs L114-L117](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip/pdf.rs#L114-L117)、[src/render/separation.rs L847-L873](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/render/separation.rs#L847-L873)）。`white` もこの条件に入る。
- 分版した版は、すべて TIFF にする（[src/rip/pdf.rs L150-L173](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip/pdf.rs#L150-L173)）。`encode_page` は、分版した版名、ジョブの版名、発注条件の版名の三つが等しいことを求める（[src/rip.rs L170-L185](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip.rs#L170-L185)）。
- オーバープリントでない描画は、指定していない版を 0 にする（[src/render/separation.rs L320-L336](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/render/separation.rs#L320-L336)）。したがって、断裁線を抜きで描いた PDF では、C、M、Y、K の版に線の形の白い抜けが残る。
- `rip-check` は同じ `PlateFile::parse` と `render_pdf_checked` を使う（[src/rip_input/check/cli.rs L570-L640](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip_input/check/cli.rs#L570-L640)）。
- 総インキ量は、分版した C、M、Y、K の 4 版だけから求める（[src/rip_input/check/cli.rs L236-L253](https://github.com/tett23/shem/blob/a59c2b108558687c55dcbbd9c232f13ceeef1ce4/src/rip_input/check/cli.rs#L236-L253)、[ADR 0093](0093-offset-print-conditions.md)）。
- `shem separate` は `plates.json` を読まず、特色の版を名前で書き出す（[ADR 0137](0137-write-separation-plates-per-page.md)）。

## 実装すること

### version 1 と version 2 の読み取り

`PlateFile::parse` は、`version` が 1 と 2 の `plates.json` を読む。
version 1 に `material` か新しい用途があれば、知らないキーか知らない用途のエラーにする。

version 2 では、版の項目に `material` を必須のキーとして足す。
値は、空でない文字列か `null` とする。
`material` は箔の色名や番号など、印刷所への伝達に使う文字列である。
shem はその中身を解釈しない。
version 2 の用途は、 version 1 の 9 種に `deboss`、`cut`、`crease`、`perforate` を足した 13 種とする。
`maxUm` は、今と同じく `height` だけが正の整数を持ち、ほかの用途は `null` とする。
version 3 以上、知らない用途、知らないキー、欠けたキーは、今と同じくエラーにする。

### 用途の性質の表

用途ごとの性質は、`src/rip/plates.rs` の一つの表に置く。
製版の経路は用途の名前で分岐せず、この表の性質を引く。

| 用途 | 使える version | `All` を止める | TIFF を書く | `maxUm` |
| --- | --- | --- | --- | --- |
| `spot` | 1、2 | いいえ | はい | `null` |
| `white`、`varnish`、`op-varnish`、`high-uv`、`emboss`、`pseudo-emboss`、`foil` | 1、2 | はい | はい | `null` |
| `height` | 1、2 | はい | はい | 正の整数 |
| `deboss` | 2 | はい | はい | `null` |
| `cut`、`crease`、`perforate` | 2 | はい | いいえ | `null` |

### 刷らない線の版の製版

この ADR では、TIFF を書かない用途の版を「刷らない線の版」と呼ぶ。
刷らない線の版も、PDF との照合ではほかの版と同じに扱う。
版名の集合、代替色、同名の Separation の定義の一致は、今の規則のまま確かめる。

照合の後、`render_pdf_checked` は刷らない線の版を TIFF の組から除く。
`encode_page` に渡す版は、C、M、Y、K と、TIFF を書く用途の版だけになる。
製版ジョブの `plates` と `delivery` にも、刷らない線の版を書かない。
書いてあれば、ページを描く前に、版名と用途を示すエラーにする。

刷らない線の版がほかの版を抜く描画は、エラーにする。
刷らない線の版を色材に持つ塗り、線、文字、画像、シェーディングがオーバープリントでなく、描画領域の画素にかかるとき、版名とページを示して止まる。
止めなければ、線の TIFF が無いのに、CMYK の版に線の形の白い抜けが残るからである。
検査の位置と「画素にかかる」の判定は、加工版があるときの `All` と同じにする。

### 報告

`shem rip` は、刷らない線の版があれば、成功時に標準エラーへ版ごとに一行の警告を書く。
終了値は 0 のまま変えず、並びは版名のバイト列の順とする。

```text
shem: book.pdf: warning: plate Die (cut) is not printed; no TIFF was written
```

`rip-check` は、JSON の `production` に `unprintedPlates` を足し、版名と用途を同じ順に並べる。
刷らない線の版が無いときは、このキーを書かない。
検査計画の `plates` に刷らない線の版は書かず、出力ディレクトリにその版の TIFF があれば、今の余分な版の規則で不一致にする。

### 総インキ量と `separate`

総インキ量の計算は変えない。
刷らない線の版と `deboss` は、ほかの特色と同じく和に入らない（[ADR 0093](0093-offset-print-conditions.md)）。
`shem separate` も変えず、刷らない線の版を特色の一つとして PNG に書き出す。

## 実装しないこと

- 加工版だけの PDF の一覧 `finishing-plates.json`（golem root ADR 0840「加工版を別の PDF に書き出す」）は読まない。その形で書いた本では、印刷用 PDF と `plates.json` に残った版だけを製版する。
- `material` の値の検査と、箔の色の表示は行わない。
- 刷らない線の版の線幅、閉じた輪郭かどうか、文字との距離は検査しない。これらは Golem の検査の範囲である。
- 抜き型を作るためのベクターの出力は行わない。

## 型とデータ構造

version 2 の項目は `{name, role, cmyk, maxUm, material}` で、Rust の側では次の定義を変える。

```rust
pub enum PlateRole { /* 今の 9 種 */ Deboss, Cut, Crease, Perforate }

// since: 使える最初の version、rejects_all: All を止める、printed: TIFF を書く
struct RoleRule { name: &'static str, role: PlateRole, since: u8, rejects_all: bool, printed: bool }
// PlateInstruction に足す。 version 1 では None
pub material: Option<String>
// PageTiffs に足す
pub unprinted: Vec<UnprintedPlate>
pub struct UnprintedPlate { pub name: Vec<u8>, pub role: PlateRole }
```

## 不変条件

- I1: version 1 の `plates.json` は、受けつける入力と拒む入力の集合、TIFF のバイト列、標準エラーの文面が今と同じである。
- I2: 刷らない線の版は、製版の成功時に TIFF を一つも持たず、版名が必ず報告に出る。
- I3: 製版に成功したとき、ほかの版の TIFF は、刷らない線の版を PDF と `plates.json` の両方から取り除いた入力の TIFF とバイト一致する。
- I4: version 2 で `material` だけが違う二つの入力は、同じ TIFF を返す。
- I5: version 3 以上、知らない用途、知らないキー、欠けたキーでは、TIFF を一つも公開しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| version 1 に用途 `cut`、 version 1 に `material` | エラー | I1, I5 |
| version 2 で `plates` が空、特色の無い PDF | C、M、Y、K の TIFF、警告なし | I2 |
| version 2 で `cut` が一つ、線はオーバープリント | C、M、Y、K の TIFF、`cut` の警告が一行 | I2, I3 |
| 同じ PDF で線がオーバープリントでない | エラー、TIFF なし | I3 |
| オーバープリントでない線が描画領域の外だけにある | 成功 | I3 |
| `cut` の版がジョブの `plates` にもある | 描画の前にエラー | I2 |
| `material` が `null`、`"金 1 号"`、`""` | 成功、成功、エラー | I4, I5 |
| version 3、用途 `die`、`maxUm` の無い version 2、`maxUm` が 100 の `cut` | エラー | I5 |

## 受けいれ条件

- A1: `foil` に `material` を持つ版、`deboss`、`cut` を一つずつ含む version 2 の本を `shem rip` で製版でき、`foil` と `deboss` の TIFF だけが CMYK の 4 版に加わる。
- A2: A1 の出力を `shem rip-check` が合格とし、JSON の `unprintedPlates` に `cut` の版が載る。
- A3: Golem の version 2 の出力を固定した共同の fixture で、両リポジトリの読み書きが一致する。

## テスト設計

- `adr0145_i1_version_1_is_unchanged` は、今の `src/rip/tests.rs` の version 1 の fixture を通し、TIFF とエラーの文面を比べる。
- `adr0145_i2_i3_unprinted_plates_have_no_tiff` は、`cut`、`crease`、`perforate` のそれぞれで、線を持つ PDF と持たない PDF の TIFF を比べる。
- `adr0145_i3_knockout_by_an_unprinted_plate_stops` は、塗り、線、シェーディングと、領域の外の線を分けて確かめる。
- `adr0145_i4_material_does_not_change_tiffs` と `adr0145_i5_unknown_fields_and_roles_stop` は、境界の表の行を一つずつ通す。
- `adr0145_a1_rip_a_version_2_book` と `adr0145_a2_rip_check_lists_unprinted_plates` は、手で組んだ PDF を CLI で動かす。
- A3 の fixture は、Golem の対の ADR の実装で作る。作った Golem のコミット、コマンドと、PDF と JSON の SHA-256 を fixture の隣に書く。それまでは手で書いた version 2 の JSON を使う。

[仕様書](../specifications.md) の「PDF からの製版」「製版コマンド」「製版ジョブの検査コマンド」を同じ変更で直す。

## トレードオフ

製版は成功として終わるので、警告を読まない利用者は、線の版が TIFF に無いことに気づかない。
それでも、線を版として渡して刷られる誤りより軽いので、エラーにはしない。

抜きの断裁線を止めるので、Illustrator などで線を抜きのまま描いた PDF は製版できない。
利用者は、線をオーバープリントにするか、別のファイルに分けて直す。

## 参考文献

- [ADR 0087](0087-planar-rip-and-tiff.md)、[ADR 0092](0092-verify-rip-output.md)、[ADR 0093](0093-offset-print-conditions.md)、[ADR 0137](0137-write-separation-plates-per-page.md)
- golem root ADR 0839「箔の種類とデボスを版に書く」、golem root ADR 0840「加工版を別の PDF に書き出す」、golem root ADR 0843「変形断裁と角丸と窓」（2026-12-30 に手元の作業ツリーで読んだ）
- [ISO 32000-2:2020](https://www.iso.org/standard/75839.html)（Separation とオーバープリント。[ADR 0087](0087-planar-rip-and-tiff.md) が参照した規格）
