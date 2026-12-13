# ADR 0006: EPUB の処理段階をプロファイルする

Status: accepted-pending

## 文脈

同じ EPUB を読み込んで章を表示するまでに、どの処理に時間がかかっているかを測りたい。コマンドラインから計測できれば、GUI の起動や画面更新を含めずに、同じ書籍と章を使って変更前後を比較できる。

## 調査した事項

[ADR 0001](0001-epub-reader.md) の共有コアは、ZIP の読み込みと展開、パッケージと目次の解析、spine 項目のデコード、SHA-256 の計算を経て書籍を開く。章の本文とスタイルは `render_chapter` が生成し、デスクトップ版は生成した文書を WebView で表示する。[共有コアの実装](https://github.com/tett23/megillah/blob/128e337d2860d80a08711965f5f500c2b7d764c8/src/lib.rs#L126-L149)・[章レンダラー](https://github.com/tett23/megillah/blob/128e337d2860d80a08711965f5f500c2b7d764c8/src/render.rs#L135-L147)

Rust の `std::time::Instant` は、時刻の差から経過時間を測るための単調時計を提供する。[Rust 標準ライブラリの Instant](https://doc.rust-lang.org/std/time/struct.Instant.html)

## 実装すること

`megillah profile` はローカルの EPUB を開き、指定した spine 項目の本文とスタイルを生成するまでの経過時間を測る。計測には通常の閲覧と同じ入力上限と共有コアを使う。入力ファイルの読み取りは既存の入力上限までとし、上限超過を判定するために追加で最大 1 バイトまで読む。章は 0 始まりで、既定の描画設定は横組みと文字サイズ 18 CSS ピクセルとする。

| 段階 | 計測する処理 |
| --- | --- |
| `read_file` | CLI による入力ファイルの読み取り |
| `archive` | ZIP の検査と展開 |
| `package` | パッケージ文書、manifest、spine、目次の読み込み |
| `decode_spine` | spine 項目のデコード |
| `sha256` | 入力 EPUB の SHA-256 計算 |
| `render_chapter` | 指定した章の本文とスタイルの生成 |

計測は明示的なコマンド呼び出しで有効にする。通常の読み込みや描画が時計を読む処理やレポート用のデータを持たずに済むよう、計測は同じ実装に任意で付ける。各試行はファイル読み取りから章生成までを順に実行し、前の試行の書籍オブジェクトや描画結果を再利用しない。試行中に書籍の SHA-256 が変わった場合はエラーを返す。OS のファイルキャッシュの状態は実行環境に従う。

すべての試行が完了すると、標準出力にレポートを出して終了コード 0 を返す。入力、読み込みまたは描画に失敗したときは診断を標準エラーに出し、レポートの出力を始めずに終了コード 1 を返す。引数の誤りは終了コード 2 を返す。

## 実装しないこと

初版の計測範囲は共有 Rust コアとファイル読み取りとする。WebView の画面描画、EPUBCheck の子プロセス、CPU のスタックサンプリング、割り当てメモリの計測は扱わない。

## 型とデータ構造

JSON レポートは `schema_version: 1`、入力の `sha256` と `input_bytes`、`spine_index`、試行順の `samples` を持つ。各試行は表の六つの段階と、それぞれのナノ秒単位の整数値を持つ。人が読む出力には、段階別の中央値と試行数を表示する。偶数個の中央値は中央二つの算術平均をナノ秒単位で切り捨てる。JSON には丸めた集計値を入れず、試行ごとの値を残す。

## CLI の呼び出しとヘルプ

```sh
megillah profile book.epub
megillah profile book.epub --spine 2 --runs 5 --format json
megillah profile --help
```

```text
Usage: megillah profile <EPUB> [OPTIONS]

Options:
  --spine <INDEX>        Zero-based spine index [default: 0]
  --runs <COUNT>         Number of measured runs [default: 1, range: 1–100]
  --format <human|json>  Report format [default: human]
  -h, --help             Show this help
```

## 不変条件

- I1: 成功時のレポートには指定した試行数と、試行ごとに六つの計測値が含まれる。
- I2: 計測の有無で共有コアの読み込みと章生成の結果は一致する。
- I3: 引数、入力、章選択または試行間の入力の同一性の確認に失敗したときは、完了レポートを出さない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `--runs 1` と `--runs 100` | 指定数の試行を返す | I1 |
| `--runs 0` と `--runs 101` | 終了コード 2 | I3 |
| 同じ EPUB と章を通常処理と計測に渡す | 入力ハッシュと生成した本文・スタイルが一致する | I2 |
| 章が一つの EPUB の spine に 1 を指定 | 終了コード 1 | I3 |

## 受けいれ条件

- A1: GUI を起動せずに合成 EPUB を計測し、`--format json` で段階別の計測値と対象の EPUB の SHA-256 を取得できる。

## テスト設計

`adr0006_i1_profile_records_stages`、`adr0006_i2_profile_matches_reader`、`adr0006_i3_profile_rejects_failed_runs` で、試行数、段階の集合、共通処理の結果、失敗時の終了コードを確かめる。A1 はデスクトップ機能を無効にしたビルドで実行する。経過時間の長さは実行環境が決めるため、テストは特定の計測値を期待しない。

## トレードオフ

段階別の時間は、読み込みから章生成までのどこを調べるべきかを示せる。段階の内部で時間を使っている関数の特定には、別の計測が必要になる。

## 参考文献

- [ADR 0001](0001-epub-reader.md)
- [Rust 標準ライブラリの Instant](https://doc.rust-lang.org/std/time/struct.Instant.html)
