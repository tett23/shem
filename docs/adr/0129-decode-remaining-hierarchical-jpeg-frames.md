# ADR 0129: PDF の DCTDecode で残る階層 JPEG フレーム（SOF6、SOF7、SOF13〜15）を復元する

Status: accepted-pending

## 文脈

[ADR 0106](0106-decode-hierarchical-jpeg.md) と [ADR 0115](0115-decode-multicomponent-hierarchical-jpeg.md) は、8 ビット 1・3・4 成分の階層 JPEG について、順次ハフマンの基準フレーム（SOF0 と SOF1）と差分順次ハフマンフレーム（SOF5）の復元を導入した。
しかし、[ロードマップ](../roadmap.md) には、残る階層フレームである SOF6（差分プログレッシブ DCT・ハフマン符号）、SOF7（差分可逆・ハフマン符号）、SOF13（差分順次 DCT・算術符号）、SOF14（差分プログレッシブ DCT・算術符号）、SOF15（差分可逆・算術符号）が未対応のまま残っている。

本 ADR は、`ADR 0106` と `ADR 0115` が導入した階層デコーダーの枠組みと既存の非階層プログレッシブ・可逆・算術符号の実装を再利用し、残るすべての階層 JPEG フレームを復元する範囲と規則を決める。

## 調査した事項

現在の階層復元と非階層復元の実装を調べ、対応外の箇所と再利用できる処理を確かめた。

### 既存の階層経路と非対応箇所

- [JPEG パーサー](../../src/jpeg.rs) の `parse` は、`0xC6..=0xC7 | 0xCD..=0xCF`（SOF6、SOF7、SOF13〜15）を `unsupported` で拒み、フレーム受理の分岐は `0xC0..=0xC3 | 0xC5 | 0xC9..=0xCB` に限っている。
- 同 `parse_frame` は、`progressive` を `0xC2 | 0xCA`、`lossless` を `0xC3 | 0xCB`、`differential` を `marker == 0xC5` だけに割り当てている。
- 同 `parse_sos` は、階層内（`is_hierarchical`）で同一成分の 2 回目以降の走査を `component.quant.is_some()` で拒み、プログレッシブフレームの複数走査を通さない。
- [階層デコーダー](../../src/jpeg/hierarchy.rs) の `Hierarchy::check_frame` は、`frame.lossless || frame.progressive || frame.coding != Coding::Huffman` をすべて `unsupported` にしている。
- 同 `Hierarchy::complete` は、常に `plane(fc, frame.precision, frame.differential)` を呼んで DCT 係数の逆変換を前提としており、`frame.lossless` の `fc.plane` を扱わない。

### 再利用できる非階層デコーダーと差分モードの差異

既存の非階層デコーダーおよび `thorfdbg/libjpeg` の実装から、差分フレーム（ITU-T T.81 Annex J）における差分復号の違いを確認した。

- **差分順次・プログレッシブ DCT（ハフマン・算術符号）**: T.81 Annex J（J.2.3.1）では、差分フレームの DC 係数は隣接ブロック間の予測を行わず、復号した差分をそのまま量子化 DC 値とする。
  - [ハフマン復号](../../src/jpeg.rs) の `decode_sequential` は既に `differential` 引数で予測を省いているが、プログレッシブ用の `decode_dc_first` は常に `predict(*dc_pred, diff)` を呼ぶ。
  - [算術符号復号](../../src/jpeg/arith.rs) の `dc_difference` は `prediction.last_dc = (prediction.last_dc + v) & 0xFFFF` を常に累算している。`thorfdbg/libjpeg` の `ACSequentialScan::DecodeBlock`（`codestream/acsequentialscan.cpp` L615-L620）でも、差分時は `prevdiff = diff` で文脈更新を保ちつつ `prevdc = diff` と置き換える。
  - `decode_dc_refine`、`decode_ac_first`、`decode_ac_refine`（ハフマンと算術符号の双方）は、ブロック間 DC 予測を使わないため非差分と同一である。
- **差分可逆（SOF7、SOF15）**: T.81 Annex J（J.2.3.2）では、差分可逆フレームは空間予測子を使わず、`SOS` の予測子 `Ss` は `0` となる（`thorfdbg/libjpeg` の `marker/scan.cpp` L300-L311 および `codestream/predictorbase.hpp` L69 参照）。
  - [可逆ハフマン復号](../../src/jpeg/lossless.rs) の `reconstruct_sample` は現在 `psv` 1〜7 の空間予測または `initial` を加算しており、`psv == 0` の無予測経路を持たない。
  - [可逆算術符号復号](../../src/jpeg/arith.rs) の `decode_lossless_scan` は、`LosslessStatistics` の文脈に使う `left` と `above` が予測後の値ではなく復号した差分 `difference` そのものであるため、空間予測を 0 に変えるだけで SOF15 のエントロピー復号にそのまま使える。
  - 点変換 `Pt`（`scan.al`）が非ゼロのとき、非差分可逆（SOF3、SOF11）は `0..=255` に切り詰めて左シフトするが、差分可逆（SOF7、SOF15）の標本は 2 の補数の符号付き 16 ビット差分であり、`(sample as u16).wrapping_shl(pt)` で $2^{16}$ を法として左シフトする。

