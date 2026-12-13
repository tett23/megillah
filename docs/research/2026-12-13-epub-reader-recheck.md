# EPUB リーダーの再検証

## 概要

同じ EPUB 4 件を EPUBCheck 5.3.0 で検査し、すべてエラーと警告 0 件で通過した。macOS の 5 アプリで、縦組みとルビ、コード、MathML の数式、画像とキャプションを確認した。Thorium Reader と Kindle Previewer では 4 件とも本文から注に進み、本文へ戻れた。Apple Books、Aleph、Megillah では章内リンクの操作に問題が見つかった。調査の範囲は [Aleph ADR 0249](https://github.com/tett23/aleph/blob/a176709e775424a594b0378dd5667c25edb40fe1/docs/adr/0249-epub-reader-checks.md) に従った。

## 範囲と方法

検証環境は macOS 27.0、Thorium Reader 3.5.1、Apple Books 9.0、Kindle Previewer 4.0.3。各 EPUB に本文と注の 2 つの spine 項目を用意し、相互にリンクした。以前の試料は本文 XHTML の manifest 項目に `properties="mathml"` がなく、EPUBCheck が `OPF-014` を報告した。今回の論文にはこの宣言を入れた。

## 結果

| 試料 | 5 アプリで確認した表示 | Thorium Reader | Kindle Previewer | Apple Books | Aleph と Megillah |
| --- | --- | --- | --- | --- | --- |
| 縦組み小説 | 縦組みとルビ | 本文内リンクで往復 | 本文内リンクで脚注パネルを開き、注ページへ移動して戻りリンクで復帰 | リンク操作後に白いページ。右矢印キーで注を表示 | 目次で往復。本文内リンクを押しても章は変わらなかった |
| 技術書 | 手順と `cargo test` | 本文内リンクで往復 | 本文内リンクで往復 | リンク操作後に白いページ。右矢印キーで注を表示 | 目次で往復。本文内リンクを押しても章は変わらなかった |
| 論文 | 見出しと MathML の式 `x + 1` | 本文内リンクで往復 | 本文内リンクで往復 | リンク操作後に白いページ | 目次で往復。本文内リンクを押しても章は変わらなかった |
| 図録 | 赤と青の画像とキャプション | 本文内リンクで往復 | 本文内リンクで往復 | リンク操作後に白いページ。右矢印キーで注を表示 | 目次で往復。本文内リンクを押しても章は変わらなかった |

Kindle Previewer は 4 件をローカルで変換し、タブレットの縦向きプレビューに Enhanced Typesetting で表示した。小説は脚注パネル上の戻りリンクを押してもパネルが開いたままだった。`Go to footnotes` で注ページを開くと、ページ上の戻りリンクで本文に戻れた。

Apple Books のリンク操作はアクセシビリティ経由で行った。読書ウインドウへの座標クリックは操作ツールからアクセシビリティエラーが返り、マウス操作でのリンク往復は判定できなかった。

Aleph と Megillah の縦組みは、アプリの縦組み設定をオンにして確かめた。両アプリで章内リンクのクリックを捕捉できなかった原因は、[章内リンクの追試](2026-12-13-wkwebview-epub-links.md) に記録した。

## 再現手順

各ファイルに `epubcheck <fixture.epub>` を実行する。同じファイルを各リーダーで開き、表の表示項目と「注へ」「本文へ戻る」の順での移動を確かめる。

| 試料 | SHA-256 |
| --- | --- |
| `01-vertical.epub` | `147d4cd79ab94b2930a0f11dd521386b6f1951df1043aab068b6038c7edc3959` |
| `02-technical.epub` | `185884cc32aaca18fa1c4879bffa284d6fe1e38de989163c95bb9c327afb87dc` |
| `03-paper.epub` | `6d2290ee53580ba770e7dd8835b6655eade937ac4c241b9c35f69fba6f863e5e` |
| `04-catalog.epub` | `eaec6520e2c6fa5aa1b35a5f21f178442c9a88cd0f8f52076d147854d26feab8` |

## 参考文献

- W3C、[EPUB 3.3 勧告、2026-01-13 版](https://www.w3.org/TR/2026/REC-epub-33-20260113/)。2026-12-13 参照。
- DAISY Consortium、[EPUBCheck 5.3.0 リリースノート](https://github.com/w3c/epubcheck/releases/tag/v5.3.0)。2026-12-13 参照。
