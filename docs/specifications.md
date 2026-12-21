# Megillah specification

[日本語（機械翻訳）](specifications.ja.md)

## CLI entry point and help

Running `megillah` without arguments or with `-h`/`--help` prints the human-readable root help (including available subcommands and an `AI Help:` section) to standard output and exits with code 0. Unknown top-level subcommands fail with a message on standard error and a non-zero exit code. [ADR 0016](adr/0016-cli-help-human-and-ai-json.md)

`megillah open [EPUB]` launches the standalone macOS GUI reader when built with the `desktop` feature on macOS; on other platforms or builds without `desktop`, it prints an error to standard error and exits with a non-zero code. `megillah open --help` prints usage and exits with 0.

`megillah help [<SUBCOMMAND>...] [--human | --ai]` prints help for the root command or a subcommand (`open`, `validate`, `profile`, `profile-library`, `export`, `help`). `--human` is the default. Passing both `--human` and `--ai` fails with an exclusive-flag error. `--ai` emits a single JSON object (`schema_version: "1"`, `command`, `path`, `about`, `usage`, `args`, `options`, `subcommands`, `examples`) to standard output. Unknown subcommand paths leave standard output empty, write an error to standard error, and exit with a non-zero code.

## EPUB loading

Call megillah::open with EPUB bytes and Limits to get an immutable Book and its SHA-256 identifier.
The default limits are 16,384 entries, 1 GiB for the input, 2 GiB for the total decompressed data, and 256 MiB for an individual entry.
Callers can lower these limits. The error code for exceeding one is resource_limit, with an item path when applicable.
The core reads the archive in memory. It rejects unsafe archive paths and reports encrypted or fixed-layout books as unsupported. XML DTDs with declarations or external entities are unsupported.

The core opens reflowable EPUB 2.0.1 (`version="2.0"`) and EPUB 3 (`version="3.0"`) packages without converting between editions. For EPUB 3, it prefers a local XHTML navigation document (`properties="nav"`) and falls back to the NCX document referenced by `<spine toc="...">` when no `nav` item is present; EPUB 2.0.1 requires NCX. `Book::package_version` returns `PackageVersion::Epub2` or `PackageVersion::Epub3`, and `Book::navigation_source` returns `NavigationSource::Nav` or `NavigationSource::Ncx`. [ADR 0014](adr/0014-epub-201-and-30-compatibility.md)

Book::contents returns the navigation hierarchy. Book::chapter takes a zero-based spine index and returns the chapter's presentation tree. Book::resolve checks a reference against the manifest and returns an internal path and optional fragment.

## EPUB validation

Run `megillah validate <EPUB>` or call `megillah::validate_epub` to check a readable regular file with EPUBCheck. The executable defaults to `epubcheck` on PATH. Use `--epubcheck <PATH>` or `ValidationOptions::epubcheck` to select a different executable. Validation preserves the input bytes and works without a graphical session. [ADR 0004](adr/0004-epub-validation-cli-and-library.md)

The CLI fails on `error` and `warning` by default. The existing `--fail-on-warnings` option selects the same policy. The `notice` and `info` severities leave the result unchanged. The CLI and Rust callers can use `ValidationReport::passes_strict()` for the same result. [ADR 0009](adr/0009-strict-epub-validation-for-store-submission.md)

The default format is `human`, with `text` as an alias. `--format json` emits a structured report. Its `schema_version` is 2 and `counts` gives the number of diagnostic records at each of the four severities. EPUBCheck's `FATAL` maps to `error` and `USAGE` maps to `notice`. The report preserves external diagnostics in `source_code`, `source_severity`, and `source_message`. [ADR 0005](adr/0005-default-validation-output-to-human.md) · [ADR 0009](adr/0009-strict-epub-validation-for-store-submission.md)

Error and warning messages describe the cause and the affected file, item, or value. The `remedy` gives a possible fix or a concrete follow-up check. Diagnostics use paths in the original EPUB. Unknown lines and columns are `null` in JSON. Human-readable output shows the position up to the level known. Codes use prefix `01` for input, `09` for conformance, `10` for checker execution and reporting, and `12` for store rules. An unmapped EPUBCheck diagnostic has a null Megillah code. [Design principles](design-principles.md)

