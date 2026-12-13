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

## Chapter rendering

The reader renders reflowable XHTML with an offline subset of book CSS, internal fonts and images, ruby, and basic MathML.
It renders fallback text for unsupported content and identifies the source item where applicable.
Book scripts, form submissions, external resource loads and native host commands are blocked.

## Host integration

Create a Reader from a Book to navigate and render using the same state APIs as the standalone application.
Use Reader::document in an isolated iframe with scripts disabled. Internal links have a data-megillah-href attribute. The host can intercept clicks and pass its value to Reader::follow.
Use the current Position to persist the SHA-256 identifier, zero-based spine index, optional element ID, and byte offset in UTF-8 within the element. A host can pass a saved position to Reader::restore. A different book hash leaves the current position in place.

The macOS app can pick or open a local EPUB and keeps positions in the user's local application data. It displays chapters using the same library. Integration into the Aleph application is tracked by [ADR 0001](adr/0001-epub-reader.md).
