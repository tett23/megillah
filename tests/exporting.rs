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
