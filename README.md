# Megillah

[日本語（機械翻訳）](README.ja.md)

Megillah is an offline reader for reflowable EPUB books in the Golem suite.
Host applications can use the Rust library to load, read, validate, and profile EPUBs, manage a bookshelf, and export a chapter viewport.
The standalone reader is available on macOS.

## Read a book

From a checkout, run the following command with stable Rust.
With no file path, `megillah open` opens the bookshelf. Running `megillah` without arguments prints the CLI help and available subcommands.

~~~sh
cargo run --locked --features desktop -- open
cargo run --locked --features desktop -- open path/to/book.epub
~~~

For human-readable or structured JSON CLI help (for AI agents), run:

~~~sh
cargo run --locked -- help
cargo run --locked -- help --ai
cargo run --locked -- help validate --ai
~~~

Drop EPUBs from Finder onto the bookshelf or the reading view to add them to the bookshelf and open the first available book. The bookshelf lists each result. In the reading view, open **Import results**.

Use **Add to Library…** to keep local copies of one or more EPUBs in the bookshelf. Search by title or creator, and select a book to resume reading. **Open EPUB…** and a file path after `--` open a book directly.

Use **Contents** or a link in the chapter to move within the book. **Back** returns to the previous reading position. **Text size** and **Vertical text** change the view of the current chapter.

## Validate an EPUB

Install [EPUBCheck](https://www.w3.org/publishing/epubcheck/docs/installation/) and make the `epubcheck` command available on your PATH. Validation fails on errors and warnings by default.

~~~sh
cargo run --locked -- validate path/to/book.epub
cargo run --locked -- validate path/to/book.epub --store kindle --store apple-books
cargo run --locked -- validate path/to/book.epub --store google-play-books --format json
~~~

Repeat `--store` to check an EPUB 3 for Kindle, Apple Books, Kobo, or Google Play Books. The report lists the checks performed and the preview steps to complete on each store.

The default report format is `human`. Use `--format json` for a structured report. Use `--epubcheck <PATH>` to select a different EPUBCheck executable. Rust applications can call `megillah::validate_epub` for the common check or `megillah::validate_epub_for_stores` to check store rules. Both work without the macOS reader. See the [validation specification](docs/specifications.md#epub-validation) and the [design principles](docs/design-principles.md).

## Profile EPUB processing

Use a release build to measure file reading, EPUB loading, and chapter rendering in the shared Rust core.

~~~sh
cargo run --release --locked -- profile path/to/book.epub --spine 0 --runs 5 --format json
~~~

`--spine` selects a chapter in the EPUB reading order, starting at 0. The default report shows the median time per stage. The JSON report includes each trial's stage times in nanoseconds.

To measure the bookshelf separately, run:

~~~sh
cargo run --release --locked -- profile-library path/to/book.epub --runs 31 --format json
~~~

Each trial measures import, listing, position saving, and reopening in a fresh temporary bookshelf. The default report shows stage medians. [Bookshelf profiling specification](docs/specifications.md#bookshelf-profiling)

## Export a chapter viewport

Build with the `desktop` or `macos-capture` Cargo feature on macOS. Specify the EPUB and choose PNG for an image, or JSON or CBOR for PNG tiles that a Canvas 2D host can place at their reported coordinates.

~~~sh
cargo run --locked --features desktop -- export book.epub --format png --output page.png
cargo run --locked --features desktop -- export book.epub --format json --spine 2 --anchor note --output chapter.json
cargo run --locked --features desktop -- export book.epub --format cbor --stream --output - > chapter.cborseq
~~~

Spine indexes start at 0. Use `--width`, `--height`, `--scale`, `--font-size`, and `--writing-mode` to set the output. `megillah export --help` lists the defaults, and the [export specification](docs/specifications.md#chapter-viewport-export) describes the Canvas fields and streaming records.

## Embed Megillah in a Rust application

Use `Library::open` with a host-managed directory for the bookshelf, or use `open` and `Reader` to load and read an individual EPUB. Call `profile_epub_file` to get the same trial data as the CLI. For export, call `prepare_viewport` and supply sRGB RGBA8 pixels from your host renderer, or enable `macos-capture` and call `capture_macos` on the main thread. The [host integration specification](docs/specifications.md#host-integration) describes the shared APIs.

## Development

Install [adr-guard](https://github.com/tett23/adr-guard) and run the commands below after cloning.

~~~sh
git config core.hooksPath .githooks
cargo test --locked
~~~

The [specification](docs/specifications.md) describes the library, supported content, and host integration.
CI skips the Rust job for documentation-only changes. The [CI budget](docs/budgets.md) caps the median pull request CI duration at 300 seconds.

### Fuzz the EPUB core

The stable test suite runs a fixed set of mutations against both fuzz targets.
To run both targets locally with AddressSanitizer on synthetic seeds, install the pinned tools and use the local runner.

~~~sh
rustup toolchain install "$(cat fuzz/nightly.txt)" --profile minimal --component rust-src
cargo +stable install --locked --version 0.13.2 cargo-fuzz
sh fuzz/local.sh
sh fuzz/local.sh open_epub --runs 1000 --seed 42
~~~

The local runner searches for 30 seconds per target by default. Select a single target by name or set the search limit with `--seconds N` or `--runs N`. The runner saves failed inputs and logs in a private temporary directory and prints the log path. It removes temporary output after successful runs.

The nightly GitHub Actions workflow runs the full search at 03:17 JST.
Its results show run counts and failure categories.

## License

Megillah is licensed under the [MIT License](LICENSE).
