# ADR 0005: EPUB 検証レポートの既定形式を human にする

Status: superseded [{"part":"CLI の呼び出しとヘルプ","by":["docs/adr/0009-strict-epub-validation-for-store-submission.md"]}]

## 文脈

`megillah validate` の人が読むレポートを `--format human` で明示的に選べるようにする。オプションを省いた場合も `human` を使う。

## 調査した事項

[ADR 0004](0004-epub-validation-cli-and-library.md#cli-の呼び出しとヘルプ) は、`--format` の値を `text` と `json` とし、`text` を既定にしている。現行コードでは、既定の表示と明示的な `--format text` が同じテキスト出力処理を使う。

## 実装すること

`--format human` を人が読むレポートの名前にし、既定値とする。`--format text` は `human` の別名として受け付ける。三つの呼び方は同じ出力処理を使い、位置、重大度、診断コード、メッセージ、件数をこれまでの書式で表示する。

## 実装しないこと

レポートのレイアウト、JSON のスキーマ、Rust API の変更は対象外とする。

## CLI の呼び出しとヘルプ

```sh
megillah validate book.epub
megillah validate book.epub --format human
megillah validate book.epub --format text
megillah validate book.epub --format json
megillah validate --help
```

```text
Usage: megillah validate <EPUB> [OPTIONS]

Options:
  --format <human|text|json>  Report format [default: human]. text is an alias for human.
  --fail-on-warnings         Exit with status 1 when warnings are present
  --epubcheck <PATH>          Path to the EPUBCheck executable [default: epubcheck]
  -h, --help                 Show this help
```

## 不変条件

- I1: 同じ検査結果に対し、形式の省略、`human`、`text` は同じ標準出力、標準エラー、終了コードを返す。
- I2: `json` と既定の表示は同じ検査結果から成否を判定し、未対応の形式には終了コード 2 を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 診断 0 件、形式を省略 | `human` と同じ件数表示で終了コード 0 | I1 |
| 診断 1 件、`human` と `text` をそれぞれ指定 | 診断と件数の表示が一致する | I1 |
| エラー 1 件、`json` を指定 | スキーマ版 1 のレポートを標準出力に出して終了コード 1 | I2 |
| `--format` の値が空、または未対応 | ヘルプと診断を標準エラーに出して終了コード 2 | I2 |

## 受けいれ条件

- A1: `megillah validate --help` が `human` を既定値として示し、`text` がその別名であることを説明する。

## テスト設計

`adr0005_i1_human_is_default_and_text_is_alias` は、診断のないレポートとエラーのあるレポートで、三つの呼び方の標準出力、標準エラー、終了コードを照合する。`adr0005_i2_json_and_invalid_formats` は、JSON の出力と終了コード、空または未対応の形式のエラーを照合する。`adr0005_a1_help_describes_human_default` はヘルプに既定値と別名があることを確かめる。

## トレードオフ

`text` の別名を残すことで、すでに形式を明示しているコマンドも同じ出力を得られる。ヘルプには同じ形式を選ぶ二つの名前が載る。
