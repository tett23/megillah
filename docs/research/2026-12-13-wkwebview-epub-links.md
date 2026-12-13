# Aleph と Megillah の章内リンクが反応しない原因

## 概要

macOS 27.0 の WKWebView で、スクリプトを sandbox で禁止した章表示の iframe では、親ページが子文書に登録した入力イベントのリスナーが呼ばれなかった。Aleph と Megillah はこのリスナーから章移動を要求するため、本文リンクを押しても Rust 側に `follow` が届かなかった。検証用ビルドで iframe のスクリプト制約だけを変え、章文書の CSP を保ったところ、同じリンクで両アプリとも往復できた。

## 範囲と方法

[前回の EPUB 比較](2026-12-13-epub-reader-recheck.md) で使った小説と技術書を使用した。固定したソースから一時コピーを作り、親ページと章文書の入力イベント、リンクハンドラが取り出したリンク先、Megillah のネイティブ側の IPC とナビゲーションを記録した。目次ボタンは親ページの入力対照として使った。

両アプリは `sandbox="allow-same-origin"` を持つ `srcdoc` iframe に章を置き、読み込み後に親から `contentDocument` に `click` リスナーを登録する。Aleph はそこで `isTrusted` を確認してから IPC を呼ぶ。章の HTML は共有コアが生成し、CSP でも章文書のスクリプトを制限する。[Aleph のリンク処理](https://github.com/tett23/aleph/blob/083c215d7d1bec33dea6f78b41916b6ebf2192af/app/preview/epub.ts#L10-L40)・[Megillah のリンク処理](https://github.com/tett23/megillah/blob/b10754e6a6baac352d4707522c37387adea1290d/src/bin/desktop/shell.html#L119-L132)・[Megillah の CSP](https://github.com/tett23/megillah/blob/b10754e6a6baac352d4707522c37387adea1290d/src/reader.rs#L62-L82)

## 観測結果

| 条件 | 観測 |
| --- | --- |
| 両アプリの元の sandbox 設定 | `contentDocument.URL` は `about:srcdoc` で、リンク要素は取得できた。座標クリックで子文書の `pointerdown` や `click` が記録されず、リンク処理にも進まなかった。 |
| キー操作の対照 | 親ページから対象のリンクにフォーカスを当てられた。Enter を押しても子文書の `keydown` や `click` は記録されず、章は変わらなかった。 |
| 親ページの目次ボタン | 両アプリで `isTrusted=true` の `pointerdown` と `click` を記録し、章を切り替えられた。 |
| 同じ Aleph WKWebView に置いた合成ボタン 2 個 | CSP を両方とも `default-src 'none'` にした。sandbox でもスクリプトを禁止したボタンはイベント記録なし。`allow-scripts` を sandbox に足したボタンには `isTrusted=true` の `pointerdown` と `click` が届いた。 |
| 合成 EPUB の章 iframe にだけ `allow-scripts` を足した対照 | Aleph の技術書と Megillah の小説で `isTrusted=true` の `click` と `follow` を往復とも記録した。章文書の CSP と Rust のリンク解決処理は同じものを使った。 |

元の Megillah ではリンクを操作しても `follow` の IPC はなく、カスタムスキームのフォールバックもナビゲーションハンドラに届かなかった。対照では `note.xhtml#note` が spine 1 の `note` に、`main.xhtml#start` が spine 0 の `start` に解決された。別の Rust 検査で `Reader::follow` を直接呼ぶと 4 件とも往復できた。[Megillah の IPC とナビゲーション処理](https://github.com/tett23/megillah/blob/b10754e6a6baac352d4707522c37387adea1290d/src/bin/desktop/mod.rs#L282-L300)

## 再現と残る範囲

元の設定で対象の章を開き、親ページから子文書に捕捉フェーズで `pointerdown` と `click` のリスナーを登録する。「注へ」を押した後、目次ボタンとイベント記録を比べる。合成試料専用の対照ビルドで結果を比較した。本番の iframe 隔離が満たすべき条件の検証と、WebKit 内部でリスナーが呼ばれない箇所の特定は、この調査の範囲外とした。

## 参考文献

- WHATWG、[HTML Standard の iframe sandbox](https://html.spec.whatwg.org/multipage/iframe-embed-object.html#attr-iframe-sandbox)。2026-12-13 参照。
- WHATWG、[DOM Standard の isTrusted](https://dom.spec.whatwg.org/#dom-event-istrusted)。2026-12-13 参照。
