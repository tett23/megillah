# ADR 0009: EPUB の公開前検証を厳格にし、ストア別の規則を検査する

Status: accepted-pending

## 文脈

EPUB を複数の電子書籍ストアへ入稿するとき、規格に適合するファイルでも、変換後に数式や画像が表示されなかったり、追加条件で拒まれたりするおそれがある。Megillah の既定の検証で警告を失敗にし、入稿先を指定すると公開要件に基づく追加検査も行う。[設計原則](../design-principles.md)

## 調査した事項

現行の CLI は警告だけの結果を既定で終了コード 0 とする。EPUBCheck 5.3.0 は警告が 1 件だけの試料に対して、通常は 0、`--failonwarnings` を指定すると 1 を返した。両方の JSON の件数と診断は一致した。[公式資料と現行動作の調査](../research/2026-12-13-store-epub-validation.md)

ストアごとに追加の確認が必要になる。Apple Books は EPUB 内の画像に画素数の上限を設け、Kobo Writing Life はファイルサイズに上限を設ける。Google Play Books は MathML をサポート対象外とし、Kindle の Enhanced Typesetting は MathML の一部をサポートする。[入稿先ごとの要件](../research/2026-12-13-store-epub-validation.md#詳細)

## 実装すること

### 共通の検証

`megillah validate` は、Megillah の重大度で `error` と `warning` がともに 0 件のときに共通検証を通過とする。`notice` と `info` は合否に影響しない。既存の `--fail-on-warnings` は同じ厳格な判定を選ぶオプションとして受け付ける。

EPUBCheck に `--failonwarnings`、`--usage`、`--json -` を渡す。変換前に終了コード 0 または 1 を EPUBCheck の `FATAL`、`ERROR`、`WARNING` の件数と照合する。三つの各重大度について、件数が 0 なのにその重大度の診断がある場合、または件数が正なのにその重大度の診断が一つもない場合は実行エラーにする。検査器が診断を集約する場合があるため、件数と JSON のレコード数の照合は、各重大度の診断の有無で行う。

EPUBCheck の診断を Megillah の重大度へ次のように変換する。診断には元の識別子と、検査器が返した値を `source_severity` として保持する。対応表にない診断コードも同じ重大度の変換を適用する。未対応の重大度が来た場合は実行エラーにする。抑制済みの診断は公開する診断の集合から外す。

| EPUBCheck の重大度 | Megillah の公開レポート |
| --- | --- |
| `FATAL`、`ERROR` | `error` |
| `WARNING` | `warning` |
| `USAGE` | `notice` |
| `INFO` | `info` |
| `SUPPRESSED` | 抑制済みとして扱う |

### 入稿先別の事前検査

`--store` で EPUB 3 の追加検査を指定する。共通検証を一回行い、違反が見つかっても判定できる規則をすべて評価する。たとえば manifest を読めない場合も、Kobo 向けのファイルサイズは検査する。共通検証で報告した問題が規則の判定を妨げるときは、原因に依存する規則を未検査として記録し、その原因の診断を参照できるようにする。同じストアを繰り返し指定した場合は引数エラーにする。

ストアを指定したときは、所有者だけがアクセスできる一時領域に元のファイル名で一時コピーを作り、共通検証と追加検査に同じコピーを渡す。コピーには共有コアの圧縮入力の上限を適用する。追加検査では共有コアのアーカイブ項目名の検査、URI の解決、展開上限を使う。報告には元のファイル名と書籍内パスを使い、一時コピーは処理を終えたら破棄する。対応外の EPUB 版や上限超過など、すでに報告した違反とは別の理由で必須の検査を完了できない場合は実行エラーにする。Kindle 向けの規則の根拠はリフロー型のガイドラインなので、固定レイアウトを Kindle 向けに指定した場合も実行エラーとする。

| 入稿先 | 規則 | 初版で失敗とする条件 |
| --- | --- | --- |
| `kindle` | `kindle.mathml-element` | EPUB 内の XHTML の MathML 名前空間に `maction`、`mglyph`、`mlongdiv`、`msgroup`、`mstack` がある |
| `apple-books` | `apple-books.image-pixels` | manifest に載るローカルの JPEG または PNG の実寸の幅と高さの積が 5,600,000 を超える |
| `kobo` | `kobo.file-size` | EPUB ファイルが 100,000,000 バイトを超える |
| `google-play-books` | `google-play-books.cover-image` | manifest で `cover-image` として特定できるローカルの画像がない |
| `google-play-books` | `google-play-books.mathml` | manifest のコンテンツ文書に `mathml` がある |
| `google-play-books` | `google-play-books.scripted` | manifest のコンテンツ文書に `scripted` がある |

Apple Books の画像は CSS の表示サイズにかかわらず画像データのピクセル数で判定する。Kobo の 100 MB は Megillah では十進のバイト数として適用する。Google Play Books の表紙の識別に `cover-image` を使うことと、フォームを含みうる `scripted` を一律に弾くことは Megillah の保守的な入稿条件とする。[規則の出典と範囲](../research/2026-12-13-store-epub-validation.md#詳細)

レポートには入稿先で残る確認を記す。Kindle は Kindle Previewer、Apple Books は最新の EPUBCheck と Apple Books での表示、Kobo は変換後の EPUB、Google Play Books は Partner Center と読者向けビューで確認する。いずれの入稿先でも、本文、目次、注、表紙と書籍が使う縦組み、ルビ、数式や図版を確認する。

### 合否と診断

終了コードは、実行した自動検査をすべて通過した場合は 0、共通検証またはストア別の規則に違反した場合は 1、引数や検査の実行に問題がある場合は 2 とする。実行エラーは標準エラーに原因を出し、標準出力に完了レポートを書かない。

ストア別の診断は規則、原因ごとのコード、重大度、対象パスと位置、修正の提案を保持する。ストアが公表した条件への違反は `error`、Megillah が追加した保守的な条件への違反は `warning` とする。CLI の人が読むレポートには、ストア名と自動検査の結果に続けて、診断とプレビューの確認手順を出す。診断カタログでは新しい段階 `12` を入稿先別の規則に使う。

共通検証とストア別検査の診断位置は、元の EPUB の修正箇所を指す。たとえば参照先が存在しない場合、修正すべき参照元を主位置とする。検査器が返した有効な位置と追加位置は保持し、一時コピーのファイル名や展開先のパスは元のファイル名や書籍内パスに対応づける。特定できない行・列は JSON で `null` とし、人が読む形式では確定したパスと位置までを表示する。

`error` と `warning` は、原因と対象を `message` に、修正の提案を `remedy` に入れ、人が読む形式では両方を表示する。外部診断の元の文言は `source_message` に保持し、原因が特定できるときは診断カタログから修正案を得る。特定できないときは、外部識別子と確認できた内容を保ち、`remedy` には対象箇所と検査器の診断を照合するなど、次に確認する項目を入れる。

この決定は、共通検証の合否とストア別検査に関して既存のバリデーション設計を更新し、CLI のヘルプにオプションを加える。合否が変わる仕様と README は実装と同時に更新する。[現行のバリデーション設計](https://github.com/tett23/megillah/blob/e4eccd1a0f499155297af46876980408b8c04b30/docs/adr/0004-epub-validation-cli-and-library.md)・[現行の CLI ヘルプ](https://github.com/tett23/megillah/blob/e4eccd1a0f499155297af46876980408b8c04b30/docs/adr/0005-default-validation-output-to-human.md)

## 実装しないこと

ストアのアカウントへの接続、入稿ファイルのアップロード、ストア独自の変換とプレビューの自動化を対象外とする。初版で扱う個別規則は表に示す。

## 型とデータ構造

共通レポートに `ValidationReport::passes_strict()` を追加する。既存の `passes(bool)` は明示的に重大度の扱いを選ぶ既存の呼び出しのために残す。CLI は `passes_strict()` を使う。人が読む形式と JSON は同じ診断と重大度を出す。JSON の共通レポートをスキーマ版 2 とし、`counts` は `error`、`warning`、`notice`、`info` ごとの公開診断レコード数とする。版 1 の `fatal` と `usage` の件数を読む呼び出し側は移行が必要となる。

`--store` を指定したときは、Rust API の `validate_epub_for_stores(input, options, stores)` と同じ結果を返す。Rust API は空のストア一覧と重複を引数エラーにする。追加レポートの `epubcheck` に版 2 の共通レポートを格納する。

~~~text
StoreValidationReport = {
  schema_version: 2,
  sha256: Hex64,
  epubcheck: ValidationReport,
  stores: [StoreReport, ...]
}
StoreReport = {
  store: Store,
  profile_version: 1,
  automatic_status: "passed" | "failed" | "incomplete" | "not_run",
  checked_rules: [RuleId, ...],
  unchecked_rules: [{ rule: RuleId, reason: String }, ...],
  diagnostics: [StoreDiagnostic, ...],
  preview: { instruction: String, reference_url: String }
}
StoreDiagnostic = {
  rule: RuleId,
  code: DiagnosticCode,
  severity: "error" | "warning",
  message: String,
  remedy: String,
  location: { path: String | null, line: UInt64 | null, column: UInt64 | null }
}
~~~

ストアの順序は引数順とし、規則の順序は表の順とする。違反があれば `failed`、すべての規則が通過すれば `passed` とする。違反が見つからず、未検査の規則が残っていれば `incomplete` とし、一つも規則を検査できなかった場合は `not_run` とする。

## CLI の呼び出しとヘルプ

~~~sh
megillah validate book.epub
megillah validate book.epub --store kindle --store apple-books --store kobo --store google-play-books
megillah validate book.epub --store google-play-books --format json
megillah validate --help
~~~

~~~text
Usage: megillah validate <EPUB> [OPTIONS]

Options:
  --format <human|text|json>  Report format [default: human]. text is an alias for human.
  --fail-on-warnings         Fail on EPUBCheck warnings [default]
  --store <STORE>            Check kindle, apple-books, kobo, or google-play-books. Repeatable.
  --epubcheck <PATH>          Path to the EPUBCheck executable [default: epubcheck]
  -h, --help                 Show this help
~~~

## 不変条件

- I1: 公開する重大度は `error`、`warning`、`notice`、`info` の四つであり、`error` と `warning` がともに 0 件のときだけ共通検証を通過する。
- I2: 検査器の終了コードとレポートが矛盾する場合、または検査の実行エラーがある場合は、完了レポートを返さない。
- I3: 指定されたストアについて判定できる規則をすべて検査し、失敗または未検査の規則があれば入稿先別検査を通過しない。
- I4: ストア別レポートは実行した規則、版、入力の SHA-256 とストア側で残る確認を保持する。
- I5: 診断位置は実際に検査した EPUB の修正箇所を指し、確定した位置と不明な位置を区別する。
- I6: `error` と `warning` は原因、対象、修正の提案または次に確認する項目を示す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| EPUBCheck の `WARNING` だけが 1 件 | `warning` を出し、終了コード 1 | I1 |
| EPUBCheck の `FATAL` が 1 件 | `error` を出し、`source_severity` に元の値を保持する | I1 |
| EPUBCheck の `USAGE` と `INFO` だけが各 1 件 | `notice` と `info` を出し、終了コード 0 | I1 |
| EPUBCheck の `WARNING` の診断があるが警告件数が 0 | 終了コード 2、標準出力は空 | I2 |
| 共通検証に警告があり、Kobo のサイズ制限にも違反する | 両方の診断を出し、終了コード 1 | I3 |
| 共通検証で壊れた manifest を報告し、Apple Books と Kobo を指定 | Apple Books の画像規則は未検査、Kobo のファイルサイズは判定する | I3, I4 |
| Apple Books 向けの PNG が 5,600,000 画素と 5,600,001 画素 | 前者は通過、後者は失敗 | I3 |
| Kobo 向けの入力が 100,000,000 バイトと 100,000,001 バイト | 前者は通過、後者は失敗 | I3 |
| 表紙を持ち、MathML の `mfrac` だけを使う有効な EPUB 3 を Kindle と Google Play Books に指定 | Kindle の自動検査は通過、Google Play Books は失敗 | I3, I4 |
| Google Play Books 向けに表紙を指定し忘れる | 表紙の診断を出して失敗する | I3 |
| Apple Books と Kobo の規則の両方に違反する | 両方の診断を返す | I3, I4 |
| 日本語を含む章でリンク先が存在しない | 参照元の書籍内パスと特定できる行・列を示し、診断文にリンク先と修正案を含める | I5, I6 |
| 外部診断の行・列が不明で、診断コードが未登録 | 既知のパスと元のメッセージを保ち、行・列は `null`、対処には次に確認する項目を示す | I5, I6 |

## 受けいれ条件

- A1: 実際の EPUBCheck を使い、警告 1 件だけの EPUB が共通検証で終了コード 1 となり、修正後は 0 となる。
- A2: EPUBCheck を通過する合成 EPUB を使い、CLI と Rust API が四つの入稿先の判定、診断と残る確認を同じ結果として返す。

## テスト設計

`adr0009_i1_strict_severities` と `adr0009_i2_incomplete_validation` で、重大度の変換、警告だけの失敗、notice と info だけの通過と、検査器の結果や必須リソースの異常を確かめる。`adr0009_i3_store_rules` では、合成 EPUB とサイズ・画像寸法の境界テストで各規則を確かめる。共通検証に違反があっても独立した規則を実行し、判定できなかった規則とその理由が分かることも確認する。`adr0009_i4_report_provenance` では、入力の SHA-256、規則・ストアの順序、各プレビュー手順と一時ファイルの片付けを確かめる。

`adr0009_a1_epubcheck_warning` は実際の EPUBCheck で警告だけを出す試料と修正後の EPUB を検査する。`adr0009_a2_cli_matches_store_api` は、四つのプロファイルを CLI と Rust API から呼び出してレポートを照合する。

`adr0009_i5_diagnostic_locations` は、日本語を含む章の既知位置と不明位置を含む診断を用い、参照元の書籍内パス、行・列、一時コピーからの対応づけを確かめる。`adr0009_i6_diagnostic_remedies` は、既知・未登録の診断を使い、人が読む形式と JSON で原因、対象、修正案または次の確認項目が得られることを確かめる。

## トレードオフ

警告を失敗にすると、警告を許容してきた既存の CI で修正が必要になる。ストア別検査では、検査器と個別規則が同じ EPUB を読むようにするため、一時コピーの作成に入力サイズ分の読み書きと領域を使う。

## 参考文献

- [EPUBCheck の CLI リファレンス](https://www.w3.org/publishing/epubcheck/docs/cli/)
- [Golem の重大度](https://github.com/tett23/golem/blob/4c5986fd9b14133b8611f8bfc601984a155c4e4c/docs/specifications.md#重大度)
- [ストア配信前の EPUB 検証の調査](../research/2026-12-13-store-epub-validation.md)
