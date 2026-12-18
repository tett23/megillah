# Budgets

The pull request CI budget measures the median duration of up to 20 recent successful PR runs that ran `build`. Each run contributes the combined time spent executing `adr` and `build`, excluding runner queue time. The budget check reports the result as unmeasured until an eligible run completes.

The 500-page bunko EPUB budget measures the median total duration across 31 runs of opening a synthetic 500-page bunko EPUB 3.3 fixture (25 chapters × 20 pages × 10 paragraphs) and rendering chapter 0 across all six stages (`read_file`, `archive`, `package`, `decode_spine`, `sha256`, and `render_chapter`). The median must be at most 5 ms.

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| Pull request CI duration | Median duration in seconds of up to 20 of the latest successful PR CI runs that ran `build`, excluding runner queue time | `<=` | 300 | `sh scripts/ci/measure-pr-ci.sh` | [ADR 0002](adr/0002-repository-bootstrap.md) I3 |
| Bunko 500p EPUB open and chapter render | Median total duration in milliseconds across 31 runs of opening and rendering chapter 0 of a 500-page bunko EPUB fixture | `<=` | 5 | `sh scripts/ci/measure-bunko-500p.sh` | [ADR 0015](adr/0015-bunko-500p-performance-budget.md) I1 |

## 日本語（機械翻訳）

英語本文を正本とする。PR の CI 予算では、`build` を実行して成功した直近最大 20 回の PR の実行時間の中央値を測る。
各回の実行時間は `adr` と `build` の実行時間の合計とし、ランナーの待ち時間は除く。
対象の実行が完了するまでは、予算検査の結果を未計測と表示する。
中央値が 300 秒以下なら予算を満たす。

500 ページ文庫 EPUB の予算では、500 ページ相当の合成文庫 EPUB 3.3（25 章 × 20 ページ × 10 段落）を開いて第 1 章を描画するまでの六段階（`read_file`、`archive`、`package`、`decode_spine`、`sha256`、`render_chapter`）の合計時間について、31 試行の中央値を測る。中央値が 5 ミリ秒以下なら予算を満たす。
