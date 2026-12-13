# ストア配信前に確認する EPUB の条件

## 概要

Megillah の `validate` を公開前に使うとき、EPUBCheck の警告と、入稿先固有の条件をどこで検査できるかを調べた。現行の既定では警告だけの EPUB が通る。[P11]四つのストアの公式資料には、EPUBCheck の規格検査とは別に、画像や数式、ファイルサイズ、変換後のプレビューについて条件がある。各ストアへの入稿と変換後の表示は今回の調査では確認していない。

## 範囲と方法

Kindle Direct Publishing、Apple Books、Kobo Writing Life、Google Play Books の公式入稿資料を 2026-12-13 に取得し、EPUBCheck の CLI リファレンスと W3C EPUB 3.3 の manifest の規則を照合した。検索語には各ストア名に加え `EPUB validation`、`MathML`、`interior image requirements`、`file size` を使った。

Megillah はコミット `e4eccd1a0f499155297af46876980408b8c04b30` の検証コードと実機ビルドを調べた。ローカルでは EPUBCheck 5.3.0 を使い、合成 EPUB が返す診断と終了コードを照合した。入稿アカウントの設定、配信契約、商用書籍の本文、アクセシビリティ適合性の審査は調査範囲外とした。

## 詳細

| 対象 | 公式資料または実行から確認したこと | 根拠 | 範囲 |
| --- | --- | --- | --- |
| EPUBCheck | 既定では警告だけなら終了コード 0。`--failonwarnings` を指定すると終了コード 1 | [P1]、実測 | EPUB 規格への適合性を検査する |
| Kindle Direct Publishing | EPUB の事前検証に Kindle Previewer を案内し、Enhanced Typesetting は MathML の `maction`、`mglyph`、`mlongdiv`、`msgroup`、`mstack` を非対応とする | [P2]・[P3] | MathML の根拠資料はリフロー型が対象。変換後の端末別表示は Previewer で確認する |
| Apple Books | 提出する EPUB に最新の EPUBCheck の通過を求める。内蔵の画像に幅 × 高さ 5,600,000 ピクセルの上限がある | [P4]・[P5] | 表の画像上限は EPUB 内の画像が対象。別ファイルで入稿する表紙は別の条件に従う |
| Kobo Writing Life | 書籍ファイルの上限は 100 MB。公開時にバリデーションを行い、重大なエラーは修正が必要。変換後の EPUB をダウンロードしてプレビューできる | [P6]・[P7] | 公式資料の 100 MB はバイト数の換算を示していない |
| Google Play Books | EPUB 内の表紙画像と EPUBCheck による検証を求める。機能一覧では MathML と JavaScript はサポート対象外 | [P8]・[P9] | 取り込みエラーは Partner Center に出る。変換後の表示は実機で照合していない |
| EPUB 3.3 | `cover-image` は画像を表紙として特定するプロパティ。`mathml` と `scripted` は該当する manifest 項目に必要。`scripted` はフォームを含みうる | [P10] | Google の入稿資料は OPF の識別方法を指定していない |

Google Play Books 向けの表紙を `cover-image` で識別することと、フォームを含みうる `scripted` を入稿前に弾くことは Megillah の保守的な規則として提案する。Kobo のサイズを十進のバイト数で検査することも Megillah の規則とする。

## 再現と残る問い

既存の合成論文 EPUB の `EPUB/book.opf` で `dc:identifier` の値だけを `urn:uuid:invalid-uuid` に変更した。変更前の EPUB の SHA-256 は `6d2290ee53580ba770e7dd8835b6655eade937ac4c241b9c35f69fba6f863e5e`、試した変更後の EPUB の SHA-256 は `82ed31be003c30c01a5441f46341948ce96ed404398e270c0ec1dbedb10e5521`。既存の合成試料の作り方は[閲覧の再検証](2026-12-13-epub-reader-recheck.md)にある。

