# ADR 0014: EPUB 2.0.1 と EPUB 3.0 互換パッケージを変換せず閲覧する

Status: proposed

## 文脈

[ADR 0001](0001-epub-reader.md) で構築した Megillah の閲覧コアは、EPUB 3.3 のパッケージ文書と XHTML Navigation Document（`nav`）を前提としている。
一方、Aleph 側のプレビュー基盤を定める `aleph ADR 0259` は、書き出した EPUB 2.0.1、EPUB 3.0 互換、EPUB 3.3 を別の版へ変換せずにそのまま Megillah で開くことを求めている。

現行のコアは `version="3.0"` 以外のパッケージと `properties="nav"` を欠くマニフェストを拒否するため、EPUB 2.0.1 と一部の EPUB 3.0 互換パッケージを開けない。
そのため、表示のために別の版へ変換する迂回を採らず、既存の共有制限と安全制約を保ったまま EPUB 2.0.1 の NCX 目次と EPUB 3.0 互換パッケージを閲覧コアで直接扱う方針を決める必要がある。

## 調査した事項

`src/package.rs` の `parse_package` は `package` 要素の `version` 属性が `"3.0"` でない場合に `ErrorKind::Unsupported`（`"expected an EPUB 3 package version"`）を返す（`src/package.rs:63-65`）。
また、`read_manifest` は `properties` 属性に `"nav"` トークンを持つローカル XHTML 項目を必須とし、見つからない場合は `ErrorKind::Invalid`（`"missing navigation item"`）を返す（`src/package.rs:305-328`）。

さらに、`parse_package` は `package` 直下の先頭 3 要素が `metadata`、`manifest`、`spine` の順であることを検査し、`read_spine` は `rendition:layout` メタデータと `itemref@properties` から固定レイアウトを検出して `ErrorKind::Unsupported` で拒否する（`src/package.rs:68-80`, `409-453`）。
アーカイブ読み込みと XML 解析では、`Limits` の既定値（16,384 項目、入力 1 GiB、展開合計 2 GiB、1 項目 256 MiB）、DTD と外部実体の拒否、`META-INF/encryption.xml` の拒否、リモート資源の非読み込みを適用している（`src/lib.rs:46-63`, `src/package.rs:52-54`, `170-200`, `277-281`）。

読書位置と表示設定については、`Reader` が `Position { sha256, spine_index, element_id, utf8_offset }` と `RenderSettings`（文字サイズと縦横の書字方向）を保持し、章間リンクや設定変更後も同じ `Position` 基準で章を描画する（`src/lib.rs:127-133`, `src/reader.rs:13-60`）。
しかし、`Book` と `BookMetadata` には `package@version` や目次の取得元を外部へ伝える情報がない（`src/lib.rs:144-157`, `205-217`）。

`aleph ADR 0259` の調査では、EPUB 2.0.1 の NCX 目次・章順・本文・画像・章間リンクの表示、文字サイズ・表示幅・書字方向の変更後も同じ spine・要素 ID・本文内位置で読書を続けること、およびパッケージ文書の `version="3.0"` しか分からない本には「EPUB 3・詳細版不明」と表示し生成時の版指定と併用することが定められている（`aleph/docs/adr/0259-publication-output-previews.md:88-95`, `112-114`, `127-140`）。

## 実装すること

### パッケージ版と目次ソースの受理

`parse_package` は `package@version` として `"2.0"` と `"3.0"` を受理し、それ以外の値または欠落は `ErrorKind::Unsupported` として拒否する。
どちらの版でも、表示のためにパッケージや XHTML を別の版へ変換せず、元のアーカイブ内容をそのまま読み取る。

目次の構築は `package@version` とマニフェスト・spine の構成に応じて次の規則で選ぶ。