The command exits with 0 when the automated checks pass, 1 for a failed check, and 2 for invalid arguments or execution errors. Completed reports go to standard output. Execution errors go to standard error. The Rust API returns a report for completed checks and a coded `ValidationError` for execution failures.

### Store-specific validation

To check EPUB 3 store rules, repeat `--store` with the destinations you plan to use. Rust callers can use `megillah::validate_epub_for_stores`. The built-in rules cover the Kindle profile's unsupported MathML elements for reflowable books, the Apple Books 5,600,000-pixel limit for JPEG and PNG images, the Kobo 100,000,000-byte EPUB limit, and the Google Play Books profile's cover, MathML and scripted-content checks. [ADR 0009](adr/0009-strict-epub-validation-for-store-submission.md)

All selected profiles and EPUBCheck inspect the same private temporary copy, subject to the shared core's limits. A known defect blocks only the checks that depend on the affected data. The report lists the copy's SHA-256, the checker version, the profiles and rules checked, unchecked rules with reasons, and the preview steps to complete in each destination. In JSON, the store report has `schema_version: 2`, an `epubcheck` report, and a `stores` list in request order.

## EPUB profiling

Run `megillah profile <EPUB>` to time file reading, ZIP validation and extraction, package parsing, spine decoding, SHA-256 calculation, and generation of one chapter's body and style. The command uses the reader's input limit and works without the `desktop` feature. [ADR 0006](adr/0006-profile-epub-processing.md)

The command measures spine index 0 once by default, with horizontal text and an 18 CSS pixel font size. Use `--spine <INDEX>` to select a zero-based spine index and `--runs <COUNT>` for 1 to 100 trials. Each trial reads the file, opens the book, and renders the chapter.

The default human-readable report shows each stage's median time and the number of trials. With an even number of trials, it averages the middle two times and rounds down to a whole nanosecond.

The JSON report from `--format json` gives `schema_version` 1, the input `sha256` and `input_bytes`, the `spine_index`, and the ordered `samples`. Each sample gives the stage times in whole nanoseconds. The command exits with code 0 and prints the report after all trials complete with the same input hash. Exit code 1 indicates a measurement failure. Exit code 2 indicates invalid arguments. The failure message on standard error is the library's error text with only control characters escaped, so quotes and backslashes in file names appear as they are. [ADR 0017](adr/0017-show-quotes-unescaped-in-cli-errors.md)

The Rust function `profile_epub_file` takes a path and `ProfileOptions`. It uses the same stages, input checks, and report as the CLI. Call `profile_chapter` to measure an EPUB already in memory. [ADR 0011](adr/0011-reusable-rust-library-apis.md)

The repository enforces a CI performance budget for opening a synthetic 500-page bunko EPUB 3.3 fixture (25 chapters × 20 pages × 10 paragraphs) and rendering chapter 0 across all six stages. `scripts/ci/measure-bunko-500p.sh` runs `megillah profile --spine 0 --runs 31 --format json` and outputs the median total duration in milliseconds to three decimal places, which must be at most 5 ms. [ADR 0015](adr/0015-bunko-500p-performance-budget.md)

## Bookshelf profiling

Run `megillah profile-library <EPUB>` to measure reading, inspecting, and committing the import, listing the bookshelf, saving a reading position, and reopening the book. Each trial uses an empty temporary bookshelf and restores the start of the second chapter, or the first when the book has one chapter. The trial excludes temporary-directory setup and cleanup, position preparation, and graphical rendering. [ADR 0012](adr/0012-profile-bookshelf-operations.md)

`--runs <COUNT>` accepts 1 to 100 trials and defaults to 1. The human report gives the trial count and median per stage, with even-size medians rounded down to a whole nanosecond. `--format json` emits `schema_version` 1, the input `sha256` and `input_bytes`, and ordered samples with nanosecond values for `import_read`, `import_inspect`, `import_commit`, `list`, `save_position`, and `reopen`.

