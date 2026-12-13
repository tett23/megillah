# Budgets

The pull request CI budget is proposed. The measurement command will be available with the CI workflow.

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| Pull request CI duration | Median duration in seconds of the latest 20 successful PR CI runs that ran `build`, excluding runner queue time | `<=` | 300 | `sh scripts/ci/measure-pr-ci.sh` | [ADR 0002](adr/0002-repository-bootstrap.md) I3 |

## 日本語（機械翻訳）

英語本文を正本とする。PR の CI 予算は提案中であり、計測コマンドは CI ワークフローとあわせて利用できるようになる。
`build` を実行した直近 20 回の成功した PR の CI を対象に、ランナーの待ち時間を除いた実行時間の中央値を 300 秒以下に保つ。