~~~sh
epubcheck --version
epubcheck --json corrected.json 03-paper.epub
epubcheck --usage --failonwarnings --json usage.json 03-paper.epub
epubcheck --json default.json warning.epub
epubcheck --failonwarnings --json strict.json warning.epub
megillah validate warning.epub --format json
megillah validate warning.epub --format json --fail-on-warnings
~~~

| 環境とコマンド | 終了コード | 重大度と識別子 |
| --- | --- | --- |
| EPUBCheck 5.3.0、変更前の論文 | 0 | fatal・error・warning・usage は各 0 件 |
| EPUBCheck 5.3.0、変更前の論文、`--usage --failonwarnings` | 0 | usage 1 件、`ACC-009` |
| EPUBCheck 5.3.0、変更後、既定 | 0 | warning 1 件、`OPF-085` |
| EPUBCheck 5.3.0、変更後、`--failonwarnings` | 1 | warning 1 件、`OPF-085` |
| Megillah `e4eccd1`、変更後、既定 | 0 | warning 1 件、`OPF-085` |
| Megillah `e4eccd1`、変更後、`--fail-on-warnings` | 1 | warning 1 件、`OPF-085` |

EPUBCheck の現行リファレンスには `--maxOfEachMessage` がある。手元の 5.3.0 ではこのオプションを認識しなかったため、厳格な合否判定でこの引数を必須にする根拠には使わない。[P1]

各ストアの入稿時に使われる検査器の正確な版、公開資料にない変換規則、端末ごとの表示は未確認である。自動検査で問題が出なかった EPUB は対象ストアのプレビューと入稿画面でも確認する。

## 参考文献

- [P1] W3C、[EPUBCheck Command Line Interface](https://www.w3.org/publishing/epubcheck/docs/cli/)、Options、2026-12-13 参照。
- [P2] Amazon KDP、[What file formats are supported for eBook manuscripts?](https://kdp.amazon.com/en_US/help/topic/G200634390/)、EPUB、2026-12-13 参照。
- [P3] Amazon KDP、[Text Guidelines for Reflowable eBooks](https://kdp.amazon.com/en_US/help/topic/GH4DRT75GWWAGBTU)、MathML Support、2026-12-13 参照。
- [P4] Apple Books for Authors、[Publish your book from the web](https://authors.apple.com/support/4574-publish-book-from-web)、Prepare your book、2026-12-13 参照。
- [P5] Apple、[Apple Books Asset Guide, Interior Image Requirements](https://help.apple.com/itc/booksassetguide/en.lproj/itca71ad3c33.html)、2026-12-13 参照。
- [P6] Kobo Writing Life、[File Types & Sizes](https://kobowritinglife.zendesk.com/hc/en-us/articles/360059386271-File-Types-Sizes)、2026-12-10 更新、2026-12-13 参照。
- [P7] Kobo Writing Life、[Validating and Testing Your eBooks](https://kobowritinglife.zendesk.com/hc/en-us/articles/360058976112-Validating-and-Testing-Your-eBooks)、What are Validation Errors、Previewing Your Book、2026-12-13 参照。
- [P8] Google Play Books Partner Center、[Book file guidelines](https://support.google.com/books/partner/answer/3424254?hl=en-GB)、Format-specific guidelines、2026-12-13 参照。
- [P9] Google Play Books Partner Center、[EPUB files](https://support.google.com/books/partner/answer/3316879?hl=en-GB)、EPUB 3 feature support、Validating EPUB files、2026-12-13 参照。
- [P10] W3C、[EPUB 3.3](https://www.w3.org/TR/2026/REC-epub-33-20260113/)、2026-01-13 勧告、5.6.2.1 Resource properties、D.6 Manifest properties vocabulary、2026-12-13 参照。
- [P11] Megillah、[CLI の合否判定](https://github.com/tett23/megillah/blob/e4eccd1a0f499155297af46876980408b8c04b30/src/bin/validate/mod.rs#L95-L105)・[Rust の合否判定](https://github.com/tett23/megillah/blob/e4eccd1a0f499155297af46876980408b8c04b30/src/validation.rs#L104-L119)、`e4eccd1a0f499155297af46876980408b8c04b30`、2026-12-13 参照。
