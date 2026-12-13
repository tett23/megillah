# ADR 0012: 本棚の登録、一覧、読書再開を計測する

Status: accepted-pending

## 文脈

本棚を実装した後は、登録時の読み込みと書き込み、一覧、読書再開のどこで時間がかかるかを計測したい。ユーザーの蔵書と読書位置を測定で更新しないよう、実行ごとに使い捨ての本棚を使う。

## 調査した事項

現行の `megillah profile` は、ファイルの読み取りから章文書を生成するまでを六段階で計測する。本棚のディレクトリの走査、登録の確定、位置の保存と再開は現行の計測範囲に含まれない。[共通コアの計測](0006-profile-epub-processing.md)・[現行の計測処理](https://github.com/tett23/megillah/blob/0a7799e/src/bin/profile/mod.rs#L137-L185)・[実装前のベースライン](../benchmarks/2026-12-13-epub-profile.md)

## 実装すること

`megillah profile-library` は、[本棚](0010-local-epub-bookshelf.md) の操作を [ホストと共用する Rust ライブラリ](0011-reusable-rust-library-apis.md) 上で実行し、各段階の経過時間を測る。各試行では空の一時本棚を用意し、指定した EPUB を登録して一覧に出し、その本を開いて位置を記録した後に開き直す。二章以上ある EPUB は二章目の先頭、一章だけの EPUB はその先頭を保存して復元する。一時本棚の作成、後片づけと読書位置の準備の時間は、各計測値に含めない。

| 段階 | 計測する処理 |
| --- | --- |
| `import_read` | 原本を読み、共有コアの入力上限を適用する |
| `import_inspect` | EPUB の展開、メタデータの取得、閲覧の可否と SHA-256 の確認を行う |
| `import_commit` | EPUB と登録情報を保存し、本棚の項目として公開する |
| `list` | 公開済みの本棚の項目を読み、一冊の一覧を生成する |
| `save_position` | 登録済みの本を開いた後、取得した読書位置を保存する |
| `reopen` | 保存済みの EPUB を読み、版と読書位置を確認して `Reader` を復元する |

複数回の試行では毎回別の空の本棚を使い、入力の SHA-256 が途中で変化した場合は実行エラーにする。出力には入力の SHA-256、バイト数、試行ごとの段階別ナノ秒を含める。人が読む形式では段階別中央値と試行数を示す。偶数個の中央値は中央二件の平均をナノ秒単位で切り捨てる。

計測は明示的に実行したときにだけ有効にする。測定用処理は本棚の通常の処理を通る。アプリのデータディレクトリ、ユーザーの読書位置、入力 EPUB は計測で書き換えない。GUI と WebView の表示処理の時間は別途測る。

試行のすべてが完了した場合は終了コード 0 とレポートを返す。読み込み、登録、位置の保存・復元または出力に失敗した場合は診断を返し、終了コード 1 とする。引数の誤りは終了コード 2 とする。

## 実装しないこと

OS のファイルキャッシュの消去、既存の実運用本棚への書き込み、多冊一覧の性能目標の設定は初版の対象外とする。

## 型とデータ構造

~~~text
LibraryProfileReport = {
  schema_version: 1,
  sha256: Hex64,
  input_bytes: UInt64,
  samples: [{
    import_read: Nanoseconds,
    import_inspect: Nanoseconds,
    import_commit: Nanoseconds,
    list: Nanoseconds,
    save_position: Nanoseconds,
    reopen: Nanoseconds
  }, ...]
}
~~~

## CLI の呼び出しとヘルプ

~~~sh
megillah profile-library book.epub
megillah profile-library book.epub --runs 31 --format json
megillah profile-library --help
~~~

~~~text
Usage: megillah profile-library <EPUB> [OPTIONS]

Options:
  --runs <COUNT>         Number of measured runs [default: 1, range: 1–100]
  --format <human|json>  Report format [default: human]
  -h, --help             Show this help
~~~

## 不変条件

- I1: 成功時は指定件数の試行と六段階すべての計測値がある。
- I2: 計測がユーザーの本棚、読書位置と原本を変更することはない。
- I3: 各試行は空の本棚で登録から読書位置の復元までを行い、すべての試行が同じ入力を使う。
- I4: 試行が一つでも失敗した場合は完了レポートを出さない。

| 入力または操作 | 期待 | 不変条件 |
| --- | --- | --- |
| `--runs 1` と `--runs 100` | 指定件数の試行を返す | I1 |
| 空の本棚を作れない、入力が壊れている | 終了コード 1、完了レポートなし | I2, I4 |
| 先に一冊登録済みの本棚がある環境で計測 | 既存の本棚と位置を変えず、空の一時本棚を使う | I2, I3 |
| 試行間に EPUB の内容を変更 | 終了コード 1、完了レポートなし | I3, I4 |

## 受けいれ条件

- A1: デスクトップ機能なしの release ビルドで合成 EPUB を計測し、六段階のサンプルと入力の SHA-256 を取得できる。
- A2: 実装後の初回計測を `docs/benchmarks/` に記録し、入力、試行数、環境、実行コマンド、段階別中央値を残す。

## テスト設計

`adr0012_i1_records_all_stages`、`adr0012_i2_preserves_user_library`、`adr0012_i3_fresh_and_identical_inputs`、`adr0012_i4_fails_without_report` で試行数の境界、既存データ、一時本棚、失敗時の出力を確かめる。A1 と A2 では release ビルドで実測する。実行時間のテストでは特定の所要時間を期待値に使わない。

## トレードオフ

一冊ずつ新しい本棚を作るため、登録時の処理を個別に比較できる。多数の蔵書を走査する場合の計測には、別の試料と手順が必要になる。

## 参考文献

- [共通コアの計測](0006-profile-epub-processing.md)
- [ローカル EPUB の本棚](0010-local-epub-bookshelf.md)
- [ホストと共用する Rust ライブラリ](0011-reusable-rust-library-apis.md)
