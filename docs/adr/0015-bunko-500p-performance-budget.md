# ADR 0015: 500 ページ文庫 EPUB の読み込みと章生成を 5 ミリ秒以下に予算化する

Status: proposed

## 文脈

[500p 文庫 EPUB の計測記録](../research/2026-12-18-bunko-epub-profile.md)において、500 ページ相当の合成文庫 EPUB（25 章 × 20 ページ × 10 段落）の読み込みから第 1 章の生成までの六段階合計時間の中央値は 2,426.375 µs（2.426 ms）であった。しかし、現在の CI には実行時間を監視する仕組みがなく、今後の変更で解析やデコードに性能退行が生じても自動で気づけない。そのため、CI 予算に「500p 文庫 EPUB の読み込みと第 1 章生成 <= 5 ms」を追加し、退行を自動で検知して issue 化する。

## 調査した事項

既存の[500p 文庫 EPUB の計測記録](../research/2026-12-18-bunko-epub-profile.md)では、デスクトップ機能なしの release バイナリに対して `megillah profile <EPUB> --spine 0 --runs 31 --format json` を実行し、六段階（`read_file`、`archive`、`package`、`decode_spine`、`sha256`、`render_chapter`）の合計時間を計測した。対象は 1 ページあたり約 600 字の縦組み相当（25 章 × 20 ページ × 10 段落）の合成 EPUB 3.3 であり、OS のファイルキャッシュを消去しない条件で 31 回計測した中央値は 2,426.375 µs、P95 は 4,217.625 µs であった。

一方、現在の[予算一覧](../budgets.md)には `Pull request CI duration` のみが登録されており、EPUB 処理の性能予算は存在しない。また、`.github/workflows/budget.yml` の `measure` ジョブは release バイナリをビルドしておらず、`scripts/ci/measure-pr-ci.sh` が対象の PR 実行 0 件で終了コード 3 を返した時点で `budget-check --measure-to` と `report` ジョブを省略して終了する。なお、[ADR 0002](0002-repository-bootstrap.md) で定めた権限分離により、`measure` ジョブは読み取り権限と `persist-credentials: false` で動き、`main` への `push` 時のみ `issues: write` 権限を持つ `report` ジョブが `bin/budget-check` で `budget-violation` issue を更新する。

## 実装すること

### 予算一覧への登録

[予算一覧](../budgets.md)の表に `Bunko 500p EPUB open and chapter render` を追加する。指標と単位は `Median total duration in milliseconds across 31 runs of opening and rendering chapter 0 of a 500-page bunko EPUB fixture`、比較は `<=`、値は `5`、計測のコマンドは `sh scripts/ci/measure-bunko-500p.sh`、`ADR` 列には `docs/budgets.md` からの相対パス（`adr/0015-bunko-500p-performance-budget.md`）で `ADR 0015` の `I1` へのリンクを設定する。同ファイルの英語本文と日本語（機械翻訳）にも、この予算の計測対象と上限を追記する。

### 計測スクリプトの追加

`scripts/ci/measure-bunko-500p.sh` を追加し、500 ページ文庫 EPUB 3.3（25 章 × 20 ページ × 10 段落、`writing-mode: vertical-rl`、ルビを含む日本語段落）を一時ディレクトリに生成する。続けて `megillah profile <EPUB> --spine 0 --runs 31 --format json` を実行し、JSON 出力に含まれる各試行の六段階合計時間（ナノ秒）から 31 回の中央値を計算する。計算した中央値はミリ秒（小数第 3 位）に換算し、標準出力の最終行に出力する。バイナリ不在や計測失敗時は非 0 で終了し、標準出力に数値を残さない。

### 予算ワークフローの拡張

`.github/workflows/budget.yml` の `measure` ジョブで、デスクトップ機能なしの release バイナリ（`CARGO_INCREMENTAL=0 cargo +stable build --release --locked`）をビルドする。続けて、`Pull request CI duration` が未計測（終了コード 3）のときも `Bunko 500p EPUB open and chapter render` の計測を実行し、`main` への `push` 時には結果をアーティファクトとして `report` ジョブへ引き渡す。`measure` ジョブに書き込み権限を与えず、`report` ジョブが対象リポジトリをチェックアウトせずに `budget-violation` issue を記録する権限分離は [ADR 0002](0002-repository-bootstrap.md) に従う。

