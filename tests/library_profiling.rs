use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use megillah::{ImportOutcome, Library};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const EPUB: &[u8] = include_bytes!("../fuzz/seeds/open_epub/minimal.epub");
const STAGES: [&str; 6] = [
    "import_read",
    "import_inspect",
    "import_commit",
    "list",
    "save_position",
    "reopen",
];

struct Fixture {
    root: TempDir,
    source: PathBuf,
    scratch: PathBuf,
}

impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Example book.epub");
        let scratch = root.path().join("scratch");
        fs::write(&source, bytes).unwrap();
        fs::create_dir(&scratch).unwrap();
        Self {
            root,
            source,
            scratch,
        }
    }

    fn command(&self, options: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_megillah"));
        command
            .arg("profile-library")
            .arg(&self.source)
            .args(options)
            .env("TMPDIR", &self.scratch)
            .env("TMP", &self.scratch)
            .env("TEMP", &self.scratch);
        command
    }

    fn run(&self, options: &[&str]) -> Output {
        self.command(options).output().unwrap()
    }
}

fn snapshot(path: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut entries = Vec::new();
    for child in fs::read_dir(path).unwrap() {
        let child = child.unwrap().path();
        if child.is_dir() {
            entries.extend(snapshot(&child));
        } else {
            let bytes = fs::read(&child).unwrap();
            entries.push((child, bytes));
        }
    }
    entries.sort_unstable();
    entries
}

#[test]
fn adr0012_i1_records_all_stages() {
    let fixture = Fixture::new(EPUB);
    let sha256 = format!("{:x}", Sha256::digest(EPUB));
    for (options, runs) in [
        (&["--format", "json"][..], 1),
        (&["--format", "json", "--runs", "100"][..], 100),
    ] {
        let output = fixture.run(options);
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty());
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["schema_version"], 1);
        assert_eq!(report["input_bytes"], EPUB.len());
        assert_eq!(report["sha256"], sha256);
        let samples = report["samples"].as_array().unwrap();
        assert_eq!(samples.len(), runs);
        for sample in samples {
            let sample = sample.as_object().unwrap();
            assert_eq!(sample.len(), STAGES.len());
            for phase in STAGES {
                assert!(sample[phase].as_u64().is_some(), "{sample:?}");
            }
        }
    }
    let output = fixture.run(&["--runs", "2"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("2 measured runs"));
    for phase in STAGES {
        assert!(
            text.lines()
                .any(|line| line.starts_with(phase) && line.ends_with(" ns (median)"))
        );
    }
}

#[test]
fn adr0012_i2_preserves_user_library() {
    let fixture = Fixture::new(EPUB);
    let root = fixture.root.path().join("user-bookshelf");
    let library = Library::open(&root).unwrap();
    let imported = library
        .import(std::slice::from_ref(&fixture.source))
        .unwrap();
    let ImportOutcome::Added { id, .. } = &imported[0] else {
        panic!("could not create existing bookshelf: {imported:?}");
    };
    let mut opened = library.open_book(id).unwrap();
    assert!(opened.reader.record_position(None, 1));
    library.save_position(id, opened.reader.position()).unwrap();
    let before = snapshot(&root);
    let output = fixture.run(&["--runs", "3", "--format", "json"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(snapshot(&root), before);
    assert_eq!(fs::read(&fixture.source).unwrap(), EPUB);
    assert_eq!(fs::read_dir(&fixture.scratch).unwrap().count(), 0);
}

#[test]
fn adr0012_i4_fails_without_report() {
    let fixture = Fixture::new(EPUB);
    let help = fixture.run(&["--help"]);
    assert!(help.status.success());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("Usage: megillah profile-library <EPUB>")
    );
    for options in [
        &["--runs", "0"][..],
        &["--runs", "101"][..],
        &["--spine", "0"][..],
        &["--format", "xml"][..],
    ] {
        let output = fixture.run(options);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(output.stderr.starts_with(b"error:"));
    }
    let bad_input = Fixture::new(b"not an EPUB");
    // The valid EPUB cannot be profiled when the temporary directory is a file.
    fs::remove_dir(&fixture.scratch).unwrap();
    fs::write(&fixture.scratch, b"not a directory").unwrap();
    for fixture in [bad_input, fixture] {
        let output = fixture.run(&["--format", "json"]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("Example book.epub"));
        assert!(error.starts_with("error:"));
    }
}

#[test]
fn adr0012_i4_reports_failed_output() {
    let fixture = Fixture::new(EPUB);
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = fixture
        .command(&["--format", "json"])
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.starts_with("error:"));
    assert!(error.contains("Example book.epub"));
    assert!(error.contains("Check the output destination."));
}