The command reports completion when every trial succeeds with the same input hash and exits with 0. A failed trial, changed input, or output error exits with 1. Invalid arguments exit with 2. The failure message on standard error is the library's error text with only control characters escaped, so quotes and backslashes in file names appear as they are. [ADR 0017](adr/0017-show-quotes-unescaped-in-cli-errors.md)

## Chapter rendering

The reader renders reflowable XHTML with an offline subset of book CSS, internal fonts and images, ruby, and basic MathML.
It renders fallback text for unsupported content and identifies the source item where applicable.
Book scripts, form submissions, external resource loads and native host commands are blocked.

## Chapter viewport export

`megillah export` captures one viewport from the selected EPUB chapter on macOS with the `desktop` or `macos-capture` feature. It uses the shared chapter document and applies the same restrictions on scripts and external communication as the reader. The capture has a white background and uses light appearance. The command waits for images and fonts before taking the snapshot. [ADR 0003](adr/0003-export-epub-to-png-and-canvas.md)

`--spine` takes a zero-based index and defaults to 0. `--anchor` aligns an element with the start of the viewport along the writing direction, limited by the available scroll range. When omitted the viewport starts at the beginning of the chapter. The default viewport is 1200 × 900 CSS pixels, horizontal, with an 18 CSS pixel font size. Font sizes from 10 to 48 CSS pixels are supported. `--scale` is 1 or 2 and defaults to 1. The output size is the viewport size multiplied by the scale. The result is limited to 8192 pixels per side and 16,777,216 pixels total.

PNG encodes the whole sRGB image. JSON and CBOR encode the same image as PNG tiles up to 512 × 512 output pixels. The version 1 document contains `version`, `sha256`, `spineIndex`, `anchor`, `width`, `height`, `scale`, and `tiles`. Each tile contains `x`, `y`, `width`, `height`, and `png`. JSON represents `png` as Base64 and CBOR uses a byte string. The receiving host can initialize the Canvas drawing buffer to `width` by `height` and place each decoded tile at its output pixel coordinates. Tiles run left to right within each row, from the top row down.

`--format cbor --stream` writes a CBOR Sequence. Each record is a two-element array. The `header` record contains the document fields except `tiles`, each `tile` record contains one tile, and the `end` record carries the tile count. A receiver can draw each tile when it arrives and recognizes completion after the tiles cover the drawing buffer and the final count matches. Standard output flushes after the header and each tile.

The command starts writing after validation and capture succeed. A file destination is atomically replaced after encoding and writing succeed. The input EPUB and its aliases are rejected as file destinations. Use `--output -` for standard output. An incomplete stream has no valid completion record. The failure message on standard error is the library's error text with only control characters escaped, so an `--anchor` ID missing from the chapter appears quoted once, as in `anchor "a\"b"`. [ADR 0017](adr/0017-show-quotes-unescaped-in-cli-errors.md)

Rust hosts call `prepare_viewport` with a book and `ViewportOptions` to get the chapter document. `PreparedViewport::with_rgba8` accepts row-major sRGB RGBA8 pixels of exactly the scaled width × height × 4 bytes. `CapturedViewport::write` writes PNG, JSON, CBOR, or CBOR Sequence to a caller-owned writer. On macOS, the `macos-capture` feature also exposes `capture_macos`. Call it on the main thread. It uses a hidden WebView and preserves the host's activation policy. The `desktop` feature enables `macos-capture`. [ADR 0011](adr/0011-reusable-rust-library-apis.md)

## Host integration

Create a Reader from a Book to navigate and render using the same state APIs as the standalone application.
Use Reader::document in an isolated iframe with scripts disabled. Internal links have a data-megillah-href attribute. The host can intercept clicks and pass its value to Reader::follow.
Use the current Position to persist the SHA-256 identifier, zero-based spine index, optional element ID, and byte offset in UTF-8 within the element. A host can pass a saved position to Reader::restore. A different book hash leaves the current position in place.

The macOS app uses the same reader and keeps reading positions in the user's local application data. Integration into the Aleph application is tracked by [ADR 0001](adr/0001-epub-reader.md).

