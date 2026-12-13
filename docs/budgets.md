# Budgets

The pull request CI budget measures the median duration of up to 20 recent successful PR runs that ran `build`. Each run contributes the combined time spent executing `adr` and `build`, excluding runner queue time. The budget check reports the result as unmeasured until an eligible run completes.

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| Pull request CI duration | Median duration in seconds of up to 20 of the latest successful PR CI runs that ran `build`, excluding runner queue time | `<=` | 300 | `sh scripts/ci/measure-pr-ci.sh` | [ADR 0002](adr/0002-repository-bootstrap.md) I3 |

## 日本語（機械翻訳）

英語本文を正本とする。PR の CI 予算では、`build` を実行して成功した直近最大 20 回の PR の実行時間の中央値を測る。
各回の実行時間は `adr` と `build` の実行時間の合計とし、ランナーの待ち時間は除く。
対象の実行が完了するまでは、予算検査の結果を未計測と表示する。
中央値が 300 秒以下なら予算を満たす。

<!-- Temporary documentation-only CI verification for ADR 0002. -->
