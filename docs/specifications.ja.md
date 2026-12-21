# Megillah の仕様

この文書は[英語版の仕様](specifications.md)の機械翻訳です。英語版を正本とします。

## CLI の入口とヘルプ

引数なし、または `-h`/`--help` を付けて `megillah` を実行すると、人間向けのルートのヘルプ (使えるサブコマンドと `AI Help:` の節を含む) を標準出力に出し、終了コード 0 で終わります。知らないトップレベルのサブコマンドは、標準エラー出力にメッセージを出し、0 以外の終了コードで失敗します。[ADR 0016](adr/0016-cli-help-human-and-ai-json.md)

`megillah open [EPUB]` は、macOS で `desktop` feature を有効にしてビルドしたときに単体の GUI リーダーを起動します。ほかのプラットフォームや `desktop` を含まないビルドでは、標準エラー出力にエラーを出し、0 以外の終了コードで終わります。`megillah open --help` は使いかたを出し、終了コード 0 で終わります。

`megillah help [<SUBCOMMAND>...] [--human | --ai]` は、ルートのコマンドかサブコマンド (`open`、`validate`、`profile`、`profile-library`、`export`、`help`) のヘルプを出します。既定は `--human` です。`--human` と `--ai` を両方渡すと、排他のフラグのエラーで失敗します。`--ai` は 1 つの JSON オブジェクト (`schema_version: "1"`、`command`、`path`、`about`、`usage`、`args`、`options`、`subcommands`、`examples`) を標準出力に出します。知らないサブコマンドのパスでは、標準出力を空のままにし、標準エラー出力にエラーを出して、0 以外の終了コードで終わります。

## EPUB の読み込み

EPUB のバイト列と Limits を megillah::open に渡すと、読み取り専用の Book とその SHA-256 識別子を得られます。
既定の上限は 16,384 項目、入力 1 GiB、展開合計 2 GiB、1 項目 256 MiB です。
呼び出し側は上限を下げられます。上限を超えると resource_limit と、該当する場合は項目のパスが返ります。
コアはアーカイブをメモリ上で読み込みます。危険なアーカイブパスを拒み、暗号化された本や固定レイアウトの本を未対応と通知します。宣言や外部実体を含む XML DTD は未対応です。

コアはリフロー型の EPUB 2.0.1（`version="2.0"`）および EPUB 3（`version="3.0"`）のパッケージを別の版へ変換せずに開きます。EPUB 3 ではローカルの XHTML Navigation Document（`properties="nav"`）を優先し、`nav` 項目がない場合は `<spine toc="...">` が指す NCX 文書にフォールバックします。EPUB 2.0.1 では NCX を必須とします。`Book::package_version` は `PackageVersion::Epub2` または `PackageVersion::Epub3` を、`Book::navigation_source` は `NavigationSource::Nav` または `NavigationSource::Ncx` を返します。[ADR 0014](adr/0014-epub-201-and-30-compatibility.md)

Book::contents は階層化された目次を返します。Book::chapter は spine の 0 始まりの位置を受け取り、章の表示用の木を返します。Book::resolve は参照を manifest と照合し、内部パスと任意のフラグメントを返します。

## EPUB の検証

コマンドラインからは `megillah validate <EPUB>` を実行し、Rust からは `megillah::validate_epub` を呼び出します。どちらも読み取り可能な通常ファイルを EPUBCheck で検査します。既定では PATH 上の `epubcheck` を使います。`--epubcheck <PATH>` または `ValidationOptions::epubcheck` で実行ファイルを指定できます。入力を書き換えず、GUI が使えない環境でも実行できます。[ADR 0004](adr/0004-epub-validation-cli-and-library.md)

CLI は既定で `error` と `warning` を失敗として扱います。従来の `--fail-on-warnings` も同じ判定になります。`notice` と `info` は合否に影響しません。CLI と Rust の呼び出し側は `ValidationReport::passes_strict()` で同じ判定を得られます。[ADR 0009](adr/0009-strict-epub-validation-for-store-submission.md)

