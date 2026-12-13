# Megillah の仕様

この文書は[英語版の仕様](specifications.md)の機械翻訳です。英語版を正本とします。

## EPUB の読み込み

EPUB のバイト列と Limits を megillah::open に渡すと、読み取り専用の Book とその SHA-256 識別子を得られます。
既定の上限は 16,384 項目、入力 1 GiB、展開合計 2 GiB、1 項目 256 MiB です。
呼び出し側は上限を下げられます。上限を超えると resource_limit と、該当する場合は項目のパスが返ります。
コアはアーカイブをメモリ上で読み込みます。危険なアーカイブパスを拒み、暗号化された本や固定レイアウトの本を未対応と通知します。宣言や外部実体を含む XML DTD は未対応です。

Book::contents は階層化された目次を返します。Book::chapter は spine の 0 始まりの位置を受け取り、章の表示用の木を返します。Book::resolve は参照を manifest と照合し、内部パスと任意のフラグメントを返します。

## EPUB の検証

コマンドラインからは `megillah validate <EPUB>` を実行し、Rust からは `megillah::validate_epub` を呼び出します。どちらも読み取り可能な通常ファイルを EPUBCheck で検査します。既定では PATH 上の `epubcheck` を使います。`--epubcheck <PATH>` または `ValidationOptions::epubcheck` で実行ファイルを指定できます。検査中に入力を書き換えず、GUI が使えない環境でも実行できます。[ADR 0004](adr/0004-epub-validation-cli-and-library.md)

出力の既定形式は `human` で、人が読むテキストとしてレポートを表示します。明示的に選ぶときは `--format human` を使います。`--format text` は `human` の別名です。`--format json` は構造化されたレポートを出力します。[ADR 0005](adr/0005-default-validation-output-to-human.md)

レポートには検査器の版、重大度別の件数、メッセージ、位置が含まれます。`--format json` では、不明な行・列を `null` で表します。各診断の `source_code` には EPUBCheck の識別子が入り、原因が対応表にある診断の `code` には `M09100` のような Megillah の識別子が入ります。段階の2桁は入力が `01`、適合検査が `09`、検査器の実行とレポートが `10` です。対応表にない診断は元のメッセージと位置を保ち、Megillah のコードは `null` になります。

コマンドの終了コードは成功が 0、適合検査でのエラーが 1、引数や実行のエラーが 2 です。`--fail-on-warnings` を指定すると、警告がある場合も 1 になります。検査を完了したレポートは標準出力に、実行エラーは標準エラーに出します。Rust API は、検査を完了した場合は適合検査のエラーもレポートで返し、実行に失敗した場合はコード付きの `ValidationError` を返します。

## 章の描画

リーダーは、書籍内の CSS の一部、内部フォントと画像、ルビ、基本的な MathML を使ってリフローの XHTML をオフラインで描画します。
未対応の内容では代替テキストを描画し、該当する場合は元の項目を示します。
書籍内のスクリプト、フォームの送信、外部リソースの読み込み、ネイティブホストへの命令は無効です。

## ホストへの組み込み

Book から Reader を作ると、単体版と共通の状態 API で移動と描画ができます。
Reader::document は、スクリプトを無効にした分離 iframe に表示します。内部リンクには data-megillah-href 属性が付きます。ホストはクリックを処理して、その値を Reader::follow に渡せます。
現在の Position から SHA-256 識別子、spine の 0 始まりの位置、省略可能な要素 ID、要素内の UTF-8 バイト位置を保存できます。ホストは保存した位置を Reader::restore に渡せます。本のハッシュが異なる場合は現在の位置に留まります。

macOS アプリはローカルの EPUB を選んで開き、ユーザーのローカルアプリケーションデータに位置を保存します。章の表示には同じライブラリを使います。Aleph アプリへの組み込みは [ADR 0001](adr/0001-epub-reader.md)で扱います。
