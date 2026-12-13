# ADR 0011: 本棚、書き出し、計測を Rust API から使えるようにする

Status: accepted-pending

## 文脈

Megillah の読書や検証をホストアプリに組み込む際、本棚、章の表示領域の書き出し、処理時間の計測も同じ Rust ライブラリから呼び出したい。スタンドアロン版とホストが同じ処理を使うことで、版の識別、出力形式、検査結果を揃える。

## 調査した事項

現在の Rust API には EPUB の読み込みと描画、`Reader` による位置の復元、共通・ストア別検証がある。`profile_chapter` は EPUB のバイト列から章を生成するまでの処理を計測する。ファイルの読み取りと複数試行の集計は CLI にあり、表示領域のキャプチャと出力形式のエンコードも CLI 側にある。[現行の公開 API](https://github.com/tett23/megillah/blob/0a7799e/src/lib.rs)・[CLI の計測処理](https://github.com/tett23/megillah/blob/0a7799e/src/bin/profile/mod.rs#L137-L185)・[CLI の書き出し処理](https://github.com/tett23/megillah/blob/0a7799e/src/bin/export/mod.rs#L195-L287)

## 実装すること

### ホストと共有する入口

既存の閲覧と検証の API はそのまま使う。本棚は `Library` を通して使い、保存先はホストから明示的に渡す。登録、一覧、削除、保存した EPUB と位置の読み込みは [本棚の決定](0010-local-epub-bookshelf.md) に従う。macOS 版は同じ API を使い、アプリ用データディレクトリ、ファイル選択と確認ダイアログをホスト側で扱う。

書き出し API はキャプチャの準備、キャプチャ済みの画素の受け取り、形式のエンコードを公開する。準備は指定された章、アンカー、表示領域を検査し、共有の表示用文書を返す。macOS で用意した WebKit キャプチャを使うか、ホストが用意した sRGB RGBA8 の画素を渡せる。画素は行順に詰めたバッファーで受け取り、長さが出力幅 × 高さ × 4 に一致することを検査する。PNG・JSON・CBOR・CBOR Sequence のエンコードには [書き出しの既存設計](0003-export-epub-to-png-and-canvas.md) の共通処理を使う。

macOS のキャプチャは `macos-capture` Cargo 機能で有効にする。既存の `desktop` 機能にも含める。キャプチャはホストのメインスレッドで動かし、非表示の WebView を使う。ホストのウィンドウ、アプリのアクティベーション方針、ファイルダイアログはホストが管理する。キャプチャの準備、画素の検査、エンコードはデスクトップ機能なしで使える。出力先は `Write` で受け取り、CLI は原子的なファイル置換を引き続き受け持つ。

`profile_epub_file` は、ファイルの読み取りから章生成までの六段階を、試行ごとに計測する。ライブラリと CLI は同じ実装とレポートを使う。既定値、入力上限、試行間での SHA-256 の照合、CLI の JSON スキーマ版は [計測の既存設計](0006-profile-epub-processing.md) に従う。バイト列をすでに持つホストは `profile_chapter` を使い続けられる。

API はファイル選択、標準出力、プロセス終了の判断を呼び出し側に委ねる。呼び出しが失敗した場合は、対象、原因、特定できた位置、修正の提案を含むエラーを返す。ストリームの書き込みに失敗した場合は、書き込みエラーを返し、完了していないデータとして扱う。[設計原則](../design-principles.md)

## 実装しないこと

C ABI、WASM 向けバインディング、macOS 以外の組み込みキャプチャは別途決める。

## 型とデータ構造

~~~text
Library::open(root: &Path) -> Result<Library, LibraryError>
Library::list(&self) -> Result<LibraryListing, LibraryError>
Library::import(&self, paths: &[PathBuf]) -> Result<Vec<ImportOutcome>, LibraryError>
Library::open_book(&self, id: &BookId) -> Result<OpenedLibraryBook, LibraryError>
Library::save_position(&self, id: &BookId, position: &Position) -> Result<(), LibraryError>
Library::remove(&self, id: &BookId) -> Result<(), LibraryError>

prepare_viewport(book: &Book, options: &ViewportOptions) -> Result<PreparedViewport, ExportError>
PreparedViewport::document(&self) -> &str
PreparedViewport::options(&self) -> &ViewportOptions
PreparedViewport::with_rgba8(self, pixels: Vec<u8>) -> Result<CapturedViewport, ExportError>
capture_macos(viewport: PreparedViewport) -> Result<CapturedViewport, ExportError>
CapturedViewport::write(&self, format: ExportFormat, out: impl Write) -> Result<(), ExportError>

profile_epub_file(input: &Path, options: &ProfileOptions) -> Result<ProfileReport, ProfileError>
~~~

`BookId` は検査済みの SHA-256 とする。`LibraryListing` は表示可能な項目と個別の障害を含む。`ImportOutcome` は指定順の追加済み、重複、失敗のいずれかとする。`OpenedLibraryBook` は `Reader` と位置の復元結果を持つ。`ExportFormat` は PNG、JSON、CBOR、CBOR Sequence の四つとする。`ProfileOptions` は `Limits`、spine の位置、試行数を持つ。`ProfileReport` は既存 JSON の項目と各試行の構造を持つ。

## 不変条件

- I1: ホストと macOS 版が同じ保存先を使うと、本棚の版と読書位置を互いに読み書きできる。
- I2: 同じキャプチャ済み画像から Rust API と CLI が作る各形式の出力は一致する。
- I3: CLI と Rust API のファイル計測は同じ処理を実行し、試行数、入力識別子と段階名が一致する。
- I4: デスクトップ機能を無効にしたホストは本棚、検証、エンコード、ファイル計測を利用できる。

| 入力または操作 | 期待 | 不変条件 |
| --- | --- | --- |
| ホストで登録し、macOS 版で読む | 同じ版が表示され、位置を引き継ぐ | I1 |
| 513 × 512 の画素と、1 バイト不足した画素 | 前者はエンコードでき、後者は書き込み前に失敗 | I2 |
| 同じ EPUB を 1 回、100 回で計測 | 各試行数で六段階を返す | I3 |
| デスクトップ機能なしの外部 Rust crate | 一時本棚の作成、合成 EPUB の計測、画像のエンコードに成功 | I4 |

## 受けいれ条件

- A1: Megillah を依存にした外部 Rust crate から、本棚に登録した EPUB を開き、計測し、ホストが用意した画素を PNG・Canvas 用データへ書き出せる。
- A2: macOS のホストが、表示状態を保ったまま WebKit キャプチャ API を使って同じ表示領域を書き出せる。

## テスト設計

`adr0011_i1_shared_library`、`adr0011_i2_shared_export`、`adr0011_i3_shared_profile`、`adr0011_i4_headless_host` で、それぞれの共有処理と境界条件を確かめる。A1 はデスクトップ機能なし、A2 は別の macOS ホストを起動して実機で確かめる。

## トレードオフ

ライブラリで EPUB や画像の処理を共用すると、ホストはファイル選択や保存先を独自に決めながら、結果の差を減らせる。公開型を増やすため、外部 crate からのテストと CLI との照合を継続する。

## 参考文献

- [読み込み、ナビゲーションと共有表示](0001-epub-reader.md)
- [EPUB の公開前検証](0009-strict-epub-validation-for-store-submission.md)
- [ローカル EPUB の本棚](0010-local-epub-bookshelf.md)
