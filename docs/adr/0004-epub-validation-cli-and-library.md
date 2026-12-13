# ADR 0004: EPUB バリデーションを CLI と Rust ライブラリから実行する

Status: superseded [{"part":"CLI の呼び出しとヘルプ","by":["docs/adr/0005-default-validation-output-to-human.md"]},{"part":"公開前の合否、診断の重大度とレポート","by":["docs/adr/0009-strict-epub-validation-for-store-submission.md"]}]

## 文脈

EPUB の制作パイプラインとアプリケーションから、同じバリデーションを実行して位置付きの診断を受け取りたい。`megillah validate` をコマンドラインの入口とし、Rust の呼び出し側も同じバリデーション処理を使う。

## 調査した事項

[ADR 0001](0001-epub-reader.md) の `open` は、アーカイブ、パッケージと spine を読み、Megillah で表示するためのデータを返す。EPUBCheck の EPUB 規格への適合検査は、これとは別の処理である。[Megillah の open](https://github.com/tett23/megillah/blob/128e337d2860d80a08711965f5f500c2b7d764c8/src/lib.rs#L126-L149)

EPUBCheck 5.3.0 に `--json -` を指定し、診断を JSON で取得できた。適合した論文の試料はエラー、警告とも 0 件だった。manifest に MathML の宣言を欠く試料は、章のパスとともに `OPF-014` を返した。両試料の JSON には検査器の版と重要度別件数があり、後者の診断には行と列の不明値として `-1` が入っていた。[EPUBCheck CLI の JSON レポート](https://www.w3.org/publishing/epubcheck/docs/cli/#getting-a-report-in-a-structured-format)

Golem は、大文字の接頭辞、段階の 2 桁、段階内の番号 3 桁で診断コードを表す。コードは原因ごとに割り当て、廃止しても別の意味に再利用しない。[Golem root ADR 0061](https://github.com/tett23/golem/blob/005de763b06c9d48493d597f392a1dc178b55a55/docs/adr/0061-five-digit-diagnostic-codes.md#コードの形)・[Golem root ADR 0132](https://github.com/tett23/golem/blob/005de763b06c9d48493d597f392a1dc178b55a55/docs/adr/0132-setting-command-codes-by-cause.md#原因とコード)

## 実装すること

`megillah validate` と Rust の `validate_epub` は、呼び出し側が指定したローカルの EPUB ファイルを、インストール済みの EPUBCheck で検査する。`megillah validate` は GUI を起動せず、EPUBCheck を実行できる環境で使える。Rust API はデスクトップ機能を無効にしたビルドからも使える。

入力は読み取り可能な通常ファイルとし、処理前に絶対パスへ解決する。EPUBCheck の実行ファイルはオプションで指定でき、省略時は `PATH` の `epubcheck` を使う。実行ファイルと各引数は個別に渡し、シェルを介さない。検査器の読み取り専用モードを使い、検査のための EPUB の複製や入力の書き換えを行わない。

検査器の JSON を読み、版、重要度別件数、すべての診断と検査器が報告した追加位置数を返す。位置が不明な行と列は Rust の `None` と JSON の `null` に正規化する。診断は最初の報告位置のパス、行、列、Megillah のコード、検査器のコードの順に並べる。不明な値は各項目の末尾に置き、同じキーを持つ診断は検査器の順を保つ。CLI の JSON は `schema_version: 1` を持ち、テキスト出力も同じレポートを使う。

適合しない EPUB に対しても、検査が完了した場合は診断付きのレポートを返す。起動失敗、異常終了、レポートの欠落や不正な JSON は実行エラーとする。検査器の終了コード 0 と 1 は、有効なレポートと重要度別件数を照合して解釈する。CLI は適合で 0、fatal または error のある結果で 1、引数や実行のエラーで 2 を返す。`--fail-on-warnings` のときは警告のみの結果でも 1 とする。検査完了時のレポートは標準出力に、実行エラーの診断は標準エラーに出す。

### 診断コード

Megillah の診断コードは `M`、段階を表す ASCII 数字 2 桁、段階内の番号を表す ASCII 数字 3 桁を続けた形とする。段階内の採番は `100` から始める。

| `M` の直後の 2 桁 | 段階 | 対象 |
| --- | --- | --- |
| `01` | 入力 | ファイルの存在、種別、パスの解決、読み取り |
| `09` | EPUB の適合検査 | EPUBCheck が報告した書籍内の適合性の問題 |
| `10` | 検査器の実行とレポート受け取り | EPUBCheck の起動、終了、JSON レポートの読み取り |

同じ原因には、呼び出し方、重大度、メッセージの言語にかかわらず同じコードを使う。原因ごとのコード、修正方法と外部コードとの対応は一つの診断カタログで管理する。廃止したコードは欠番とし、別の意味に再利用しない。

EPUBCheck の診断には元の識別子を `source_code` に保持する。検査器の版と識別子から原因を一意に判定できるときに、対応表から Megillah の `code` を割り当てる。対応表にない識別子や、一つの識別子で複数の原因を報告する診断は、`code: null` として元の診断を返す。翻訳されたメッセージから原因を推定したり、共通コードにまとめたりしない。CLI のテキストでは、割り当て済みの診断を `error[M09100]` の形で表示し、元の識別子も添える。未割り当ての診断は `error[EPUBCheck RSC-005]` のように検査器の識別子を表示する。

初版の外部コードの対応表は EPUBCheck 5.3.0 を対象とする。別の版や識別子を対応表に追加するときは、既存の原因と一致すれば既存の Megillah コードを使う。各版の対応表にない診断も、検査結果には残す。[W3C EPUBCheck の診断メッセージ一覧](https://www.w3.org/publishing/epubcheck/docs/messages/)

| コード | 原因 | EPUBCheck の識別子 |
| --- | --- | --- |
| `M01100` | 入力ファイルが存在しない | — |
| `M01101` | 入力が通常ファイルでない | — |
| `M01102` | 入力パスを解決できない | — |
| `M01103` | 入力ファイルを開いて読めない | — |
| `M09100` | manifest の項目に必要なプロパティが宣言されていない | `OPF-014` |
| `M09101` | `META-INF/container.xml` がアーカイブにない | `RSC-002` |
| `M09102` | 参照先のリソースがアーカイブにない | `RSC-007`、`RSC-007w` |
| `M09103` | 参照先のリソースが manifest に宣言されていない | `RSC-008` |
| `M09104` | 参照先の文書に指定されたフラグメント ID がない | `RSC-012` |
| `M10100` | EPUBCheck の実行ファイルが見つからない | — |
| `M10101` | 実行ファイルを起動できない | — |
| `M10102` | 検査器がシグナルなどで終了コードを返さず終了した | — |
| `M10103` | 検査器が 0 と 1 以外の終了コードを返した | — |
| `M10104` | レポートが空である | — |
| `M10105` | レポートを JSON として読めない | — |
| `M10106` | JSON に必須のフィールドがないか、フィールドの型が違う | — |
| `M10107` | 検査器の終了コードと重要度別件数が一致しない | — |

実行エラーは `ValidationError::code()` で対応するコードを返す。CLI も同じコードを標準エラーに表示する。CLI の引数の解釈に失敗した場合は、使い方を示して終了コード 2 を返す。

## 実装しないこと

初版は EPUBCheck の同梱や自動インストール、展開済みディレクトリと単独 XHTML の検査、DRM 付き入力の復号、リーダーごとの画面やリンク移動の確認を扱わない。

## 型とデータ構造

```rust
pub fn validate_epub(
    input: &Path,
    options: &ValidationOptions,
) -> Result<ValidationReport, ValidationError>;
```

`ValidationOptions` には `epubcheck: Option<PathBuf>` を置く。`ValidationReport` はスキーマ版、検査器の版、fatal、error、warning、usage の各件数、`Vec<Diagnostic>` を持つ。`Diagnostic` は `code: Option<DiagnosticCode>`、`source_code: String`、重要度、テキスト、位置の配列、追加位置数を持つ。位置は書籍内パス、行、列それぞれの任意値を持つ。`ValidationReport::passes(fail_on_warnings: bool)` は診断件数から成否を判定する。`ValidationError` は診断カタログにある実行エラーの原因を区別する。

## CLI の呼び出しとヘルプ

```sh
megillah validate book.epub
megillah validate book.epub --format json --fail-on-warnings
megillah validate book.epub --epubcheck /opt/bin/epubcheck
megillah validate --help
```

```text
Usage: megillah validate <EPUB> [OPTIONS]

Options:
  --format <text|json>     Report format [default: text]
  --fail-on-warnings      Exit with status 1 when warnings are present
  --epubcheck <PATH>      Path to the EPUBCheck executable [default: epubcheck]
  -h, --help              Show this help
```

## 不変条件

- I1: 検査が完了した EPUB には重要度別件数と診断を返し、ライブラリと CLI で同じ判定を得る。
- I2: 入力、検査器の起動、検査器の異常終了またはレポートのエラーでは、適合の判定を返さない。
- I3: 同じ入力から得た Rust のレポートと CLI の JSON は、検査器の版、件数、診断コード、位置が一致し、入力のバイト列は変わらない。
- I4: 各 Megillah コードは一つの原因にだけ対応し、外部コードを一意に解釈できない診断も、元の識別子、メッセージ、位置、重要度を保つ。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| エラーと警告が 0 件 | 終了コード 0 | I1 |
| 警告のみ 1 件 | 既定では終了コード 0、`--fail-on-warnings` では 1 | I1 |
| エラー 1 件、行と列が不明 | 終了コード 1 と診断。行と列は `null` | I1, I3 |
| 入力ファイルがない、実行ファイルがない、不正な JSON を出力 | 終了コード 2 と、それぞれ `M01100`、`M10100`、`M10105` | I2, I4 |
| 空白を含むファイル名 | ファイル名を一つの引数で渡し、入力の SHA-256 が前後で一致する | I3 |
| 既知の版の `OPF-014` を日本語と英語で受信 | どちらも `code: "M09100"`、`source_code: "OPF-014"` | I4 |
| 同じ原因を `RSC-007` と `RSC-007w` で受信 | どちらも `M09102`。元の識別子と重大度はそれぞれ保持 | I4 |
| 未登録の識別子または複数の原因を表す `RSC-005` | `code: null` と元の診断。重要度に従い成否を判定 | I1, I4 |

## 受けいれ条件

- A1: 実際の EPUBCheck 5.3.0 を使い、正しい試料と MathML 宣言を欠く試料を CLI と Rust API から検査できる。
- A2: ヘッドレス環境で `megillah validate --format json` の結果を JSON として取得できる。

## テスト設計

`adr0004_i1_validation_statuses`、`adr0004_i2_operational_errors`、`adr0004_i3_cli_matches_library` は固定した JSON を返す検査器を使い、件数、終了コード、位置、ファイル名の扱いを確かめる。`adr0004_i4_codes_identify_causes` はコードの形式、段階、重複と欠番、言語によらない割り当て、未割り当ての診断の保持を検査する。

デスクトップ機能なしで CLI と API をビルドし、A2 を確かめる。A1 では実際の EPUBCheck で論文の試料と MathML 宣言を欠く試料を検査する。後者に `M09100`、`OPF-014` と章のパスが含まれることを照合する。

## トレードオフ

EPUBCheck を呼び出すことで、規格の検査規則と診断カタログを共有できる。CLI とライブラリを使う環境に EPUBCheck の実行環境が必要になり、検査エンジンの版によって結果が変わりうるため、レポートに版を含める。

## 参考文献

- [EPUB リーダーの再検証](../research/2026-12-13-epub-reader-recheck.md)
- [W3C EPUBCheck の CLI リファレンス](https://www.w3.org/publishing/epubcheck/docs/cli/)
- [W3C EPUBCheck の診断メッセージ一覧](https://www.w3.org/publishing/epubcheck/docs/messages/)
- [EPUBCheck 5.3.0 のリリースノート](https://github.com/w3c/epubcheck/releases/tag/v5.3.0)
