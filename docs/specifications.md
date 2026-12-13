# Megillah specification

[日本語（機械翻訳）](specifications.ja.md)

## EPUB loading

Call megillah::open with EPUB bytes and Limits to get an immutable Book and its SHA-256 identifier.
The default limits are 16,384 entries, 1 GiB for the input, 2 GiB for the total decompressed data, and 256 MiB for an individual entry.
Callers can lower these limits. The error code for exceeding one is resource_limit, with an item path when applicable.
The core reads the archive in memory. It rejects unsafe archive paths and reports encrypted or fixed-layout books as unsupported. XML DTDs with declarations or external entities are unsupported.

Book::contents returns the navigation hierarchy. Book::chapter takes a zero-based spine index and returns the chapter's presentation tree. Book::resolve checks a reference against the manifest and returns an internal path and optional fragment.

## Chapter rendering

The reader renders reflowable XHTML with an offline subset of book CSS, internal fonts and images, ruby, and basic MathML.
It renders fallback text for unsupported content and identifies the source item where applicable.
Book scripts, form submissions, external resource loads and native host commands are blocked.

## Host integration

Create a Reader from a Book to navigate and render using the same state APIs as the standalone application.
Use Reader::document in an isolated iframe with scripts disabled. Internal links have a data-megillah-href attribute. The host can intercept clicks and pass its value to Reader::follow.
Use the current Position to persist the SHA-256 identifier, zero-based spine index, optional element ID, and byte offset in UTF-8 within the element. A host can pass a saved position to Reader::restore. A different book hash leaves the current position in place.

The macOS app can pick or open a local EPUB and keeps positions in the user's local application data. It displays chapters using the same library. Integration into the Aleph application is tracked by [ADR 0001](adr/0001-epub-reader.md).
