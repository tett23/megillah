# ADR 0016: `megillah help` コマンドによる人間向けおよび AI 向け構造化 JSON ヘルプ出力と `open` サブコマンドへの GUI 起動分離

Status: accepted-pending

## 文脈

現状、`megillah` バイナリ（[src/bin/megillah.rs](../../src/bin/megillah.rs)）はルートレベルの `--help` や `help` サブコマンドを持たず、引数なしで起動したときは `desktop` feature 有効時に GUI リーダーを起動し、無効時にはエラーメッセージを出して非ゼロ終了する。
そのため、人間が最初に `megillah` を実行したときに利用可能なサブコマンドの一覧を得られず、AI エージェントがサブコマンドの引数やオプションを構造化 JSON で取得する手段もない。

そこで本 ADR では、独立した `megillah help [<SUBCOMMAND>...] [--human | --ai]` サブコマンドを追加し、引数なし起動時の挙動を「人間向けルートヘルプの標準出力表示（終了コード `0`）と末尾 `AI Help:` 案内」へ変更する。
あわせて、従来の引数なし GUI リーダー起動を明示的な `megillah open` サブコマンドへ移す。

## 調査した事項

`.worktrees/proposal-adrs` のコードベースを調査し、以下の事実を確認した。

- [src/bin/megillah.rs](../../src/bin/megillah.rs#L17-L26) の `main` 関数は `std::env::args_os().skip(1)` の先頭要素を `match` し、`validate`、`profile`、`profile-library`、`export` の 4 サブコマンドへディスパッチする。これら以外の入力（引数なし、`--help`、`-h`、未知のサブコマンドを含む）はすべて `_ => launch_reader()` へ進む。
- [src/bin/megillah.rs](../../src/bin/megillah.rs#L28-L44) の `launch_reader()` は、`#[cfg(all(target_os = "macos", feature = "desktop"))]` が有効な場合に `desktop::run()?` で GUI リーダーを起動して `ExitCode::SUCCESS` を返し、それ以外の環境・ビルドでは標準エラー出力へメッセージと各サブコマンドの `--help` 案内を出して `ExitCode::FAILURE` を返す。
- [src/bin/validate/mod.rs](../../src/bin/validate/mod.rs#L11-L18,L64,L117-L119)、[src/bin/profile/mod.rs](../../src/bin/profile/mod.rs#L10-L23,L70,L141-L143)、[src/bin/export/mod.rs](../../src/bin/export/mod.rs#L15-L27,L59-L61,L140-L142) では、各サブコマンドが独自の `HELP` 定数を持ち、`-h` / `--help` 指定時に標準出力へ出力して `ExitCode::SUCCESS` を返している。
- [tests/profiling.rs](../../tests/profiling.rs#L147-L156) および [tests/validation.rs](../../tests/validation.rs#L431-L465) では、`megillah profile --help` や `megillah validate --help` を `Command::new(env!("CARGO_BIN_EXE_megillah"))` で実行して検証している。
- [Cargo.toml](../../Cargo.toml#L20-L21) には `serde`（`derive` 機能付き）および `serde_json` がすでに `[dependencies]` に含まれている。

## 実装すること

### 1. GUI リーダー起動の `megillah open` サブコマンドへの分離

[src/bin/megillah.rs](../../src/bin/megillah.rs) の `main` 分岐に `"open"` を追加し、従来の `launch_reader()` を `open` サブコマンドの実行関数へ移す。
`megillah open` は `--help` / `-h` を受け付けた場合に `open` の人間向けヘルプを標準出力へ出して `ExitCode::SUCCESS` を返し、それ以外は `desktop` feature 有効かつ macOS であれば `desktop::run()?` を起動し、非対応環境では標準エラー出力へ案内を出して `ExitCode::FAILURE` を返す。

### 2. 引数なし起動、ルート `--help`、および未知サブコマンドの整理

引数なしで `megillah` を起動した場合、または `--help` / `-h` を第 1 引数に指定した場合は、人間向けルートヘルプを標準出力へ出して `ExitCode::SUCCESS` を返す。
このルートヘルプの末尾には `AI Help:` 節を設け、`megillah help [<SUBCOMMAND>...] --ai` を案内する。

一方、既知サブコマンドおよび `--help` / `-h` のいずれにも一致しない第 1 引数が渡された場合は、`launch_reader()` へフォールバックせず、未知のサブコマンドエラーを標準エラー出力へ出して `ExitCode::FAILURE` を返す。

### 3. 独立した明示的 `help` サブコマンドの追加

`main` 分岐に `"help"` を追加し、`megillah help [<SUBCOMMAND>...] [--human | --ai]` を処理するハンドラを新設する。
`--human` と `--ai` はどの位置にあっても解釈し、同時指定時は排他エラーを標準エラー出力へ出して `ExitCode::FAILURE` を返す。
どちらも指定しない場合は `--human` として扱う。

全サブコマンド（`open`、`validate`、`profile`、`profile-library`、`export`、`help`）の仕様を静的コマンド定義テーブルとして保持し、`--human` 時は対象コマンドの人間向けヘルプテキスト、`--ai` 時は `HelpAiDocument` を単一の JSON オブジェクトとして標準出力へ出力する。
指定されたサブコマンドパスに存在しないコマンド名が含まれる場合は、標準出力を空のままにし、標準エラー出力へエラーを出して `ExitCode::FAILURE` を返す。

## 実装しないこと

- 既存の `validate --help`、`profile --help`、`profile-library --help`、`export --help` の出力形式を変更すること（後方互換のため維持する）。
- `help` 以外のサブコマンドへ `--ai` ヘルプオプションを追加すること。
- 外部配布用の独立した JSON Schema ファイルの自動生成。

## 型とデータ構造

[src/bin/megillah.rs](../../src/bin/megillah.rs)（または新設する `src/bin/help/mod.rs`）に追加する引数型および JSON 出力型を以下に示す。
JSON スキーマは `voxid ADR 0055` に準拠する。

```rust
#[derive(Debug, PartialEq, Eq)]
enum HelpOutputMode {
    Human,
    Ai,
}

#[derive(Debug, PartialEq, Eq)]
struct HelpArgs {
    subcommands: Vec<String>,
    mode: HelpOutputMode,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
struct HelpAiDocument {
    schema_version: &'static str,
    command: String,
    path: Vec<String>,
    about: Option<String>,
    usage: String,
    args: Vec<HelpAiArg>,
    options: Vec<HelpAiOption>,
    subcommands: Vec<HelpAiSubcommand>,
    examples: Vec<String>,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
struct HelpAiArg {
    name: String,
    value_name: Option<String>,
    required: bool,
    multiple: bool,
    help: Option<String>,
    possible_values: Vec<String>,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
struct HelpAiOption {
    long: Option<String>,
    short: Option<String>,
    value_name: Option<String>,
    required: bool,
    takes_value: bool,
    help: Option<String>,
    possible_values: Vec<String>,
    env: Option<String>,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
struct HelpAiSubcommand {
    name: String,
    about: Option<String>,
}
```

## CLI の呼び出しとヘルプ

呼び出し構文は `megillah help [<SUBCOMMAND>...] [--human | --ai]` とする。
主な実行例は以下のとおりである。

- `megillah`（引数なし起動: ルートの人間向けヘルプと `AI Help:` 案内を標準出力へ出し、終了コード `0`）
- `megillah open`（GUI リーダーを起動する）
- `megillah help`（ルートの人間向けヘルプ）
- `megillah help --ai`（ルート `megillah` の構造化 JSON ヘルプ）
- `megillah help validate --ai`（`validate` サブコマンドの構造化 JSON ヘルプ）

引数なし起動時および `megillah help` 実行時の標準出力イメージを以下に示す。

```text
megillah - Offline EPUB reading core and standalone reader

Usage:
  megillah <SUBCOMMAND> [OPTIONS]

Subcommands:
  open             Launch the standalone GUI EPUB reader (requires desktop feature on macOS)
  validate         Validate an EPUB against structural and store rules
  profile          Profile EPUB rendering performance
  profile-library  Profile bookshelf library operations
  export           Render and export an EPUB viewport
  help             Show human-readable or AI-structured help

AI Help:
  megillah help [<SUBCOMMAND>...] --ai    Output machine-readable JSON help for AI agents
```

`megillah help --help` の標準出力イメージを以下に示す。

```text
Show human-readable or AI-structured help for megillah commands

Usage:
  megillah help [<SUBCOMMAND>...] [--human | --ai]

Arguments:
  [SUBCOMMAND]...  Target subcommand path (e.g. `validate` or `export`)

Options:
      --human      Output human-readable help text (default)
      --ai         Output machine-readable JSON for AI agents
  -h, --help       Print help
```

`megillah help validate --ai` の標準出力 JSON イメージを以下に示す。

```json
{
  "schema_version": "1",
  "command": "validate",
  "path": ["megillah", "validate"],
  "about": "Validate an EPUB against structural and store rules",
  "usage": "megillah validate <EPUB> [OPTIONS]",
  "args": [
    {
      "name": "epub",
      "value_name": "EPUB",
      "required": true,
      "multiple": false,
      "help": "Path to the EPUB file",
      "possible_values": []
    }
  ],
  "options": [
    {
      "long": "format",
      "short": null,
      "value_name": "human|text|json",
      "required": false,
      "takes_value": true,
      "help": "Report format [default: human]",
      "possible_values": ["human", "text", "json"],
      "env": null
    }
  ],
  "subcommands": [],
  "examples": [
    "megillah validate book.epub --format json"
  ]
}
```

## 不変条件

- `I1`: 引数なしで起動した `megillah` は、GUI リーダーを起動せず、`AI Help:` 節を含む人間向けルートヘルプを標準出力へ出力して終了コード `0` で終了する。
- `I2`: `megillah open` は、`desktop` feature が有効な macOS ビルドでは GUI リーダーを起動し、それ以外のビルドまたは OS では標準エラー出力へ要件メッセージを出力して非ゼロ終了コードで終了する。
- `I3`: `megillah help` は `--human` と `--ai` の同時指定を排他エラーとして拒否し、どちらも指定しない場合は `--human` 指定時と同一の人間向けヘルプを標準出力へ出力して終了コード `0` で終了する。
- `I4`: `megillah help [<SUBCOMMAND>...] --ai` は、存在する任意のサブコマンドパスに対して、`schema_version`（`"1"`）、`command`、`path`、`about`、`usage`、`args`、`options`、`subcommands`、`examples` を含む単一の有効な JSON オブジェクトのみを標準出力へ出力して終了コード `0` で終了する。
- `I5`: `megillah help <SUBCOMMAND>...` に存在しないサブコマンド名が含まれる場合、`--human` と `--ai` のいずれを指定しても標準出力は空であり、標準エラー出力へエラーを出力して非ゼロ終了コードで終了する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `megillah`（引数なし） | GUI を起動せず `AI Help:` 節を含むルートヘルプを標準出力へ出し、終了コード `0` | `I1` |
| `megillah open`（`desktop` 無効時） | 標準エラー出力へ要件メッセージを出し、非ゼロ終了コード | `I2` |
| `megillah help`（フラグなし） | `megillah help --human` と同一のヘルプを標準出力へ出し、終了コード `0` | `I3` |
| `megillah help --human --ai` | 排他エラーを標準エラー出力へ出し、非ゼロ終了コード | `I3` |
| `megillah help --ai` | `path: ["megillah"]` かつ `subcommands` に `open` を含む全サブコマンドを持つ有効な JSON を出力し、終了コード `0` | `I4` |
| `megillah help validate --ai` | `path: ["megillah", "validate"]` かつ `args`、`options`、および `examples` を含む有効な JSON を出力し、終了コード `0` | `I4` |
| `megillah help unknown-cmd --ai` | 標準出力は空、標準エラー出力へエラーを出し、非ゼロ終了コード | `I5` |

## 受けいれ条件

- `A1`: `cargo test` で、引数なし起動時の標準出力ヘルプおよび `AI Help:` 案内、`megillah open` の非 `desktop` 時挙動、`megillah help` の `--human` 既定動作、`--human --ai` 排他、`--ai` 構造化 JSON 出力、および不明サブコマンド時の非ゼロ終了を検証する統合テストがすべてパスする。
- `A2`: 既存の `megillah validate --help`、`megillah profile --help` 等の統合テスト（[tests/profiling.rs](../../tests/profiling.rs)、[tests/validation.rs](../../tests/validation.rs)）が引き続きすべてパスする。

## テスト設計

- `adr0016_i1_no_args_outputs_human_help_with_ai_hint`: 引数なしの `megillah` 実行が終了コード `0` で標準出力にルートヘルプおよび `AI Help:` 案内を返すことを検証する。
- `adr0016_i2_open_without_desktop_fails_with_message`: 非 `desktop` ビルドで `megillah open` が標準エラー出力にメッセージを出して非ゼロ終了コードになり、`megillah open --help` は終了コード `0` でヘルプを返すことを検証する。
- `adr0016_i3_help_defaults_to_human_and_rejects_conflicting_flags`: `megillah help` と `megillah help --human` の出力が一致すること、および `megillah help --human --ai` が非ゼロ終了コードになることを検証する。
- `adr0016_i4_help_ai_outputs_valid_json_for_root_and_subcommands`: `megillah help --ai`、`megillah help open --ai`、`megillah help validate --ai` の標準出力を JSON パースし、`schema_version == "1"`、`path`、`args`、`options`、`subcommands`、および `examples` が含まれることを検証する。
- `adr0016_i5_help_unknown_subcommand_fails_with_nonzero_exit`: `megillah help unknown-cmd` および `megillah help validate extra --ai` で標準出力が空、標準エラー出力が非空、終了コードが非ゼロになることを検証する。

## トレードオフ

従来の「引数なし起動で GUI リーダーを開く」仕様は、ターミナルやアプリランチャーから `megillah` を直接起動したときに即座にウィンドウが開く利点があった。
しかし、引数なし起動が GUI 起動に占有されると、CLI ツールとしての発見性（サブコマンド一覧や `--ai` ヘルプの案内）が失われ、`desktop` feature 無効ビルドでは引数なし実行が常に失敗する不整合が生じていた。

本 ADR では GUI リーダー起動を `megillah open` へ移し、引数なし起動を標準出力のヘルプ表示（終了コード `0`）に統一する。
既存の引数なし GUI 起動に依存する利用者は `megillah open` へのコマンド変更が必要になるが、macOS アプリバンドル（`.app`）から起動する場合はバンドル側で `open` を渡すことで運用上の影響を局所化でき、CLI として一貫したヘルプ体験を得られる。

## 参考文献

なし
