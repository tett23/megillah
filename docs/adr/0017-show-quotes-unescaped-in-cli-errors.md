# ADR 0017: `export` と `profile` の失敗の文面で、引用符と `\` を二重に書き換えない

Status: proposed

## 文脈

`megillah export --anchor <ID>` に章に無い ID を渡すと、標準エラー出力の文面で ID を囲む引用符が `\"` と出る。
たとえば `--anchor nope` では `anchor \"nope\"` と出て、利用者は `\` を ID の一部か、文面を組むときの誤りと読む。
この `\` は、ライブラリが ID を引用符で囲んだ後に、CLI が文面全体をもう一度 Rust の `escape_debug` で書き換えたために入る。
同じ書き換えは `megillah profile` と `megillah profile-library` の失敗の文面にもあり、利用者の渡したファイルの名前の引用符と `\` も書き換える。

[tett23/megillah ADR 0003](https://github.com/tett23/megillah/blob/main/docs/adr/0003-export-epub-to-png-and-canvas.md) は、`export` が「失敗時は標準エラーに診断を出し、終了コードを非ゼロにする」と決めた。
[設計原則](https://github.com/tett23/megillah/blob/main/docs/design-principles.md)は、`error` の診断文に対象の値を含めることを求める。
しかし、どちらも、対象の値を文面にどう書くかを決めていない。
この ADR は、文面の中の値を一度だけ書き換え、制御文字のほかの字をそのまま見せることを決める。

## 調査した事項

megillah fc169c9 (origin/main) から作った `~/.local/bin/megillah` で、リポジトリの `fuzz/seeds/open_epub/minimal.epub` を入力にして次を確かめた（2026-12-22）。
`--anchor` の検査は WebKit を使う前に終わるので、サンドボックスの中でも外でも同じ文面だった。

| コマンド | 標準エラー出力 | 終了コード |
| --- | --- | --- |
| `megillah export minimal.epub --format json --output out.json --anchor nope` | `Could not export EPUB: anchor \"nope\" (EPUB/chapter.xhtml): anchor is unavailable in the selected chapter. choose an ID in the chapter or omit the anchor` | `1` |
| 同じで `--anchor 'a"b'` | `... anchor \"a\\\"b\" (EPUB/chapter.xhtml): ...` | `1` |
| 同じで `--anchor 'a\b'` | `... anchor \"a\\\\b\" (EPUB/chapter.xhtml): ...` | `1` |
| 同じで `--anchor $'a\x1bb'`（ESC を含む） | `... anchor \"a\\u{1b}b\" (EPUB/chapter.xhtml): ...` | `1` |
| 同じで `--anchor 見出し` | `... anchor \"見出し\" (EPUB/chapter.xhtml): ...` | `1` |
| `megillah profile 'no "such".epub'` | `Could not profile EPUB: EPUB input for run 1 in no \"such\".epub: No such file or directory (os error 2). choose a readable regular EPUB file within the size limit` | `1` |

