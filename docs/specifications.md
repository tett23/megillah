# Megillah specification

[日本語（機械翻訳）](specifications.ja.md)

## EPUB loading

Call megillah::open with EPUB bytes and Limits to get an immutable Book and its SHA-256 identifier.
The default limits are 16,384 entries, 1 GiB for the input, 2 GiB for the total decompressed data, and 256 MiB for an individual entry.
Callers can lower these limits. The error code for exceeding one is resource_limit, with an item path when applicable.
The core reads the archive in memory. It rejects unsafe archive paths and reports encrypted or fixed-layout books as unsupported. XML DTDs with declarations or external entities are unsupported.

Book::contents returns the navigation hierarchy. Book::chapter takes a zero-based spine index and returns the chapter's presentation tree. Book::resolve checks a reference against the manifest and returns an internal path and optional fragment.

## EPUB validation

Run `megillah validate <EPUB>` from the command line or call `megillah::validate_epub` from Rust. Both check a readable regular file using EPUBCheck. The executable defaults to `epubcheck` on PATH. Use `--epubcheck <PATH>` or `ValidationOptions::epubcheck` to select the executable explicitly. The input file is read without modification, and validation can run without a graphical session. [ADR 0004](adr/0004-epub-validation-cli-and-library.md)

The default output format is `human`, which displays the report as readable text. Use `--format human` to select it explicitly. `--format text` is an alias for `human`, and `--format json` prints a structured report. [ADR 0005](adr/0005-default-validation-output-to-human.md)

The report includes the checker version, counts by severity, messages, and locations. Unknown lines and columns are represented as `null` with `--format json`. Each diagnostic keeps the EPUBCheck identifier in `source_code`. For known causes, `code` contains a Megillah identifier such as `M09100`. Codes use the stage prefix `01` for input, `09` for conformance, and `10` for checker execution and reporting. A diagnostic without a mapping keeps its original message and location with a null Megillah code.

The command exits with 0 on success, 1 on conformance errors, and 2 on usage or execution errors. `--fail-on-warnings` also returns 1 for warnings. Completed reports go to standard output. Execution errors go to standard error. The Rust API returns a report for completed checks, including reports with conformance errors, and a coded `ValidationError` for execution failures.

## EPUB profiling

Run `megillah profile <EPUB>` to time file reading, ZIP validation and extraction, package parsing, spine decoding, SHA-256 calculation, and generation of one chapter's body and style. The command uses the reader's input limit and works without the `desktop` feature. [ADR 0006](adr/0006-profile-epub-processing.md)

The command measures spine index 0 once by default, with horizontal text and an 18 CSS pixel font size. Use `--spine <INDEX>` to select a zero-based spine index and `--runs <COUNT>` for 1 to 100 trials. Each trial reads the file, opens the book, and renders the chapter.

The default human-readable report shows each stage's median time and the number of trials. With an even number of trials, it averages the middle two times and rounds down to a whole nanosecond.

The JSON report from `--format json` gives `schema_version` 1, the input `sha256` and `input_bytes`, the `spine_index`, and the ordered `samples`. Each sample gives the stage times in whole nanoseconds. The command exits with code 0 and prints the report after all trials complete with the same input hash. Exit code 1 indicates a measurement failure. Exit code 2 indicates invalid arguments.

## Chapter rendering

The reader renders reflowable XHTML with an offline subset of book CSS, internal fonts and images, ruby, and basic MathML.
It renders fallback text for unsupported content and identifies the source item where applicable.
Book scripts, form submissions, external resource loads and native host commands are blocked.

## Host integration

Create a Reader from a Book to navigate and render using the same state APIs as the standalone application.
Use Reader::document in an isolated iframe with scripts disabled. Internal links have a data-megillah-href attribute. The host can intercept clicks and pass its value to Reader::follow.
Use the current Position to persist the SHA-256 identifier, zero-based spine index, optional element ID, and byte offset in UTF-8 within the element. A host can pass a saved position to Reader::restore. A different book hash leaves the current position in place.

The macOS app can pick or open a local EPUB and keeps positions in the user's local application data. It displays chapters using the same library. Integration into the Aleph application is tracked by [ADR 0001](adr/0001-epub-reader.md).

## EPUB core fuzzing

The stable Rust test suite and the [nightly fuzz workflow](../.github/workflows/fuzz-nightly.yml) call the same two target functions. The `open_epub` target opens an in-memory archive. The `render_epub_chapter` target packages XHTML and CSS into a synthetic EPUB, opens it, and renders the first chapter in horizontal and vertical writing modes. Both targets accept at most 64 KiB of mutation input and use archive limits of 128 entries, 256 KiB input, 4 MiB expanded data and 1 MiB per entry. An ordinary error from the shared core ends only the current input.

The nightly workflow starts at 03:17 JST or by manual dispatch. Each target has its own Ubuntu job and uses a pinned nightly Rust toolchain, cargo-fuzz 0.13.2, libFuzzer and AddressSanitizer. Each job limits the search to 600 seconds, an input to 5 seconds and resident memory to 2 GiB. A target failure fails its job and leaves the other target running. The public summary records the target, tool versions, random seed, execution count, result and failure category. The workflow keeps failing inputs and mutated corpora out of public logs and artifacts. [ADR 0007](adr/0007-fuzz-epub-core-nightly.md)

### Local fuzzing

Run `sh fuzz/local.sh` to fuzz the two targets in order, starting with `open_epub`. Pass either target name to run it alone. The runner starts each target with a fresh temporary corpus seeded with the repository fixtures and uses the same pinned tools, sanitizer and input limits as the nightly jobs. [ADR 0008](adr/0008-local-epub-fuzzing.md)

The default search limit is 30 seconds per target. Pass `--seconds N` with 1–600 seconds or `--runs N` with 1–2,147,483,647 executions. A run count still has a 600-second search limit. Pass `--seed N` with a nonzero 32-bit unsigned integer to use a specific libFuzzer seed.

Standard output records the target, tool versions, seed, execution count and outcome. The runner deletes temporary output for successful targets and prints the local log path for a failed target. The failed target's temporary directory retains its raw log, corpus and any files saved by libFuzzer. A failure does not stop the other target. The command exits with 0 if all selected targets succeed, 1 if any fail, and 2 for invalid arguments.
