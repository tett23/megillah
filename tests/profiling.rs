use megillah::{Limits, RenderSettings, open, profile_chapter, render_chapter};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn epub() -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, source) in [
        ("mimetype", "application/epub+zip"),
        (
            "META-INF/container.xml",
            r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        (
            "book.opf",
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:megillah:profiling</dc:identifier><dc:title>Profile</dc:title><dc:language>en</dc:language></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="ch" href="ch.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="ch"/></spine></package>"#,
        ),
        (
            "nav.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol><li><a href="ch.xhtml">Chapter</a></li></ol></nav></body></html>"#,
        ),
        (
            "ch.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Profile</title><style>p { font-weight: bold; }</style></head><body><p id="start">Hello</p></body></html>"#,
        ),
    ] {
        archive
            .start_file(
                path,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        archive.write_all(source.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let directory = std::env::temp_dir().join(format!(
                "megillah-profile-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match std::fs::create_dir(&directory) {
                Ok(()) => {
                    std::fs::write(directory.join("Example book.epub"), bytes).unwrap();
                    return Self(directory);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("could not create test directory: {error}"),
            }
        }
    }

    fn run(&self, options: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_megillah"))
            .arg("profile")
            .arg(self.0.join("Example book.epub"))
            .args(options)
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn adr0006_i1_profile_records_stages() {
    let bytes = epub();
    let fixture = Fixture::new(&bytes);
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    for (options, runs) in [
        (&["--format", "json"][..], 1),
        (&["--format", "json", "--runs", "100"][..], 100),
    ] {
        let output = fixture.run(options);
        assert!(output.status.success(), "{:?}", output);
        assert!(output.stderr.is_empty());
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["schema_version"], 1);
        assert_eq!(report["input_bytes"], bytes.len());
        assert_eq!(report["sha256"], sha256);
        assert_eq!(report["spine_index"], 0);
        let samples = report["samples"].as_array().unwrap();
        assert_eq!(samples.len(), runs);
        for sample in samples {
            let sample = sample.as_object().unwrap();
            assert_eq!(sample.len(), 6);
            for phase in [
                "read_file",
                "archive",
                "package",
                "decode_spine",
                "sha256",
                "render_chapter",
            ] {
                assert!(sample[phase].as_u64().is_some(), "{sample:?}");
            }
        }
    }
}

#[test]
fn adr0006_i2_profile_matches_reader() {
    let bytes = epub();
    let book = open(&bytes, Limits::default()).unwrap();
    let normal = render_chapter(&book, 0, RenderSettings::default()).unwrap();
    let profiled = profile_chapter(&bytes, Limits::default(), 0).unwrap();
    assert_eq!(profiled.sha256, book.sha256());
    assert_eq!(profiled.chapter.body, normal.body);
    assert_eq!(profiled.chapter.style, normal.style);
}

#[test]
fn adr0006_i3_profile_rejects_failed_runs() {
    let fixture = Fixture::new(&epub());
    for (options, status) in [
        (&["--runs", "0"][..], 2),
        (&["--runs", "101"][..], 2),
        (&["--spine", "1", "--format", "json"][..], 1),
    ] {
        let output = fixture.run(options);
        assert_eq!(output.status.code(), Some(status));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
    let output = Fixture::new(b"not an EPUB").run(&["--format", "json"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(!output.stderr.is_empty());
}

#[test]
fn adr0006_a1_profile_reports_without_desktop() {
    let output = Command::new(env!("CARGO_BIN_EXE_megillah"))
        .args(["profile", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("Usage: megillah profile <EPUB>"));
    assert!(help.contains("--format <human|json>"));

    let bytes = epub();
    let fixture = Fixture::new(&bytes);
    let output = fixture.run(&["--format", "json"]);
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["sha256"], format!("{:x}", Sha256::digest(&bytes)));
    assert!(report["samples"][0]["render_chapter"].as_u64().is_some());
}

#[test]
fn adr0011_i3_shared_profile() {
    use megillah::{ProfileOptions, profile_epub_file};

    let fixture = Fixture::new(&epub());
    let input = fixture.0.join("Example book.epub");
    for runs in [1, 100] {
        let options = ProfileOptions {
            runs,
            ..ProfileOptions::default()
        };
        let api = serde_json::to_value(profile_epub_file(&input, &options).unwrap()).unwrap();
        let output = fixture.run(&["--format", "json", "--runs", &runs.to_string()]);
        assert!(output.status.success());
        let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
        for key in ["schema_version", "sha256", "input_bytes", "spine_index"] {
            assert_eq!(api[key], cli[key], "{key}");
        }
        assert_eq!(api["samples"].as_array().unwrap().len(), runs);
        for (api, cli) in api["samples"]
            .as_array()
            .unwrap()
            .iter()
            .zip(cli["samples"].as_array().unwrap())
        {
            assert_eq!(
                api.as_object().unwrap().keys().collect::<Vec<_>>(),
                cli.as_object().unwrap().keys().collect::<Vec<_>>()
            );
        }
    }
    let options = ProfileOptions {
        limits: Limits {
            input_bytes: 1,
            ..Limits::default()
        },
        ..ProfileOptions::default()
    };
    let error = profile_epub_file(&input, &options).unwrap_err();
    assert_eq!(error.input(), input);
    assert!(error.to_string().contains("size limit"));
    for runs in [0, 101] {
        let options = ProfileOptions {
            runs,
            ..ProfileOptions::default()
        };
        assert!(profile_epub_file(&input, &options).is_err());
    }
}
