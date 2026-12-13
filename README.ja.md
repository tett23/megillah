# Megillah

この文書は[英語版 README](README.md) の機械翻訳です。英語版を正本とします。

Megillah は、Golem スイート向けに開発を予定しているリフロー型 EPUB リーダーです。
単体版と Aleph 連携で [Rust 製の閲覧コア](docs/adr/0001-epub-reader.md)を共用します。
このリポジトリには現在、設計のみを収録しています。

## 開発

[adr-guard](https://github.com/tett23/adr-guard) をインストールし、クローン後に `git config core.hooksPath .githooks` を実行してください。

CI は `main` への push と `main` 向けの PR で文書を検査します。文書だけの変更では Rust のジョブを省きます。Cargo のマニフェストがある場合、Rust のジョブは stable Rust でフォーマットを検査し、ビルドとテストを実行します。
[CI の予算](docs/budgets.md)では、PR の CI 実行時間の中央値を 300 秒以下とします。

## ライセンス

Megillah は [MIT ライセンス](LICENSE)で提供されます。
