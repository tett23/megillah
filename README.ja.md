# Megillah

この文書は[英語版 README](README.md) の機械翻訳です。英語版を正本とします。

Megillah は、Golem スイート向けのオフラインで使えるリフロー型 EPUB リーダーです。
ホストアプリケーションは Rust ライブラリを使って EPUB の閲覧、検証と計測、本棚の管理、章の表示領域の書き出しを行えます。
単体版は macOS で利用できます。

## 本を読む

クローンしたリポジトリで、stable Rust を使って次のコマンドを実行します。
ファイルパスを指定せずに `megillah open` を実行すると、本棚が開きます。引数なしで `megillah` を実行すると、CLI のヘルプと使えるサブコマンドを表示します。

~~~sh
cargo run --locked --features desktop -- open
cargo run --locked --features desktop -- open path/to/book.epub
~~~

人間向けのヘルプか、AI エージェント向けの構造化 JSON のヘルプは、次のコマンドで表示します。

~~~sh
cargo run --locked -- help
cargo run --locked -- help --ai
cargo run --locked -- help validate --ai
~~~

Finder から本棚か読書画面に EPUB をドロップすると、本棚に登録し、最初に開ける本を表示します。結果は本棚の一覧か、読書画面の **Import results** で確認できます。

**Add to Library…** で EPUB を一冊以上選び、本棚にコピーを保存します。書名や作成者で検索し、本を選んで読書を再開できます。**Open EPUB…** または引数の区切りの後に渡したファイルパスで、本を直接開けます。

**Contents** または章内のリンクで本の中を移動します。**Back** で前の読書位置へ戻ります。**Text size** と **Vertical text** で現在の章の表示を変えます。

## EPUB を検証する

[EPUBCheck](https://www.w3.org/publishing/epubcheck/docs/installation/) をインストールし、`epubcheck` コマンドを PATH から実行できるようにします。エラーや警告がある EPUB は既定で検証に失敗します。

~~~sh
cargo run --locked -- validate path/to/book.epub
cargo run --locked -- validate path/to/book.epub --store kindle --store apple-books
cargo run --locked -- validate path/to/book.epub --store google-play-books --format json
~~~

`--store` を繰り返し指定すると、EPUB 3 を Kindle、Apple Books、Kobo、Google Play Books の複数の規則で検査できます。レポートには実行した検査と、ストア側のプレビューで確認することが出ます。

レポートの既定形式は `human` です。構造化された出力には `--format json` を使います。`--epubcheck <PATH>` で別の EPUBCheck 実行ファイルを選べます。Rust では `megillah::validate_epub` で共通検証を、`megillah::validate_epub_for_stores` でストア別の検査を実行します。どちらも macOS 版リーダーなしで実行できます。[検証の仕様](docs/specifications.ja.md#epub-の検証)・[設計原則](docs/design-principles.md)

## EPUB の処理時間を計測する

リリースビルドを使って、ファイルの読み取り、EPUB の読み込み、共有 Rust コアでの章の描画にかかる時間を計測します。

~~~sh
cargo run --release --locked -- profile path/to/book.epub --spine 0 --runs 5 --format json
~~~

`--spine` は EPUB の読書順で章を選びます。先頭の章は 0 です。既定のレポートには段階ごとの中央値を表示します。JSON レポートでは試行ごとに各段階の時間をナノ秒で出力します。

本棚の処理時間は次のコマンドで計測します。

~~~sh
cargo run --release --locked -- profile-library path/to/book.epub --runs 31 --format json
~~~

試行ごとに空の一時本棚を作り、登録、一覧、読書位置の保存、再開を計測します。既定のレポートには段階ごとの中央値を表示します。[本棚の処理時間の計測仕様](docs/specifications.ja.md#本棚の処理時間の計測)

## 章の表示領域を書き出す

macOS で `desktop` または `macos-capture` Cargo 機能を有効にしてビルドします。画像には PNG、Canvas 2D に座標付きの PNG タイルを描くときは JSON または CBOR を選びます。

~~~sh
cargo run --locked --features desktop -- export book.epub --format png --output page.png
cargo run --locked --features desktop -- export book.epub --format json --spine 2 --anchor note --output chapter.json
cargo run --locked --features desktop -- export book.epub --format cbor --stream --output - > chapter.cborseq
~~~

spine のインデックスは 0 始まりです。`--width`、`--height`、`--scale`、`--font-size`、`--writing-mode` で書き出し条件を設定します。`megillah export --help` で既定値を確認できます。[書き出し仕様](docs/specifications.ja.md#章の表示領域の書き出し)に Canvas 用のフィールドとストリームのレコードを記載しています。

## Rust アプリケーションに組み込む

本棚はホストが管理するディレクトリを `Library::open` に渡して開きます。一冊の EPUB を直接読む場合は `open` と `Reader` を使います。`profile_epub_file` は CLI と同じ試行データを返します。書き出しには `prepare_viewport` を使い、ホストで描画した sRGB RGBA8 の画素を渡します。macOS では `macos-capture` を有効にし、メインスレッドで `capture_macos` を呼ぶこともできます。[ホストへの組み込みの仕様](docs/specifications.ja.md#ホストへの組み込み)

## 開発

[adr-guard](https://github.com/tett23/adr-guard) をインストールし、クローン後に次のコマンドを実行します。

~~~sh
git config core.hooksPath .githooks
cargo test --locked
~~~

[仕様](docs/specifications.ja.md)に、ライブラリと対応コンテンツ、ホストへの組み込み方を記載しています。
CI は文書だけの変更では Rust のジョブを省きます。[CI の予算](docs/budgets.md)では、PR の CI 実行時間の中央値を 300 秒以下とします。

### EPUB コアの fuzzing

Stable Rust のテストでは、二つの fuzz ターゲットに固定の変異列を渡します。
両方のターゲットを合成した種と AddressSanitizer で手元で動かすには、版を固定したツールをインストールしてローカル用のランナーを実行します。

~~~sh
rustup toolchain install "$(cat fuzz/nightly.txt)" --profile minimal --component rust-src
cargo +stable install --locked --version 0.13.2 cargo-fuzz
sh fuzz/local.sh
sh fuzz/local.sh open_epub --runs 1000 --seed 42
~~~

ローカルでは既定で各ターゲットを30秒ずつ探索します。ターゲット名を指定すると一つだけ動かせます。`--seconds N` または `--runs N` で探索の上限を指定します。失敗した入力とログは手元の一時ディレクトリに保存し、ログのパスを表示します。成功した実行の一時ファイルは片付けます。

GitHub Actions では毎日 03:17 JST に夜間 fuzzing を実行します。
結果には実行回数と失敗の種類を記録します。

## ライセンス

Megillah は [MIT ライセンス](LICENSE)で提供されます。