なお、[Cargo.toml](../../Cargo.toml) には `[dependencies]` が空で、外部クレートへ依存していない。

## 実装すること

[Cargo.toml](../../Cargo.toml) のゼロ依存方針を維持したまま、`DCTDecode` の階層 JPEG 復元を 8 ビットの 1・3・4 成分の残る全フレームへ拡張する。

| マーカー | 方式 | 符号化 | 階層内での役割 |
| --- | --- | --- | --- |
| `0xC0` (SOF0)、`0xC1` (SOF1) | 順次 DCT | ハフマン | 基準フレーム（既存） |
| `0xC2` (SOF2) | プログレッシブ DCT | ハフマン | 基準フレーム（追加） |
| `0xC3` (SOF3) | 可逆 | ハフマン | 基準フレーム（追加・1×1 標本化） |
| `0xC5` (SOF5) | 差分順次 DCT | ハフマン | 差分フレーム（既存） |
| `0xC6` (SOF6) | 差分プログレッシブ DCT | ハフマン | 差分フレーム（本 ADR で追加） |
| `0xC7` (SOF7) | 差分可逆 | ハフマン | 差分フレーム（本 ADR で追加・1×1 標本化） |
| `0xC9` (SOF9) | 順次 DCT | 算術符号 | 基準フレーム（追加） |
| `0xCA` (SOF10) | プログレッシブ DCT | 算術符号 | 基準フレーム（追加） |
| `0xCB` (SOF11) | 可逆 | 算術符号 | 基準フレーム（追加・1×1 標本化） |
| `0xCD` (SOF13) | 差分順次 DCT | 算術符号 | 差分フレーム（本 ADR で追加） |
| `0xCE` (SOF14) | 差分プログレッシブ DCT | 算術符号 | 差分フレーム（本 ADR で追加） |
| `0xCF` (SOF15) | 差分可逆 | 算術符号 | 差分フレーム（本 ADR で追加・1×1 標本化） |

### パーサーとフレーム種別の拡張

- [src/jpeg.rs](../../src/jpeg.rs) の `parse` で、DHP が無い場合（`hierarchy.is_none()`）はすべての差分マーカー（`0xC5..=0xC7 | 0xCD..=0xCF`）を `unsupported` エラーのまま拒む。
- DHP の後では `0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF` を受け付け、`parse_frame` で `progressive` に `0xC6 | 0xCE`、`lossless` に `0xC7 | 0xCF`、`differential` に `0xC5..=0xC7 | 0xCD..=0xCF` を含める。
- [Hierarchy::check_frame](../../src/jpeg/hierarchy.rs) の非順次ハフマン拒否を外し、8 ビット精度、DHP との成分数・ID・順序・サンプリング一致、基準フレームと差分フレームの順序、および EXP 寸法整合をすべての階層方式に共通適用する。

### 走査解析と復号の拡張

- `parse_sos` は、非差分可逆フレームでは `Ss` を `1..=7`、差分可逆フレーム（SOF7、SOF15）では `Ss == 0` だけを許し、違反は `corrupt` エラーにする。
- 階層内で同一成分の複数走査を禁じる検査は `!frame.progressive` のときだけに適用し、順次フレーム（DCT の `quant.is_some()` および可逆の `scanned`）での重複走査は引き続き拒みつつ、プログレッシブフレーム（SOF2、SOF6、SOF10、SOF14）の複数走査を許す。
- `decode_dc_first`（[src/jpeg.rs](../../src/jpeg.rs)）と `arith::dc_difference`（[src/jpeg/arith.rs](../../src/jpeg/arith.rs)）に `differential: bool` を渡し、差分フレームではブロック間の DC 累算を行わず復号値を直接格納する。算術符号の DC 文脈（`prediction.context`）は差分値 `v` の大きさで通常どおり更新する。
- [lossless::reconstruct_sample](../../src/jpeg/lossless.rs) は `psv == 0` のときに空間予測を 0 として `difference as u16` を格納し、SOF7 と SOF15 の両方で再利用する。

### 階層平面の合成と上限の保持

