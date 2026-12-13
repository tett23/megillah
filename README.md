# Megillah

[日本語（機械翻訳）](README.ja.md)

Megillah is a planned reflowable EPUB reader for the Golem suite.
The standalone reader and Aleph integration will share a [Rust reading core](docs/adr/0001-epub-reader.md).
This repository currently contains the design only.

## Development

Install [adr-guard](https://github.com/tett23/adr-guard) and run `git config core.hooksPath .githooks` after cloning.

CI checks documentation on pushes and pull requests to `main`. It skips the Rust job for documentation-only changes. When a Cargo manifest is present, the Rust job checks formatting, builds the project, and runs tests on stable Rust.
The [CI budget](docs/budgets.md) sets a 300-second target for the median pull request CI duration.

## License

Megillah is licensed under the [MIT License](LICENSE).