出力の既定形式は `human` で、`text` は別名です。`--format json` ではスキーマ版 2 のレポートを出し、`counts` に四つの重大度別の診断レコード数を入れます。EPUBCheck の `FATAL` は `error`、`USAGE` は `notice` に変換します。外部診断の識別子、元の重大度と文言は `source_code`、`source_severity`、`source_message` に残します。[ADR 0005](adr/0005-default-validation-output-to-human.md)・[ADR 0009](adr/0009-strict-epub-validation-for-store-submission.md)

エラーと警告のメッセージには原因と対象を示し、`remedy` には修正の提案か次に確認する項目を入れます。診断のパスは元の EPUB を指します。不明な行・列は JSON では `null` とし、人が読む形式では確定した範囲までを表示します。診断コードの段階は入力が `01`、適合検査が `09`、検査器の実行とレポートが `10`、ストア別の規則が `12` です。対応表にない EPUBCheck の診断の Megillah コードは `null` です。[設計原則](design-principles.md)

終了コードは、自動検査が通過した場合は 0、検査に失敗した場合は 1、引数や実行のエラーでは 2 です。完了レポートは標準出力に、実行エラーは標準エラーに出します。Rust API は完了時にレポートを返し、実行に失敗するとコード付きの `ValidationError` を返します。

### 入稿先別の検証

EPUB 3 のストア別検査では、入稿先を `--store` で繰り返し指定します。Rust では `megillah::validate_epub_for_stores` を使います。Kindle はリフロー型で非対応の MathML 要素、Apple Books は JPEG・PNG の 5,600,000 画素の上限、Kobo は EPUB の 100,000,000 バイトの上限、Google Play Books は表紙、MathML、スクリプト付きコンテンツの規則を検査します。[ADR 0009](adr/0009-strict-epub-validation-for-store-submission.md)

EPUBCheck と選択したすべてのストアの規則は、共有コアの上限を適用した同じ一時コピーを検査します。既知の問題があっても、問題のあるデータに依存しない規則を続けて判定します。レポートには SHA-256、検査器の版、実行したプロファイルと規則、未検査の規則と理由、各ストアで残るプレビュー手順が出ます。JSON のストア別レポートは `schema_version: 2` と `epubcheck` のレポート、指定順の `stores` を含みます。

## EPUB の処理時間の計測

`megillah profile <EPUB>` はファイルの読み取り、ZIP の検査と展開、パッケージの解析、spine 項目のデコード、SHA-256 の計算、章の本文とスタイルの生成にかかる時間を計測します。リーダーと同じ入力上限を使い、`desktop` feature を有効にせずに実行できます。[ADR 0006](adr/0006-profile-epub-processing.md)

既定では、spine の位置 0 の章を横組み、文字サイズ 18 CSS ピクセルで描画する時間を 1 回計測します。`--spine <INDEX>` は 0 始まりの spine の位置を指定し、`--runs <COUNT>` は試行数を 1〜100 回から指定します。試行ごとにファイルを読み取り、本を開いて章を描画します。

既定の人向けレポートは段階ごとの中央値と試行数を表示します。試行数が偶数なら中央 2 件の時間を平均し、ナノ秒未満を切り捨てます。

