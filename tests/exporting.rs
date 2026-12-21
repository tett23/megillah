use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const EPUB: &[u8] = include_bytes!("../fuzz/seeds/open_epub/minimal.epub");

fn export(input: &Path, destination: &Path, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_megillah"))
        .arg("export")
        .arg(input)
        .args(["--format", "json", "--output"])
        .arg(destination)
        .args(options)
        .output()
        .unwrap()
}

fn assert_rejected(output: Output, code: i32, text: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8(output.stderr).unwrap().contains(text),
        "expected diagnostic containing {text:?}"
    );
}

#[test]
fn adr0003_i3_cli_preserves_files_and_stdout_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.epub");
    fs::write(&input, EPUB).unwrap();
    let stdout = Path::new("-");
    assert_rejected(export(&input, stdout, &["--spine", "1"]), 1, "chapter");
    assert_rejected(
        export(&input, stdout, &["--anchor", "missing-anchor"]),
        1,
        "anchor",
    );
    assert_rejected(export(&input, stdout, &["--stream"]), 2, "requires");
    assert_rejected(export(&input, &input, &[]), 1, "refers to the input");
    assert_eq!(fs::read(&input).unwrap(), EPUB);

    let output = dir.path().join("existing.json");
    fs::write(&output, b"old export").unwrap();
    assert_rejected(export(&input, &output, &["--spine", "1"]), 1, "chapter");
    assert_eq!(fs::read(&output).unwrap(), b"old export");

    let oversized = dir.path().join("oversized.epub");
    fs::File::create(&oversized)
        .unwrap()
        .set_len(megillah::Limits::default().input_bytes as u64 + 1)
        .unwrap();
    assert_rejected(export(&oversized, stdout, &[]), 1, "input size limit");
}

#[test]
fn adr0011_i2_shared_export() {
    use megillah::{ExportFormat, Limits, ViewportOptions, open, prepare_viewport};

    let bytes = include_bytes!("../fuzz/seeds/open_epub/minimal.epub");
    let book = open(bytes, Limits::default()).unwrap();
    let options = ViewportOptions {
        width: 513,
        height: 512,
        ..ViewportOptions::default()
    };
    let prepared = prepare_viewport(&book, &options).unwrap();
    assert_eq!(prepared.options(), &options);
    assert!(prepared.document().contains("<main>"));
    let length = 513 * 512 * 4;
    assert!(prepared.with_rgba8(vec![0; length - 1]).is_err());
    let image = prepare_viewport(&book, &options)
        .unwrap()
        .with_rgba8(vec![0; length])
        .unwrap();
    let mut png = Vec::new();
    image.write(ExportFormat::Png, &mut png).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let mut json = Vec::new();
    image.write(ExportFormat::Json, &mut json).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json["width"], 513);
    assert_eq!(json["tiles"].as_array().unwrap().len(), 2);
    for format in [ExportFormat::Cbor, ExportFormat::CborSequence] {
        let mut bytes = Vec::new();
        image.write(format, &mut bytes).unwrap();
        assert!(!bytes.is_empty());
    }
    struct Broken;
    impl std::io::Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("output interrupted"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let error = image.write(ExportFormat::CborSequence, Broken).unwrap_err();
    assert!(error.to_string().contains("output interrupted"));
}

fn first_stderr_line(output: &Output) -> String {
    String::from_utf8(output.stderr.clone())
        .unwrap()
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn adr0017_i1_i3_export_anchor_message_is_escaped_once() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.epub");
    fs::write(&input, EPUB).unwrap();
    let stdout = Path::new("-");
    for (anchor, expected) in [
        ("nope", r#"anchor "nope" (EPUB/chapter.xhtml)"#),
        ("a\"b", r#"anchor "a\"b""#),
        ("a\\b", r#"anchor "a\\b""#),
        ("a\u{1b}b", r#"anchor "a\u{1b}b""#),
        ("見出し", r#"anchor "見出し""#),
    ] {
        let output = export(&input, stdout, &["--anchor", anchor]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let line = first_stderr_line(&output);
        assert!(line.starts_with("Could not export EPUB: "), "{line}");
        assert!(line.contains(expected), "{anchor:?}: {line}");
        assert!(!line.contains(r#"\"nope\""#), "{line}");
        assert!(!line.chars().any(char::is_control), "{line:?}");
    }
}

#[test]
fn adr0017_i1_profile_message_keeps_quotes_in_paths() {
    let dir = tempfile::tempdir().unwrap();
    for (name, expected) in [
        ("no \"such\".epub", "in no \"such\".epub:"),
        ("no\nsuch.epub", "in no\\nsuch.epub:"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_megillah"))
            .current_dir(dir.path())
            .arg("profile")
            .arg(name)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let line = first_stderr_line(&output);
        assert!(line.starts_with("Could not profile EPUB: "), "{line}");
        assert!(line.contains(expected), "{name:?}: {line}");
        assert!(
            line.ends_with("choose a readable regular EPUB file within the size limit"),
            "{line}"
        );
        assert!(!line.chars().any(char::is_control), "{line:?}");
    }
}