Call `Library::open` with a host-managed directory to get the same bookshelf and reading positions as the standalone application. Use `import`, `list`, `open_book`, `save_position`, and `remove` to manage books and positions. An import returns an outcome per input path, in order. A listing includes diagnostics for individual damaged entries. The host owns file selection, interaction, and process exit. [ADR 0011](adr/0011-reusable-rust-library-apis.md)

## macOS bookshelf

When started via `megillah open` without a file path, Megillah displays its local bookshelf. **Add to Library…** registers one or more EPUB files and reports the result for each file. Direct opening through **Open EPUB…** or a launch argument leaves the bookshelf unchanged. Registration checks that the reader can open the EPUB. Use `megillah validate` for publishing checks. [ADR 0010](adr/0010-local-epub-bookshelf.md)

Drop local EPUB files from Finder onto the bookshelf or the reading view to register them. Megillah processes every file in the order reported by macOS, then opens the first available registered edition and restores its saved position when available. The bookshelf lists each result. In the reading view, **Import results** lists the same results, including invalid input and errors opening a registered copy. If no book opens, the current screen and reading position stay in place. The drop accepts regular files with a case-insensitive `.epub` extension. [ADR 0013](adr/0013-open-and-import-dropped-epubs.md)

The bookshelf keeps an app-local copy for each distinct SHA-256. It displays the primary title, creators in EPUB order, import time, and most recent open time. When the primary title is unavailable it shows the original filename. Search uses a Unicode NFKC-normalized, case-folded substring of the title or creators. The most recently opened books appear first, followed by unread books from most recently imported. Ties are ordered by hash.

Opening a bookshelf entry verifies its copy and restores the saved reading position for that edition. If the position cannot be restored, the app reports the cause and starts at the beginning. Import can carry over a direct-open position when its hash matches and the bookshelf has no position. Removing a book after confirmation deletes the bookshelf copy and its position. The original remains available at its own location.

## EPUB core fuzzing

The stable Rust test suite and the [nightly fuzz workflow](../.github/workflows/fuzz-nightly.yml) call the same two target functions. The `open_epub` target opens an in-memory archive. The `render_epub_chapter` target packages XHTML and CSS into a synthetic EPUB, opens it, and renders the first chapter in horizontal and vertical writing modes. Both targets accept at most 64 KiB of mutation input and use archive limits of 128 entries, 256 KiB input, 4 MiB expanded data and 1 MiB per entry. An ordinary error from the shared core ends only the current input.

The nightly workflow starts at 03:17 JST or by manual dispatch. Each target has its own Ubuntu job and uses a pinned nightly Rust toolchain, cargo-fuzz 0.13.2, libFuzzer and AddressSanitizer. Each job limits the search to 600 seconds, an input to 5 seconds and resident memory to 2 GiB. A target failure fails its job and leaves the other target running. The public summary records the target, tool versions, random seed, execution count, result and failure category. The workflow keeps failing inputs and mutated corpora out of public logs and artifacts. [ADR 0007](adr/0007-fuzz-epub-core-nightly.md)

### Local fuzzing

Run `sh fuzz/local.sh` to fuzz the two targets in order, starting with `open_epub`. Pass either target name to run it alone. The runner starts each target with a fresh temporary corpus seeded with the repository fixtures and uses the same pinned tools, sanitizer and input limits as the nightly jobs. [ADR 0008](adr/0008-local-epub-fuzzing.md)

The default search limit is 30 seconds per target. Pass `--seconds N` with 1–600 seconds or `--runs N` with 1–2,147,483,647 executions. A run count still has a 600-second search limit. Pass `--seed N` with a nonzero 32-bit unsigned integer to use a specific libFuzzer seed.

Standard output records the target, tool versions, seed, execution count and outcome. The runner deletes temporary output for successful targets and prints the local log path for a failed target. The failed target's temporary directory retains its raw log, corpus and any files saved by libFuzzer. A failure does not stop the other target. The command exits with 0 if all selected targets succeed, 1 if any fail, and 2 for invalid arguments.