`--format json` のレポートは `schema_version` に 1、入力の `sha256` と `input_bytes`、`spine_index`、試行順の `samples` を出力します。各試行の値は段階ごとの経過時間をナノ秒単位の整数で表します。全試行で入力のハッシュが一致したときにレポートを出し、終了コード 0 を返します。計測に失敗したときは 1、引数が不正なときは 2 を返します。失敗の文面は、ライブラリのエラーの文面の制御文字だけを書き換えて標準エラー出力に出すので、ファイル名の引用符と `\` はそのまま出ます。[ADR 0017](adr/0017-show-quotes-unescaped-in-cli-errors.md)

Rust の `profile_epub_file` にファイルパスと `ProfileOptions` を渡すと、CLI と同じ段階と入力検査で計測し、同じ構造のレポートを返します。EPUB のバイト列をすでに持っている場合は `profile_chapter` を使います。[ADR 0011](adr/0011-reusable-rust-library-apis.md)

リポジトリは、500 ページ相当の合成文庫 EPUB 3.3（25 章 × 20 ページ × 10 段落）を開いて第 1 章を描画するまでの六段階合計時間に対して CI 性能予算を課します。`scripts/ci/measure-bunko-500p.sh` は `megillah profile --spine 0 --runs 31 --format json` を実行し、31 試行の合計時間の中央値を小数第 3 位のミリ秒で出力し、5 ms 以下であることを確かめます。[ADR 0015](adr/0015-bunko-500p-performance-budget.md)

## 本棚の処理時間の計測

`megillah profile-library <EPUB>` は、登録時の読み取り、内容の検査、登録の確定、一覧の取得、読書位置の保存、再開にかかった時間を計測します。試行ごとに空の一時本棚を使い、二章目の先頭を復元します。一章だけの本では一章目の先頭を復元します。一時ディレクトリの準備と片づけ、位置の準備、GUI の描画は計測値に含めません。[ADR 0012](adr/0012-profile-bookshelf-operations.md)

`--runs <COUNT>` には 1〜100 の試行数を指定でき、既定値は 1 です。人が読む形式では試行数と段階ごとの中央値を表示します。偶数個の中央値はナノ秒単位で切り捨てます。`--format json` は `schema_version` 1、入力の `sha256` と `input_bytes`、試行順のサンプルを出力します。各サンプルには `import_read`、`import_inspect`、`import_commit`、`list`、`save_position`、`reopen` の所要時間がナノ秒で入ります。

すべての試行が同じ入力のハッシュで完了するとレポートを出し、終了コード 0 を返します。試行の失敗、入力の変化、出力エラーでは 1 を返します。引数の誤りでは 2 を返します。失敗の文面は、ライブラリのエラーの文面の制御文字だけを書き換えて標準エラー出力に出すので、ファイル名の引用符と `\` はそのまま出ます。[ADR 0017](adr/0017-show-quotes-unescaped-in-cli-errors.md)

## 章の描画

リーダーは、書籍内の CSS の一部、内部フォントと画像、ルビ、基本的な MathML を使ってリフローの XHTML をオフラインで描画します。
未対応の内容では代替テキストを描画し、該当する場合は元の項目を示します。
書籍内のスクリプト、フォームの送信、外部リソースの読み込み、ネイティブホストへの命令は無効です。

## 章の表示領域の書き出し

`megillah export` は macOS の `desktop` または `macos-capture` 機能で、選択した EPUB の章から表示領域を一つキャプチャします。リーダーと共通の章文書を使い、スクリプトと外部通信も同じ制限を適用します。ライトモードと白背景を使い、画像とフォントを読み込んでからスナップショットを撮ります。[ADR 0003](adr/0003-export-epub-to-png-and-canvas.md)

`--spine` のインデックスは 0 始まりで、既定値は 0 です。`--anchor` を指定すると、指定の要素が書字方向に沿った表示領域の開始側にくるよう、可能な範囲でスクロールします。省略した場合は章の先頭を表示します。表示領域の既定値は 1200 × 900 CSS ピクセル、組み方向は横組み、文字サイズは 18 CSS ピクセルです。文字サイズは 10〜48 CSS ピクセルを指定できます。`--scale` は 1 または 2 で、既定値は 1 です。表示領域の寸法に倍率を掛けた出力寸法は、各辺 8192 ピクセル以下、総画素数 16777216 以下です。

PNG は sRGB の画像全体を格納します。JSON と CBOR は同じ画像を最大 512 × 512 出力ピクセルの PNG タイルに分けます。版 1 のデータには `version`、`sha256`、`spineIndex`、`anchor`、`width`、`height`、`scale`、`tiles` が入ります。各タイルには `x`、`y`、`width`、`height`、`png` が入ります。`png` は JSON では Base64、CBOR ではバイト文字列です。受信側は Canvas の描画バッファを `width` と `height` で初期化し、復号したタイルを指定の出力ピクセル座標に等倍で配置します。タイルは上の行から下の行へ進み、同じ行では左から右に並びます。

`--format cbor --stream` は CBOR Sequence を出力します。レコードはそれぞれ要素二つの配列です。`header` レコードは `tiles` を除くフィールド、`tile` レコードは一つのタイル、`end` レコードはタイル数を格納します。受信側はタイルが届くたびに描画でき、タイルが描画バッファを覆い、終了レコードの数と一致したときに完了と判断します。標準出力はヘッダーと各タイルの後にフラッシュします。

入力検査とキャプチャが成功すると出力を始めます。ファイル出力では、エンコードと書き込みの完了後にファイルを置き換えます。入力 EPUB と同じファイルを指すパスは出力先に指定できません。`--output -` は標準出力を使います。終了レコードがないか不正なストリームは未完了です。失敗の文面は、ライブラリのエラーの文面の制御文字だけを書き換えて標準エラー出力に出すので、章に無い `--anchor` の ID は `anchor "a\"b"` のように一度だけ引用符で囲まれます。[ADR 0017](adr/0017-show-quotes-unescaped-in-cli-errors.md)

Rust のホストは書籍と `ViewportOptions` を `prepare_viewport` に渡して、章の表示用文書を取得します。`PreparedViewport::with_rgba8` は sRGB RGBA8 の画素を行順で受け取り、倍率を反映した幅 × 高さ × 4 バイトと一致することを確かめます。`CapturedViewport::write` は PNG、JSON、CBOR、CBOR Sequence のいずれかをホストの writer に出力します。macOS では `macos-capture` 機能を有効にして、メインスレッドで `capture_macos` を呼べます。キャプチャは非表示の WebView を使い、ホストのアクティベーション方針を保ちます。`desktop` 機能を有効にすると `macos-capture` も有効になります。[ADR 0011](adr/0011-reusable-rust-library-apis.md)

## ホストへの組み込み

Book から Reader を作ると、単体版と共通の状態 API で移動と描画ができます。
Reader::document は、スクリプトを無効にした分離 iframe に表示します。内部リンクには data-megillah-href 属性が付きます。ホストはクリックを処理して、その値を Reader::follow に渡せます。
現在の Position から SHA-256 識別子、spine の 0 始まりの位置、省略可能な要素 ID、要素内の UTF-8 バイト位置を保存できます。ホストは保存した位置を Reader::restore に渡せます。本のハッシュが異なる場合は現在の位置に留まります。

macOS アプリは同じライブラリで章を表示し、ユーザーのローカルアプリケーションデータに読書位置を保存します。Aleph アプリへの組み込みは [ADR 0001](adr/0001-epub-reader.md) で扱います。

ホストが管理するディレクトリを `Library::open` に渡すと、単体版と同じ本棚と読書位置を扱えます。`import`、`list`、`open_book`、`save_position`、`remove` を使って本と読書位置を管理します。登録結果は入力パスごとに指定順で返ります。一覧には読み取れない個別項目の診断が含まれます。ファイル選択、ユーザー操作、プロセスの終了はホストが受け持ちます。[ADR 0011](adr/0011-reusable-rust-library-apis.md)

## macOS の本棚

ファイルパスを指定せずに `megillah open` で起動すると、本棚が開きます。**Add to Library…** は EPUB を一冊以上登録し、ファイルごとの結果を表示します。**Open EPUB…** や起動引数で開いた本は直接閲覧します。登録時はリーダーで開けることを確かめます。公開前の検証には `megillah validate` を使います。[ADR 0010](adr/0010-local-epub-bookshelf.md)

Finder から本棚か読書画面に EPUB をドロップすると、macOS が渡した順にすべてのファイルの登録を試みます。登録後は最初に開ける版を本棚から開き、保存された読書位置があれば復元します。ファイルごとの結果は、本棚の一覧か読書画面の **Import results** で確認できます。対象外のファイルや、登録したコピーを開けない場合も表示します。開ける本が一冊もない場合は、現在の画面と読書位置を維持します。ドロップの対象は拡張子が `.epub` の通常ファイルで、大文字と小文字を区別しません。[ADR 0013](adr/0013-open-and-import-dropped-epubs.md)

本棚は SHA-256 が異なる EPUB ごとにコピーを保存します。一覧には主書名、EPUB に記載された順序の作成者、登録時刻、最後に開いた時刻が出ます。主書名を取得できない場合は元のファイル名を表示します。検索では書名と作成者を対象に、Unicode の NFKC と case folding を適用した部分一致で絞り込みます。最近開いた本を先に表示し、未読の本は登録が新しい順に続けます。同じ時刻の項目はハッシュの昇順です。

本棚から開くと、コピーの SHA-256 を確かめ、同じ版の読書位置を復元します。位置を復元できない場合は診断を表示し、先頭から開きます。登録する版の SHA-256 が直接閲覧した版と一致し、本棚に読書位置がない場合は、直接閲覧した位置を引き継げます。確認後に本棚から削除すると、コピーと読書位置を削除します。原本は元の場所に残ります。

## EPUB コアの fuzzing

Stable Rust のテストと[夜間 fuzzing ワークフロー](../.github/workflows/fuzz-nightly.yml)は、同じ二つのターゲット関数を呼びます。`open_epub` はメモリ上のアーカイブを開きます。`render_epub_chapter` は XHTML と CSS を組み込んだ合成 EPUB を開き、先頭章を横組みと縦組みで描画します。両ターゲットは変異入力を最大 64 KiB とし、アーカイブの上限を 128 項目、入力 256 KiB、展開合計 4 MiB、個別項目 1 MiB に設定します。共有コアが通常のエラーを返したときは、その入力の処理を終えます。

夜間ワークフローは 03:17 JST または手動操作で起動します。ターゲットごとに Ubuntu のジョブを割り当て、日付を固定した nightly Rust、cargo-fuzz 0.13.2、libFuzzer と AddressSanitizer を使います。各ジョブは探索を 600 秒、個別入力を 5 秒、常駐メモリを 2 GiB に制限します。ターゲットが失敗するとそのジョブは失敗し、もう一方は実行を続けます。公開する集計にはターゲット、ツールの版、乱数シード、実行回数、成否と失敗の種類を記録します。失敗した入力と変異済みのコーパスは、公開ログと公開成果物から除きます。[ADR 0007](adr/0007-fuzz-epub-core-nightly.md)

### ローカルでの fuzzing

`sh fuzz/local.sh` を実行すると、`open_epub` から順に二つのターゲットを探索します。名前を指定すると、そのターゲットだけを探索します。ターゲットごとに新しい一時コーパスを作ってリポジトリ内の種を入れます。夜間ジョブと同じ固定版のツール、sanitizer、入力上限を使います。[ADR 0008](adr/0008-local-epub-fuzzing.md)

探索時間の既定の上限はターゲットごとに30秒です。`--seconds N` には 1〜600 秒、`--runs N` には 1〜2,147,483,647 回を指定できます。実行回数を指定した場合も探索時間の上限は600秒です。`--seed N` に 0 より大きい32ビット符号なし整数を指定すると、libFuzzer がその値をシードとして使います。

標準出力にはターゲット、ツールの版、シード値、実行回数、成否を記録します。成功したターゲットの一時ファイルは片付け、失敗したターゲットのログは手元に残してパスを表示します。失敗したターゲットの一時ディレクトリには生ログとコーパスのほか、libFuzzer が失敗時に出力したファイルがあれば残ります。一方が失敗しても、もう一方は実行します。終了コードは全ターゲットの成功時に 0、一つでも失敗したときに 1、引数に誤りがあるときに 2 です。