- `version="3.0"` でマニフェストに `properties="nav"` のローカル XHTML 項目がある場合は、従来どおり `nav` から目次を構築する。`<spine toc="...">` が併存していても `nav` を優先する。
- `version="3.0"` で `properties="nav"` がなく、`<spine toc="<id>">` が指す項目がマニフェストに存在する場合は、EPUB 3.0 互換パッケージとして NCX から目次を構築する。
- `version="2.0"` の場合は、`<spine toc="<id>">` が指す NCX 項目から目次を構築する。`version="2.0"` で `toc` 属性がない場合は `ErrorKind::Invalid` とする。
- `nav` と `toc` のいずれも存在しない場合は `ErrorKind::Invalid` とする。

### NCX 目次の解析

`<spine toc="<id>">` が指す `<item>` は、ローカルの項目かつ `media-type` が `application/x-dtbncx+xml` でなければならない。
リモート URL や異なるメディアタイプ、欠損項目を指す場合はそれぞれ `ErrorKind::Unsupported`、`ErrorKind::Invalid`、`ErrorKind::Missing` を返す。

NCX 文書は名前空間 `http://www.daisy.org/z3986/2005/ncx/` の `<ncx>` ルート要素と `<navMap>` を持ち、入れ子になった `<navPoint>` 要素から `ContentsEntry` の木を構築する。
各 `<navPoint>` からは `<navLabel><text>` の空白を正規化した見出しと、`<content src="..."/>` の URI を取得する。

`<content src="..."/>` は NCX 文書のパスを基準に `resolve_uri` で解決し、フラグメントを除いたパスが `spine` 内に含まれることを検査する。
`<navPoint>` の入れ子深さは `nav` と同じ `MAX_TOC_DEPTH`（128）を上限とし、超過時は `ErrorKind::ResourceLimit` を返す。

### 版判別情報の公開 API

呼び出し側がパッケージから読み取れる版と目次ソースを判別できるよう、`Book` に `package_version(&self) -> PackageVersion` と `navigation_source(&self) -> NavigationSource` を追加する。
`version="3.0"` のパッケージ文書単体からは EPUB 3.0 互換か EPUB 3.3 かを一意に特定できないため、本 API はパッケージ文書が宣言する版（`Epub2` / `Epub3`）と実際に採用した目次形式（`Nav` / `Ncx`）をそのまま返す。

これにより、Aleph などの呼び出し側は、`Epub2` を EPUB 2.0.1 として扱い、`Epub3` は生成時メタデータと組み合わせるか「EPUB 3・詳細版不明」として扱える。

### 本文・資源・安全制限と読書位置の維持

EPUB 2.0.1 および EPUB 3.0 互換でも、spine の順序、`fallback` チェーン、画像・CSS・フォントの解決、章間リンク、ならびに `Reader` の縦横書字方向・文字サイズ・表示幅変更と `Position` の保持は [ADR 0001](0001-epub-reader.md) と共通の仕組みを使う。
EPUB 2.0.1 の XHTML（XHTML 1.1 等）や OPF に `<!DOCTYPE html>` 以外の DOCTYPE が含まれる場合でも、外部 DTD や外部実体参照を含むものは引き続き `ErrorKind::Unsupported` として拒否する。

共有制限（16,384 項目、入力 1 GiB、展開合計 2 GiB、1 項目 256 MiB）、宣言値と実展開量の検査、外部通信・スクリプト・フォーム送信の無効化、`xml:base` と `<base href>` の拒否、暗号化と固定レイアウトの拒否はすべての版で同一に適用する。
異なる版や異なるハッシュの本へ `Position` を引き継ぐ場合は、`Reader::resume` の既存仕様どおり `Resume::DifferentEdition` として扱う。

## 実装しないこと

EPUB 2.0.1 から EPUB 3.x への自動変換および再パッケージングは行わない。
`package@version` が `"2.0"` と `"3.0"` 以外の版のサポートは対象外とする。

NCX の `<pageList>` と `<navList>`、および OPF 2.0 の `<guide>` 要素を用いた独立したランドマーク UI は追加しない。
また、[ADR 0009](0009-strict-epub-validation-for-store-submission.md) が定めるストア提出向けの厳格な規格検証（`validate_epub`）への EPUB 2.0.1 対応は本 ADR には含めない。

