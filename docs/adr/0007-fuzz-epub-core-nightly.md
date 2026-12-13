# ADR 0007: EPUB コアの fuzzing を夜間に実行する

Status: accepted-pending

## 文脈

Megillah はローカルの EPUB から ZIP、XML、CSS と内部参照を処理する。入力を変異させて、通常のフィクスチャだけでは通らない処理を検査したい。PR では短い検査を継続し、長時間のカバレッジ誘導 fuzzing は夜間に実行する。

## 調査した事項

[ADR 0001](0001-epub-reader.md) の共有コアには、EPUB のバイト列を受け取る `open` と、読み込んだ書籍の章を生成する `render_chapter` がある。[ADR 0002](0002-repository-bootstrap.md) の PR CI 予算は、成功した PR の ADR 検査と Rust ビルド・テストの実行時間の中央値を 300 秒以下とする。[CI 予算](../budgets.md)

`cargo-fuzz` は libFuzzer を使って Rust コードを検査する。手元で `cargo fuzz --version` を実行し、0.13.2 が入っていることを確認した。GitHub Actions のスケジュールは既定ブランチのワークフローを対象にできる。[Rust Fuzz Book](https://rust-fuzz.github.io/book/cargo-fuzz.html)・[GitHub Actions の schedule](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#schedule)

## 実装すること

共有コアの公開 API を呼ぶターゲットを二つ置く。通常テストと夜間 fuzzing は同じターゲット関数を呼ぶ。ターゲットはメモリ上で処理し、EPUBCheck、WebView と外部ファイルへの参照を起動しない。

| ターゲット | 入力 | 検査する処理 |
| --- | --- | --- |
| `open_epub` | EPUB アーカイブ全体のバイト列 | 意図的に小さくした `Limits` で `open` に渡す |
| `render_epub_chapter` | 章用 XHTML とスタイルシートのバイト列 | 固定の manifest と目次を持つ合成 EPUB に組み込み、`open` に成功したら横組みと縦組みで先頭章を `render_chapter` に渡す |

ターゲットに渡す変異入力は最大 64 KiB とする。共有コアの上限は一つのアーカイブで 128 項目、圧縮された入力 256 KiB、展開合計 4 MiB、個別項目 1 MiB に下げる。規格違反や上限超過を表す通常の `Err` は想定どおりの結果とする。panic、sanitizer の検出、個別入力のタイムアウト、メモリ制限の超過は失敗として扱う。種にはリポジトリ用に作った小さな EPUB、XHTML、CSS を使い、正しい種が各ターゲットの通常処理に到達することをテストで確かめる。

### PR の短い実行

通常の `cargo test --locked` で、各ターゲットに種と固定の小さな変異列を渡す。変異の順と件数を固定し、一つのターゲットにつき変異入力を最大 32 件にする。既存の Rust テストに組み込むので、PR のランナーは通常の stable ビルドを使い、文書だけの変更で Rust ビルド・テストを省く判定にも従う。

### 夜間のフル実行

`.github/workflows/fuzz-nightly.yml` は、毎日 03:17 日本時間（18:17 UTC）に既定ブランチで起動する。手動起動も用意する。Ubuntu の各ターゲットを別ジョブで走らせ、一方が失敗しても他方を続ける。夜間ワークフローは読み取り権限で実行し、PR の 300 秒の計測対象には加えない。

ルートの crate と別の `fuzz/` に公開しない crate を置き、`Cargo.lock` をコミットする。夜間のジョブは日付を固定した nightly、`cargo-fuzz` 0.13.2、libFuzzer、AddressSanitizer を使う。各ターゲットの探索は最大 600 秒、入力ごとの実行は最大 5 秒、常駐メモリは最大 2 GiB とする。ワークフローのタイムアウトで、ビルドや起動が止まった場合にもジョブを終了できるようにする。

夜間の結果には対象、ツールチェーンと cargo-fuzz の版、乱数シード、実行数、成否を残す。公開の実行結果には集計と失敗の種類を出し、失敗した入力や変異済みコーパスは公開ログと公開成果物から除く。

## 実装しないこと

初版では EPUBCheck の子プロセス、WebView、リモートリソースを fuzzing の対象に含めない。

## 不変条件

- I1: 固定の種と変異列を使う PR 検査は、毎回同じ順序と件数で夜間と同じターゲット関数を呼ぶ。
- I2: 合成した正常な種は開く処理と章を生成する処理に到達し、拒否された入力は通常の結果として扱う。
- I3: 長時間の fuzzing は夜間または手動で起動され、いずれかのターゲットが失敗したときはワークフローが失敗を報告する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空の EPUB バイト列 | 通常の入力エラーとして扱う | I2 |
| 正常な合成 EPUB と章 | 対象の共有コア処理に到達する | I2 |
| 同じ種から短い検査を二回実行 | 入力列と順序が一致する | I1 |
| 文書だけの PR | 夜間のジョブは起動せず、既存の文書検査が動く | I3 |
| 夜間のターゲットが失敗 | そのターゲットを失敗として記録し、他方を続ける | I3 |

## 受けいれ条件

- A1: stable の `cargo test --locked` で両ターゲットの短い検査を実行できる。
- A2: 本番と同じターゲットをローカルで少ない実行回数に絞って起動でき、GitHub Actions の手動実行で両ターゲットの夜間構成と結果を確認できる。

## テスト設計

`adr0007_i1_short_mutations_are_reproducible` と `adr0007_i2_targets_accept_seeds_and_rejected_inputs` で、固定の変異列と正常・不正入力の扱いを確かめる。`adr0007_i3_nightly_triggers_and_job_results` ではトリガー、ジョブの制限、失敗時の処理を確認する。手動起動で両ターゲットの終了を確認し、PR CI は夜間のスケジュールを実行しないことを A2 の記録に残す。

## トレードオフ

PR の実行数を固定すると、毎回同じケースを短時間で検査できる。カバレッジを使って新しい入力を探索する結果は、次の夜間実行で得られる。

## 参考文献

- [Rust Fuzz Book の CI での fuzzing](https://rust-fuzz.github.io/book/cargo-fuzz/ci.html)
- [GitHub Actions の schedule](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#schedule)
