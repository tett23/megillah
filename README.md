# Megillah

[日本語（機械翻訳）](README.ja.md)

Megillah is an offline reader for reflowable EPUB books in the Golem suite.
The Rust library provides book loading, navigation, and a shared chapter renderer for host applications.
The standalone reader is available on macOS.

## Read a book

From a checkout, run the following command with stable Rust.
Use **Open EPUB…** to select a book, or pass a file path after `--`.

~~~sh
cargo run --locked --features desktop
cargo run --locked --features desktop -- path/to/book.epub
~~~

Use **Contents** or a link in the chapter to move within the book. **Back** returns to the previous reading position. **Text size** and **Vertical text** change the view of the current chapter.

## Validate an EPUB

Install [EPUBCheck](https://www.w3.org/publishing/epubcheck/docs/installation/) and make the `epubcheck` command available on your PATH.

~~~sh
cargo run --locked -- validate path/to/book.epub
cargo run --locked -- validate path/to/book.epub --format json
~~~

The default report format is `human`. Use `--format human` to select it explicitly, or `--format json` for structured output.

Use `--epubcheck <PATH>` to select a different EPUBCheck executable and `--fail-on-warnings` to fail on warnings. Rust applications can call `megillah::validate_epub` with a file path and validation options. Validation runs without the macOS reader.

## Profile EPUB processing

Use a release build to measure file reading, EPUB loading, and chapter rendering in the shared Rust core.

~~~sh
cargo run --release --locked -- profile path/to/book.epub --spine 0 --runs 5 --format json
~~~

`--spine` selects a chapter in the EPUB reading order, starting at 0. The default report shows the median time per stage. The JSON report includes each trial's stage times in nanoseconds.

## Development

Install [adr-guard](https://github.com/tett23/adr-guard) and run the commands below after cloning.

~~~sh
git config core.hooksPath .githooks
cargo test --locked
~~~

The [specification](docs/specifications.md) describes the library, supported content, and host integration.
CI skips the Rust job for documentation-only changes. The [CI budget](docs/budgets.md) caps the median pull request CI duration at 300 seconds.

## License

Megillah is licensed under the [MIT License](LICENSE).