## 型とデータ構造

公開 API に追加する版情報と目次ソースの型を次の形で定義する。

```text
PackageVersion = Epub2 | Epub3
NavigationSource = Nav | Ncx
```

`Book` には次の読み取り専用メソッドを追加し、既存の `BookMetadata`、`ContentsEntry`、`Position` の構造は変更しない。

```text
Book::package_version(&self) -> PackageVersion
Book::navigation_source(&self) -> NavigationSource
```

## 不変条件

- I1: `package@version` が `"2.0"` または `"3.0"` であり有効な目次を持つリフロー型 EPUB は、別の版へ変換せずに開き、spine 順の章・画像・章間リンクを解決できる。
- I2: `version="3.0"` で `properties="nav"` と `<spine toc>` の両方があるパッケージは `nav` を優先し、`nav` がなく `<spine toc>` のみがあるパッケージは NCX を目次として採用する。
- I3: NCX の `<navPoint>` のリンク先が `spine` 外を指す場合、入れ子深さが 128 を超える場合、または `Limits`（16,384 項目、入力 1 GiB、展開合計 2 GiB、1 項目 256 MiB）を超える場合はエラーを返し、ホストへファイルを書き出さない。
- I4: EPUB 2.0.1 および EPUB 3.0 互換であっても、外部通信、スクリプト、DTD・外部実体、`xml:base`、暗号化（`META-INF/encryption.xml`）、固定レイアウトは拒否または無効化する。
- I5: 文字サイズ・表示幅・書字方向を変更しても、同じ本の `Position`（`sha256`、`spine_index`、`element_id`、`utf8_offset`）が維持され、異なる版や異なるハッシュの本には適用されない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `version="2.0"` と有効な NCX | `PackageVersion::Epub2`・`NavigationSource::Ncx` で開く | I1 |
| `version="3.0"` で `nav` と NCX が併存 | `NavigationSource::Nav` を採用 | I2 |
| `version="3.0"` で `nav` なし・NCX のみ | `PackageVersion::Epub3`・`NavigationSource::Ncx` で開く | I2 |
| `version="2.0"` または `"3.0"` で `nav` も `toc` もなし | `invalid_epub` | I1, I2 |
| `version="1.0"` または `"4.0"` | `unsupported` | I1 |
| NCX `<navMap>` の `navPoint` が空 | `invalid_epub` | I3 |
| NCX `<navPoint>` の深さが 128 | 制限内として開く | I3 |
| NCX `<navPoint>` の深さが 129 | `resource_limit` | I3 |
| NCX `<content src>` が `spine` 外 | `invalid_epub` | I3 |
| 1 項目の展開長が 256 MiB 超過 | `resource_limit` | I3 |
| EPUB 2.0.1 に外部 DTD または暗号化あり | `unsupported` | I4 |
| 設定変更後の `Position` 再参照 | 同じ `spine_index`・`element_id`・`utf8_offset` を保持 | I5 |

## 受けいれ条件

- A1: EPUB 2.0.1 の書籍（`version="2.0"`、NCX 目次、本文 XHTML、画像、章間リンク）を変換なしで開き、目次階層、spine 順の本文、画像表示、章間リンクの往復が動作する。
- A2: `properties="nav"` を持たず `<spine toc>` のみを持つ EPUB 3.0 互換パッケージを開き、NCX 由来の目次と `PackageVersion::Epub3`・`NavigationSource::Ncx` を取得できる。
- A3: EPUB 2.0.1 と EPUB 3.0 互換の書籍で文字サイズ・表示幅・書字方向を変更した後も、同じ spine、要素 ID、UTF-8 バイト位置で読書を継続できる。

## テスト設計