文面は二か所で組まれる。
一つめに、[src/export/mod.rs](https://github.com/tett23/megillah/blob/fc169c9/src/export/mod.rs#L158-L166) は、章に無い ID の `ExportError` の対象を `format!("anchor {anchor:?}")` で作る。
`{anchor:?}` は Rust の `Debug` の書式で、ID を `"` で囲み、中の `"`、`\`、制御文字を `\"`、`\\`、`\u{1b}` などに書き換える。
WebKit の失敗の `ExportError` も、[同じファイルの 271 行目](https://github.com/tett23/megillah/blob/fc169c9/src/export/mod.rs#L267-L278)で同じ書式を場所に使う。
二つめに、[src/bin/export/mod.rs](https://github.com/tett23/megillah/blob/fc169c9/src/bin/export/mod.rs#L152-L158) は、`error.to_string().escape_debug()` を `Could not export EPUB: {}` に入れる。
`str::escape_debug` は、一つめで入った `"` と `\` をもう一度 `\"` と `\\` に書き換える。
[src/bin/profile/mod.rs](https://github.com/tett23/megillah/blob/fc169c9/src/bin/profile/mod.rs#L161-L172) の `Could not profile EPUB: {}` と `error: Could not profile library: {}` も、`error.escape_debug()` を使う。

`escape_debug` を入れた理由は、コミット（9a7159c、57b9370、580b1bc）にも ADR にも書かれていない。
EPUB の中の名前やパスが文面に入るので、端末を操作する制御文字を出さないために入れた、と推測する（推測）。
`git grep '\\\\"' origin/main -- tests src` は何も返さず、`\"` の文面を前提にしたテストは無い。
[tests/exporting.rs](https://github.com/tett23/megillah/blob/fc169c9/tests/exporting.rs#L27-L40) の `adr0003_i3_cli_preserves_files_and_stdout_on_failure` は、章に無い ID の文面に `anchor` を含むことだけを確かめる。

## 実装すること

- `src/bin/` に、文字列の中の制御文字 (`char::is_control` が真の字) だけを `char::escape_debug` で書き換え、ほかの字をそのまま返す関数を一つ置く。改行は `\n`、タブは `\t`、ESC は `\u{1b}` になる。
- `src/bin/export/mod.rs` の `escape_debug()` と、`src/bin/profile/mod.rs` の二つの `escape_debug()` を、その関数に替える。
- `src/export/mod.rs` の `format!("anchor {anchor:?}")` は変えない。ID は一度だけ `Debug` の書式で囲まれ、空白や引用符を含む ID も境目が分かる。
- `docs/specifications.md` の「Chapter viewport export」「EPUB profiling」「Bookshelf profiling」の節と、`docs/specifications.ja.md` の対応する「章の表示領域の書き出し」「EPUB の処理時間の計測」「本棚の処理時間の計測」の節に、失敗の文面の値の書き方を 1 文ずつ足し、この ADR へリンクする。

## 実装しないこと

- ライブラリの `ExportError` の `Display` の文面を変えること。Rust から使う側が受ける文面は、今のとおりとする。
- `validate` の診断の文面を変えること。`validate` は `escape_debug` を使っていない。
- 失敗の文面を JSON で出す選択肢を足すこと。
- 終了コードと出力先を変えること。[ADR 0003](0003-export-epub-to-png-and-canvas.md) と [tett23/megillah ADR 0006](https://github.com/tett23/megillah/blob/main/docs/adr/0006-profile-epub-processing.md) のとおりとする。

## CLI の呼び出しとヘルプ

呼び出しとヘルプは変えない。
直した後の失敗の文面は次のとおりになる。

```text
$ megillah export minimal.epub --format json --output out.json --anchor nope
Could not export EPUB: anchor "nope" (EPUB/chapter.xhtml): anchor is unavailable in the selected chapter. choose an ID in the chapter or omit the anchor
$ megillah export minimal.epub --format json --output out.json --anchor 'a"b'
Could not export EPUB: anchor "a\"b" (EPUB/chapter.xhtml): anchor is unavailable in the selected chapter. choose an ID in the chapter or omit the anchor
$ megillah profile 'no "such".epub'
Could not profile EPUB: EPUB input for run 1 in no "such".epub: No such file or directory (os error 2). choose a readable regular EPUB file within the size limit
```

## 不変条件

- I1: `export`、`profile`、`profile-library` の失敗の標準エラー出力の 1 行目は、接頭辞（`Could not export EPUB: ` など）の後に、ライブラリのエラーの `to_string()` の制御文字だけを `char::escape_debug` で書き換えた文字列が続いたものと等しい。
- I2: 同じ 1 行目に、制御文字 (`char::is_control` が真の字) は含まれない。
- I3: 章に無い ID を渡した `export` の 1 行目は、`anchor ` の後に ID の `Debug` の書式をちょうど一度当てた文字列を含む。
- I4: `src/bin/` の関数は、制御文字でない字を同じ順にそのまま返し、制御文字だけをその字の `char::escape_debug` の結果に置き換える。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `--anchor nope` | `anchor "nope" (EPUB/chapter.xhtml)` を含む | I1, I3 |
| `--anchor 'a"b'` | `anchor "a\"b"` を含む | I1, I3 |
| `--anchor 'a\b'` | `anchor "a\\b"` を含む | I1, I3 |
| `--anchor $'a\x1bb'` | `anchor "a\u{1b}b"` を含み、ESC の字を含まない | I1, I2, I3 |
| `--anchor 見出し` | `anchor "見出し"` を含む | I1, I3 |
| `profile 'no "such".epub'` | `in no "such".epub:` を含む | I1 |
| `profile` に改行を含むファイルの名前 | 改行が `\n` と出て、1 行目で文面が終わる | I1, I2 |
| `src/bin/` の関数に空の文字列 | 空の文字列 | I4 |
| `src/bin/` の関数に `"`、`\`、`見出し` | 入れた文字列と同じ | I4 |
| `src/bin/` の関数に改行、タブ、ESC | `\n`、`\t`、`\u{1b}` | I2, I4 |

## 受けいれ条件

- A1: `cargo test --locked` で、この ADR のテストと今のテストが通る。
- A2: `docs/specifications.md` と `docs/specifications.ja.md` の「実装すること」に挙げた節に、失敗の文面の値の書き方とこの ADR へのリンクがある。

## テスト設計

- `adr0017_i2_i4_escape_only_control_characters`: `src/bin/` の関数の単体テストで、空、`"`、`\`、ESC、改行、タブ、`見出し` を入れ、制御文字だけが書き換わることを確かめる。
- `adr0017_i1_i3_export_anchor_message_is_escaped_once`: `tests/exporting.rs` に足し、`minimal.epub` に `--anchor nope`、`a"b`、`a\b`、ESC を含む ID を渡し、表のとおりの部分の文字列を含み、`\"nope\"` を含まないことを確かめる。
- `adr0017_i1_profile_message_keeps_quotes_in_paths`: 一時ディレクトリの `no "such".epub`（作らない）を `profile` に渡し、`in no "such".epub:` を含むことを確かめる。
- A2: 手で確かめる。二つの仕様の節とリンクを読む。

## トレードオフ

`escape_debug` を外すだけにすれば、文面は読みやすくなるが、EPUB の中の名前やパスの制御文字が端末にそのまま届く。
`escape_debug` を残して `{anchor:?}` を外せば、ID の引用符は消えるが、パスや原因の中の `"` と `\` は二重のままで、空白を含む ID の境目も見えなくなる。
そのため、この ADR は、ライブラリが値を一度だけ囲み、CLI は制御文字だけを書き換える分担を選ぶ。

## 参考文献

- [Rust std: `str::escape_debug`](https://doc.rust-lang.org/std/primitive.str.html#method.escape_debug)
- [Rust std: `char::escape_debug`](https://doc.rust-lang.org/std/primitive.char.html#method.escape_debug)
- [Rust std: `char::is_control`](https://doc.rust-lang.org/std/primitive.char.html#method.is_control)