- `Hierarchy::complete` は `!frame.lossless` のとき既存の `plane` を呼び、`frame.lossless` のときは全成分が `fc.scanned` であることを確かめたうえで `fc.plane` を取り出す。
- 可逆フレームの点変換 `fc.point_transform` は、非差分なら `restore_point_transform(v, shift, 255)`、差分なら `v.wrapping_shl(shift)` を適用し、先行する `Reference` があれば `EXP` 展開値に `wrapping_add` で加算する。
- `MAX_SAMPLES`（`DHP` と各フレームの `parse_frame` / `allocate`）および `MAX_SCANS`（全走査の合計）の上限はすべての階層方式で維持し、可逆フレームのサンプリング係数 1×1 制限も維持する。
- 実装完了時に、[仕様書](../specifications.md) の階層 JPEG の記述を更新し、[ロードマップ](../roadmap.md) から残る階層 JPEG の項目を除く。

## 実装しないこと

- 8 ビット以外のサンプル精度（2〜7 ビット、12 ビット、16 ビット等）の階層 JPEG。
- 標本化係数が 1 を超える可逆フレーム（SOF3、SOF7、SOF11、SOF15）および行数の倍数でないリスタート間隔（[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)、[ADR 0085](0085-decode-jpeg-sof11-with-a-test-encoder.md) の制限を引き継ぐ）。
- 一部の成分だけを含む部分フレームや、フレーム間で成分集合・サンプリング係数が変わる階層構成（[ADR 0115](0115-decode-multicomponent-hierarchical-jpeg.md) と同じ前提）。
- 階層 JPEG エンコーダーのライブラリ・CLI への公開（テスト用ヘルパーのみに留める）。

## アルゴリズム

差分フレームごとの復号と合成の流れは次のとおりである。

```text
DHP (幅, 高さ, 精度=8, 成分仕様)
  └─ 基準フレーム (SOF0/1/2/3/9/10/11) ──→ Reference[comp] (0..=255)
       │
       ▼ (EXP があれば水平→垂直で T.81 J.1.1.2 展開、無ければ 1:1)
  └─ 差分フレーム:
       ├─ SOF5 / SOF13 (差分順次 DCT): DC 予測なし + IDCT(レベルシフトなし) ─┐
       ├─ SOF6 / SOF14 (差分プログレッシブ DCT): 複数走査 + DC 予測なし + IDCT ─┼─ wrapping_add(mod 2^16) → Reference[comp]
       └─ SOF7 / SOF15 (差分可逆): Ss=0 無予測 + (diff as u16) << Pt ─────────┘
  └─ finish: (sample as i16).clamp(0, 255) as u8 → upsample + color transform → Image
```

## 不変条件

- I1: ハフマン符号の残る階層フレーム（SOF6 の差分プログレッシブ DCT および SOF7 の差分可逆）は、8 ビット 1・3・4 成分の階層画像において EXP 展開と $2^{16}$ を法とする差分加算の後に ITU-T T.81 Annex J に従う期待画素と一致する。
- I2: 算術符号の階層フレーム（SOF13 の差分順次 DCT、SOF14 の差分プログレッシブ DCT、SOF15 の差分可逆）は、8 ビット 1・3・4 成分の階層画像において EXP 展開と $2^{16}$ を法とする差分加算の後に ITU-T T.81 Annex J に従う期待画素と一致する。
- I3: 既存の標本数上限（`MAX_SAMPLES`）および走査数上限（`MAX_SCANS`）、不正フレーム（DHP 外の差分 SOF、基準前の差分、`Ss != 0` の差分可逆、DHP との成分・寸法不整合、可逆のサンプリング > 1）、8 ビット以外の非対応ビット深度、および切り詰め入力は panic せずエラーを返し、既存の非階層 JPEG および SOF0/SOF1/SOF5 階層 JPEG の出力を変えない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 最小 1×1（EXP なし `SOF2→SOF6`、`SOF3→SOF7`、`SOF9→SOF13`、`SOF10→SOF14`、`SOF11→SOF15`） | T.81 Annex J から独立に求めた期待画素と一致 | I1, I2 |
| EXP 倍率（1×1→2×2→3×3 奇数展開、`0x10` 水平のみ、`0x01` 垂直のみ、`0x11` 両軸） | 水平・垂直の切り捨て平均と端複製を含む期待画素と一致 | I1, I2 |
| 多成分（3 成分 4:2:0 の `SOF2→SOF6`・`SOF10→SOF14`、3 成分 4:4:4 および 4 成分 APP14 YCCK の `SOF0→SOF13`・`SOF3→SOF7`・`SOF11→SOF15`） | 色差補間と色変換後の RGB / CMYK 画素が一致 | I1, I2 |
| 複数走査と点変換（SOF6・SOF14 の DC 初回 + DC 精緻化 + AC 初回/精緻化・負の DC、SOF7・SOF15 の `Pt > 0`） | 期待画素と一致 | I1, I2 |
| 非対応ビット深度（12 ビットまたは 2 ビットの DHP / SOF6 / SOF7 / SOF13〜15） | `unsupported` エラーを返す | I3 |
| 上限超過（`MAX_SAMPLES` を超える中間フレーム、`MAX_SCANS` を超えるプログレッシブ階層） | エラーを返す | I3 |
| 不正フレーム・走査（DHP 外の SOF6/7/13〜15、基準前の差分、`Ss != 0` の SOF7/15、DHP と矛盾する EXP 寸法、可逆でサンプリング > 1、走査なし可逆フレーム） | エラーを返す | I3 |
| 切り詰め入力（SOF6/7/13〜15 のマーカー途中やエントロピー符号データ途中で終端） | panic せずエラーを返す | I3 |
| 既存の非階層 JPEG（SOF0〜3、9〜11）および既存階層 JPEG（`adr0106`・`adr0115`） | 従来と同一の画素列を返す | I3 |