単体テストおよび結合テストでは、最小の EPUB 2.0.1（OPF 2.0 + NCX）と EPUB 3.0 互換（OPF 3.0 + NCX のみ / `nav` 併存）のフィクスチャを用意して検証する。

- `adr0014_i1_opens_epub2_ncx_without_conversion`: `version="2.0"` の EPUB 2.0.1 フィクスチャを開き、`PackageVersion::Epub2`、`NavigationSource::Ncx`、spine 順、目次階層を確かめる。
- `adr0014_i1_rejects_unsupported_package_versions`: `version="1.0"` と `"4.0"` が `ErrorKind::Unsupported` を返すことを確かめる。
- `adr0014_i2_prefers_nav_over_ncx_and_falls_back_to_ncx`: `version="3.0"` で `nav` と NCX が両方ある場合は `Nav`、NCX のみの場合は `Ncx`、どちらもない場合は `ErrorKind::Invalid` となることを確かめる。
- `adr0014_i3_ncx_depth_spine_target_and_resource_limits`: NCX の深さ 128 受理・129 拒否（`ResourceLimit`）、空 `navMap` 拒否、`spine` 外ターゲット拒否、および `Limits` 超過時の拒否を確かめる。
- `adr0014_i4_rejects_external_entities_encryption_and_fixed_layout_on_epub2`: EPUB 2.0.1 フィクスチャに外部 DTD、`META-INF/encryption.xml`、外部通信、スクリプト、`xml:base` を含めたとき、拒否または無効化されることを確かめる。
- `adr0014_i5_preserves_position_across_settings_and_isolates_editions`: `Reader` で `Position` を設定後に `RenderSettings`（文字サイズ・書字方向）を変更しても位置が変わらないこと、別版・別ハッシュの書籍へは `Resume::DifferentEdition` となることを確かめる。
- `adr0014_a1_epub2_ncx_chapters_images_and_links`: EPUB 2.0.1 書籍で目次遷移、画像資源の解決、章間リンクの移動と戻る操作が動作することを確かめる。
- `adr0014_a2_epub3_compat_ncx_only_package`: `nav` なしの EPUB 3.0 互換パッケージで目次・本文・`PackageVersion::Epub3`・`NavigationSource::Ncx` を取得できることを確かめる。
- `adr0014_a3_layout_changes_preserve_reading_position`: EPUB 2.0.1 と EPUB 3.0 互換の書籍で文字サイズ・書字方向を切り替えて再描画しても、同じ `spine_index`・`element_id`・`utf8_offset` を維持することを確かめる。

## トレードオフ

`version="3.0"` で `nav` を持たず NCX のみを持つパッケージを開けるようにすると、EPUB 3.3 仕様に厳密には適合しないパッケージも閲覧コアでは受理される。
しかし、ストア提出向けの厳格な適合検査は [ADR 0009](0009-strict-epub-validation-for-store-submission.md) の `validate_epub` に分離されているため、閲覧コア側では既存の EPUB 3.0 互換書籍を開ける実用性を優先する。

また、パッケージ文書の `version="3.0"` だけでは EPUB 3.0 互換と EPUB 3.3 を一意に区別できない。
そのため、表示上の正確な版判別には `aleph ADR 0259` のように生成時の版メタデータと組み合わせて運用する前提を置く。

## 参考文献

- [Open Packaging Format (OPF) 2.0.1](https://idpf.org/epub/20/spec/OPF_2.0.1_draft.htm)
- [ANSI/NISO Z39.86-2005 (NCX)](https://www.niso.org/standards/z39-86-2005)
- [EPUB 3.3](https://www.w3.org/TR/epub-33/)
- [ADR 0001: EPUB 3.3 の閲覧コアを単体版と Aleph で共用する](0001-epub-reader.md)
- [ADR 0009: ストア提出に耐える EPUB 厳格検証とストア別プロファイルを組み込む](0009-strict-epub-validation-for-store-submission.md)
- `aleph ADR 0259` (`docs/adr/0259-publication-output-previews.md`)