## 実装しないこと

閾値超過時の `ci.yml` の `build` ジョブ失敗扱いは実装しない。閾値超過時は、`main` への `push` 時の `budget-violation` issue 記録に加え、PR 時は `budget.yml` の `measure` ジョブが失敗する既存の仕様に従う。

また、実商業 EPUB ファイルはリポジトリに同梱しない。計測にはスクリプトが実行時に生成する合成 EPUB のみを用いる。さらに、プロセス起動時間、WebView による画面描画、本棚の保存および一覧処理は、[ADR 0006](0006-profile-epub-processing.md) と同じく本予算の計測対象に含めない。

## 不変条件

- I1: 500 ページ文庫 EPUB（25 章 × 20 ページ × 10 段落）の `megillah profile --spine 0 --runs 31 --format json` における六段階合計時間の中央値が 5.000 ms 以下であれば予算を満たし、標準出力の最終行に小数第 3 位のミリ秒値を出力する。
- I2: `Pull request CI duration` が終了コード 3（未計測）であっても、`Bunko 500p EPUB open and chapter render` は独立して計測され、結果を出力する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 31 回の合計時間の中央値が 5,000,000 ns（5.000 ms） | 最終行に `5.000` を出力し、予算を満たす | I1 |
| 31 回の合計時間の中央値が 5,001,000 ns（5.001 ms） | 最終行に `5.001` を出力し、予算を超える | I1 |
| `megillah` バイナリ不在または `profile` の終了コードが非 0 | 非 0 で終了し、数値を出力しない | I1 |
| `Pull request CI duration` が終了コード 3 を返す状態 | `Bunko 500p EPUB open and chapter render` の計測と結果出力を実行する | I2 |

## 受けいれ条件

- A1: `main` への `push` および `main` 向け PR で `.github/workflows/budget.yml` が `Bunko 500p EPUB open and chapter render` を計測し、閾値超過時は PR で `measure` ジョブが失敗し、`main` への `push` では `bin/budget-check` 連携により `budget-violation` issue が記録される。

## テスト設計

実装前に I1、I2、A1 の番号を付けてテストを作成する。

- `adr0015_i1_measure_bunko_500p_outputs_median_ms`: 500 ページ文庫 EPUB の生成と `megillah profile --spine 0 --runs 31 --format json` の出力から六段階合計時間の中央値を計算し、小数第 3 位のミリ秒値が最終行に出力されることと 5.000 ms の境界判定を確かめる。
- `adr0015_i1_measure_bunko_500p_fails_without_output_on_error`: バイナリ不在や `profile` 失敗時に非 0 で終了し、標準出力に計測値を出力しないことを確かめる。
- `adr0015_i2_budget_workflow_runs_bunko_when_ci_unmeasured`: `scripts/ci/measure-pr-ci.sh` が終了コード 3 を返す条件で、`Bunko 500p EPUB open and chapter render` が計測されて結果ファイルに出力されることを確かめる。
- `adr0015_a1_budget_check_integration`: [予算一覧](../budgets.md)の記述形式が `bin/budget-check` の期待する形式と一致し、GitHub Actions 上で `Bunko 500p EPUB open and chapter render` の計測結果が報告されることを確かめる。

## トレードオフ

共有 CI ランナー（`ubuntu-24.04`）は開発機より性能変動が大きいため、ローカル計測値（2.426 ms）をそのまま上限にすると誤検知が増える。一方で、上限を緩めすぎると退行を見逃す。ここでは 31 回の中央値を採用した上で上限を 5 ms（実測の約 2 倍）に設定し、単発の遅延を抑えつつ明確な性能退行を検知できるようにした。

合成 EPUB を実行時に生成する方式はリポジトリの肥大化を防げるが、生成処理の不具合が計測失敗として現れる。そのため、エラー時は数値を出さずに非 0 で終了し、不正な値が予算記録に残らないようにする。

## 参考文献

- [500p 文庫 EPUB の計測記録](../research/2026-12-18-bunko-epub-profile.md)
- [ADR 0002](0002-repository-bootstrap.md)
- [ADR 0006](0006-profile-epub-processing.md)
- [予算一覧](../budgets.md)