## 受けいれ条件

- A1: `cargo test` が通り、`adr0129_i1_*`、`adr0129_i2_*`、`adr0129_i3_*` および既存の全テストで独立計算した期待画素（および `thorfdbg/libjpeg` で生成した検証試料との照合）と一致する。
- A2: [Cargo.toml](../../Cargo.toml) に外部依存を追加せず、`cargo clippy --all-targets` および文書検査を通す。

## テスト設計

テストは [src/jpeg/hierarchical_tests.rs](../../src/jpeg/hierarchical_tests.rs)（または同モジュールから分割したテストサブモジュール）に置き、実装前に失敗を確認してから実装を進める。

- `adr0129_i1_a1_huffman_hierarchical_progressive_and_lossless`: 1×1、EXP 倍率（水平・垂直・両軸・1:1）、3 成分 4:2:0 と 4 成分 APP14 YCCK、DC/AC 初回・精緻化を含む SOF6、および `Pt = 0`・`Pt > 0` の SOF7（SOF0/SOF2/SOF3 基準）を組み立て、独立に算出した期待画素と一致することを確かめる。
- `adr0129_i2_a1_arithmetic_hierarchical_frames`: 既存の算術符号テスト符号化器または決定論的バイト列生成を用い、1×1、EXP 倍率、多成分（4:2:0 と 4:4:4/YCCK）、DAC 条件付け変更、複数走査を含む SOF13、SOF14、SOF15（SOF9/SOF10/SOF11 基準）を復元し、期待画素と一致することを確かめる。あわせて、`thorfdbg/libjpeg` で作成した検証試料とも画素が一致することを確かめる。
- `adr0129_i3_limits_errors_and_regressions`: 12 ビットおよび 2 ビットの非対応精度、`MAX_SAMPLES` / `MAX_SCANS` 超過、DHP 外の SOF6/7/13〜15、`Ss != 0` の SOF7/15、EXP 寸法不整合、可逆サンプリング > 1、走査なしフレーム、各方式の切り詰めバイト列が panic せずエラーになること、ならびに既存の非階層と `adr0106`・`adr0115` の回帰が通ることを確かめる。

## トレードオフ

- 差分可逆（SOF7、SOF15）を既存の `lossless.rs` と `arith.rs` に統合してサンプリング係数 1×1 制限を共有すると、4:2:0 などのサブサンプリング付き差分可逆には対応できないが、実装重複を避けて既存の検査とテスト資産をそのまま活かせる。将来サブサンプリング付き可逆フレームが必要になった場合は別 ADR で `lossless.rs` と `arith.rs` の MCU 走査を拡張する。
- 階層フレームの精度を 8 ビットに据え置くことで、12 ビット・16 ビット階層で必要になる `Reference` の値域表現や最終 8 ビット変換の再設計を先送りできる。

## 参考文献

- ITU-T、[T.81 の発行ページ](https://www.itu.int/rec/T-REC-T.81) と [W3C 掲載の本文](https://www.w3.org/Graphics/JPEG/itu-t81.pdf)、Table B.1、Annex F、Annex G、Annex H、Annex J。
- `thorfdbg/libjpeg`（ローカル参照リポジトリ `marker/scan.cpp`、`codestream/sequentialscan.cpp`、`codestream/acsequentialscan.cpp`、`codestream/losslessscan.cpp`、`codestream/aclosslessscan.cpp`、`codestream/predictor.hpp`）。
- [ADR 0027](0027-images-and-figures.md)、[ADR 0068](0068-inline-images-masks-and-remaining-image-forms.md)、[ADR 0085](0085-decode-jpeg-sof11-with-a-test-encoder.md)、[ADR 0106](0106-decode-hierarchical-jpeg.md)、[ADR 0115](0115-decode-multicomponent-hierarchical-jpeg.md)。
