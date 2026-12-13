#![cfg(unix)]

use megillah::{Store, ValidationOptions, validate_epub, validate_epub_for_stores};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "megillah-validation-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("could not create test directory: {error}"),
            }
        }
    }

    fn input(&self) -> PathBuf {
        self.0.join("book with spaces.epub")
    }

    fn checker(&self) -> PathBuf {
        self.0.join("fake-epubcheck")
    }

    fn options(&self) -> ValidationOptions {
        ValidationOptions {
            epubcheck: Some(self.checker()),
        }
    }

    fn script(&self, body: &str) {
        let path = self.checker();
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn output(&self, body: &str, status: i32) {
        self.script(&format!(
            "{CHECKER_ARGUMENTS}\nif test -n \"${{EXPECTED_INPUT-}}\"; then test \"$5\" = \"$EXPECTED_INPUT\" || exit 76; fi\ncat <<'MEGILLAH_REPORT'\n{body}\nMEGILLAH_REPORT\nexit {status}"
        ));
    }

    fn cli(&self, additional: &[&str]) -> Output {
        let mut command = validation_command(&self.input());
        command
            .args(["--epubcheck", self.checker().to_str().unwrap()])
            .args(additional);
        if !additional.contains(&"--store") {
            command.env(
                "EXPECTED_INPUT",
                self.input().canonicalize().unwrap_or_else(|_| self.input()),
            );
        }
        command.output().unwrap()
    }

    fn report(&self, body: &Value, status: i32) {
        self.output(&body.to_string(), status);
    }
}

const CHECKER_ARGUMENTS: &str = "test \"$#\" = 5 && test \"$1\" = --failonwarnings && test \"$2\" = --usage && test \"$3\" = --json && test \"$4\" = - || exit 75";

fn validation_command(input: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_megillah"));
    command.arg("validate").arg(input);
    command
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn report(version: &str, errors: u32, warnings: u32, messages: Vec<Value>) -> Value {
    json!({
        "checker": {"checkerVersion": version, "nFatal": 0, "nError": errors, "nWarning": warnings, "nUsage": 0},
        "messages": messages
    })
}

fn diagnostic(code: &str, severity: &str, message: &str, path: &str, line: i32) -> Value {
    json!({
        "ID": code,
        "severity": severity,
        "message": message,
        "locations": [{"path": path, "line": line, "column": -1}],
        "additionalLocations": 1
    })
}

fn assert_status(output: &Output, status: i32) {
    assert_eq!(
        output.status.code(),
        Some(status),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn adr0009_i1_strict_severities() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"fixture").unwrap();
    fixture.report(&report("5.3.0", 0, 0, vec![]), 0);
    assert_status(&fixture.cli(&["--format", "json"]), 0);

    fixture.report(
        &report(
            "5.3.0",
            0,
            1,
            vec![diagnostic("RSC-007w", "WARNING", "Missing file", "a", 1)],
        ),
        1,
    );
    assert_status(&fixture.cli(&[]), 1);
    assert_status(&fixture.cli(&["--fail-on-warnings"]), 1);

    let mut notices = report(
        "5.3.0",
        0,
        0,
        vec![
            diagnostic("ACC-009", "USAGE", "Add accessibility metadata", "a", 1),
            diagnostic("INF-001", "INFO", "Check under review", "a", 2),
            diagnostic("ACC-006", "SUPPRESSED", "Suppressed by checker", "a", 3),
        ],
    );
    notices["checker"]["nUsage"] = json!(1);
    fixture.report(&notices, 0);
    let output = fixture.cli(&["--format", "json"]);
    assert_status(&output, 0);
    let output: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        output["counts"],
        json!({"error": 0, "warning": 0, "notice": 1, "info": 1})
    );
    assert_eq!(output["diagnostics"][0]["severity"], "notice");
    assert_eq!(output["diagnostics"][0]["source_severity"], "USAGE");
    assert_eq!(output["diagnostics"][1]["severity"], "info");

    fixture.report(
        &report(
            "5.3.0",
            1,
            0,
            vec![diagnostic("RSC-005", "ERROR", "Parse error", "a", -1)],
        ),
        1,
    );
    let output = fixture.cli(&[]);
    assert_status(&output, 1);
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("error[EPUBCheck RSC-005]")
    );
}

#[test]
fn adr0004_i2_operational_errors() {
    let fixture = Fixture::new();
    let missing = fixture.cli(&["--format", "json"]);
    assert_status(&missing, 2);
    assert!(missing.stdout.is_empty());
    assert!(
        String::from_utf8(missing.stderr)
            .unwrap()
            .contains("M01100")
    );

    fs::write(fixture.input(), b"fixture").unwrap();
    let missing_checker = fixture.cli(&[]);
    assert_status(&missing_checker, 2);
    assert!(
        String::from_utf8(missing_checker.stderr)
            .unwrap()
            .contains("M10100")
    );

    for (body, status, code) in [
        ("", 0, "M10104"),
        ("not JSON", 0, "M10105"),
        (r#"{"checker": {}}"#, 0, "M10106"),
        (r#"{"checker": "bad","#, 0, "M10105"),
        (
            r#"{"checker": {"checkerVersion": "5.3.0", "nFatal": 0, "nError": 1, "nWarning": 0, "nUsage": 0}, "messages": [{"ID":"RSC-005","severity":"ERROR","message":"Parse error","locations":[],"additionalLocations":0}]}"#,
            0,
            "M10107",
        ),
        ("", 7, "M10103"),
    ] {
        fixture.output(body, status);
        let output = fixture.cli(&["--format", "json"]);
        assert_status(&output, 2);
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8(output.stderr).unwrap().contains(code));
    }
}

#[test]
fn adr0004_i3_cli_matches_library() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"original").unwrap();
    fixture.report(
        &report(
            "5.3.0",
            1,
            0,
            vec![diagnostic(
                "OPF-014",
                "ERROR",
                "Missing property",
                "EPUB/main.xhtml",
                -1,
            )],
        ),
        1,
    );

    let library = validate_epub(&fixture.input(), &fixture.options()).unwrap();
    assert!(!library.passes(false));
    let cli = fixture.cli(&["--format", "json"]);
    assert_status(&cli, 1);
    assert!(cli.stderr.is_empty());
    let json = serde_json::from_slice::<Value>(&cli.stdout).unwrap();
    assert_eq!(json, serde_json::to_value(library).unwrap());
    assert_eq!(json["schema_version"], 2);
    assert_eq!(json["diagnostics"][0]["code"], "M09100");
    assert_eq!(json["diagnostics"][0]["locations"][0]["line"], Value::Null);
    assert_eq!(
        json["diagnostics"][0]["locations"][0]["column"],
        Value::Null
    );
    assert_eq!(fs::read(fixture.input()).unwrap(), b"original");
    let text = fixture.cli(&[]);
    assert_status(&text, 1);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("error[M09100]"));
    assert!(text.contains("OPF-014"));
}

#[test]
fn adr0004_i4_codes_identify_causes() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"fixture").unwrap();
    let messages = vec![
        diagnostic("OPF-014", "ERROR", "プロパティを宣言してください", "b", 1),
        diagnostic("OPF-014", "ERROR", "Declare the property", "a", -1),
        diagnostic("RSC-007", "ERROR", "Missing file", "a", 2),
        diagnostic("RSC-007w", "WARNING", "Missing file", "a", 3),
        diagnostic("RSC-005", "ERROR", "Generic parse error", "a", 4),
        diagnostic("RSC-004", "INFO", "Encrypted resource", "a", 0),
    ];
    fixture.report(&report("5.3.0", 4, 1, messages.clone()), 1);
    let cli = fixture.cli(&["--format", "json"]);
    assert_status(&cli, 1);
    let json = serde_json::from_slice::<Value>(&cli.stdout).unwrap();
    let diagnostics = json["diagnostics"].as_array().unwrap();
    let codes: Vec<_> = diagnostics
        .iter()
        .map(|entry| entry["code"].as_str())
        .collect();
    assert_eq!(
        codes,
        [
            None,
            Some("M09102"),
            Some("M09102"),
            None,
            Some("M09100"),
            Some("M09100")
        ]
    );
    assert_eq!(diagnostics[0]["severity"], "info");
    assert_eq!(diagnostics[0]["locations"][0]["line"], 0);
    assert_eq!(diagnostics[3]["source_code"], "RSC-005");
    assert_eq!(diagnostics[3]["source_message"], "Generic parse error");
    assert_eq!(diagnostics[3]["severity"], "error");
    assert_eq!(diagnostics[3]["locations"][0]["line"], 4);
    assert_eq!(diagnostics[3]["additional_locations"], 1);
    fixture.report(&report("5.3.1", 4, 1, messages), 1);
    let cli = fixture.cli(&["--format", "json"]);
    let json = serde_json::from_slice::<Value>(&cli.stdout).unwrap();
    assert!(
        json["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["code"].is_null())
    );
}

#[test]
#[ignore = "requires EPUBCheck 5.3.0 and real EPUB fixtures"]
fn adr0004_a1_epubcheck_5_3_0() {
    let valid = PathBuf::from(std::env::var_os("MEGILLAH_VALID_EPUB").unwrap());
    let invalid = PathBuf::from(std::env::var_os("MEGILLAH_INVALID_EPUB").unwrap());
    for (path, expected) in [(&valid, 0), (&invalid, 1)] {
        let result = validate_epub(path, &ValidationOptions::default()).unwrap();
        assert_eq!(result.checker_version, "5.3.0");
        assert_eq!(result.passes(false), expected == 0);
        let cli = Command::new(env!("CARGO_BIN_EXE_megillah"))
            .args(["validate", "--format", "json"])
            .arg(Path::new(path))
            .output()
            .unwrap();
        assert_status(&cli, expected);
        assert_eq!(
            serde_json::from_slice::<Value>(&cli.stdout).unwrap(),
            serde_json::to_value(&result).unwrap()
        );
        if expected == 1 {
            assert!(result.diagnostics.iter().any(|entry| {
                entry.source_code == "OPF-014"
                    && entry.code.is_some_and(|code| code.as_str() == "M09100")
                    && entry
                        .locations
                        .iter()
                        .any(|location| location.path.as_deref() == Some("EPUB/main.xhtml"))
            }));
        }
    }
}

#[test]
fn adr0004_a2_headless_cli_emits_json() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"fixture").unwrap();
    fixture.report(&report("5.3.0", 0, 0, vec![]), 0);
    let output = fixture.cli(&["--format", "json"]);
    assert_status(&output, 0);
    assert!(output.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["checker_version"],
        "5.3.0"
    );
}

#[test]
fn adr0005_i1_human_is_default_and_text_is_alias() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"fixture").unwrap();

    for (errors, messages) in [
        (0, vec![]),
        (
            1,
            vec![diagnostic(
                "OPF-014",
                "ERROR",
                "Missing property",
                "a.xhtml",
                1,
            )],
        ),
    ] {
        fixture.report(&report("5.3.0", errors, 0, messages), errors as i32);
        let default = fixture.cli(&[]);
        assert_status(&default, errors as i32);
        assert!(default.stderr.is_empty());
        assert!(!default.stdout.is_empty());

        for format in ["human", "text"] {
            let output = fixture.cli(&["--format", format]);
            assert_status(&output, errors as i32);
            assert_eq!(output.stdout, default.stdout, "{format}");
            assert_eq!(output.stderr, default.stderr, "{format}");
        }
    }
}

#[test]
fn adr0005_i2_json_and_invalid_formats() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"fixture").unwrap();
    fixture.report(
        &report(
            "5.3.0",
            1,
            0,
            vec![diagnostic(
                "OPF-014",
                "ERROR",
                "Missing property",
                "a.xhtml",
                1,
            )],
        ),
        1,
    );

    let default = fixture.cli(&[]);
    let json = fixture.cli(&["--format", "json"]);
    assert_status(&default, 1);
    assert_status(&json, 1);
    assert!(json.stderr.is_empty());
    let json = serde_json::from_slice::<Value>(&json.stdout).unwrap();
    assert_eq!(json["schema_version"], 2);
    assert_eq!(json["diagnostics"][0]["code"], "M09100");

    for args in [&["--format"][..], &["--format", ""], &["--format", "yaml"]] {
        let output = fixture.cli(args);
        assert_status(&output, 2);
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("--format expects human, text, or json"));
        assert!(stderr.contains("Usage: megillah validate <EPUB> [OPTIONS]"));
    }
}

#[test]
fn adr0005_a1_help_describes_human_default() {
    let output = Command::new(env!("CARGO_BIN_EXE_megillah"))
        .args(["validate", "--help"])
        .output()
        .unwrap();
    assert_status(&output, 0);
    assert!(output.stderr.is_empty());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("--format <human|text|json>"));
    assert!(help.contains("[default: human]"));
    assert!(help.contains("text is an alias for human."));
}

#[test]
fn adr0009_i3_store_selection() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"fixture").unwrap();
    for (args, message) in [
        (&["--store"][..], "--store expects"),
        (&["--store", "other"][..], "--store expects"),
        (
            &["--store", "kindle", "--store", "kindle"][..],
            "store must be specified only once",
        ),
    ] {
        let output = fixture.cli(args);
        assert_status(&output, 2);
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8(output.stderr).unwrap().contains(message));
    }

    let output = Command::new(env!("CARGO_BIN_EXE_megillah"))
        .args(["validate", "--help"])
        .output()
        .unwrap();
    assert_status(&output, 0);
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("--fail-on-warnings         Fail on EPUBCheck warnings [default]"));
    assert!(help.contains("--store <STORE>            Check kindle, apple-books, kobo, or google-play-books. Repeatable."));
}

#[test]
fn adr0009_i2_incomplete_validation() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"fixture").unwrap();
    let uncounted_warning = vec![diagnostic("OPF-085", "WARNING", "Invalid UUID", "a", 1)];
    fixture.report(&report("5.3.0", 0, 0, uncounted_warning), 0);
    let output = fixture.cli(&["--format", "json"]);
    assert_status(&output, 2);
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("M10108"));
}

#[test]
fn adr0009_i5_diagnostic_locations() {
    let fixture = Fixture::new();
    write_epub(&fixture.input(), PACKAGE);
    let message = "Referenced resource EPUB/missing.xhtml could not be found";
    let diagnostics = vec![json!({
        "ID": "RSC-007",
        "severity": "ERROR",
        "message": message,
        "locations": [
            {"path": "EPUB/main.xhtml", "line": 8, "column": 35},
            {"path": "EPUB/nav.xhtml", "line": -1, "column": -1}
        ],
        "additionalLocations": 0
    })];
    fixture.report(&report("5.3.0", 1, 0, diagnostics), 1);
    let output = fixture.cli(&["--format", "json"]);
    assert_status(&output, 1);
    let output: Value = serde_json::from_slice(&output.stdout).unwrap();
    let location = &output["diagnostics"][0]["locations"];
    assert_eq!(
        location,
        &json!([
            {"path": "EPUB/main.xhtml", "line": 8, "column": 35},
            {"path": "EPUB/nav.xhtml", "line": null, "column": null}
        ])
    );
    let output = fixture.cli(&[]);
    assert_status(&output, 1);
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains("EPUB/main.xhtml:8:35: error[M09102]"));
    assert!(output.contains("  Also at EPUB/nav.xhtml\n"));
    assert!(!output.contains("EPUB/nav.xhtml:-1"));

    let raw_report = report(
        "5.3.0",
        1,
        0,
        vec![diagnostic(
            "RSC-007",
            "ERROR",
            message,
            "$5/EPUB/main.xhtml",
            8,
        )],
    );
    fixture.script(&format!(
        "{CHECKER_ARGUMENTS}\ncat <<MEGILLAH_REPORT\n{raw_report}\nMEGILLAH_REPORT\nexit 1"
    ));
    let output = fixture.cli(&["--format", "json", "--store", "kobo"]);
    assert_status(&output, 1);
    let output: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        output["epubcheck"]["diagnostics"][0]["locations"][0]["path"],
        "EPUB/main.xhtml"
    );
    assert_eq!(output["stores"][0]["automatic_status"], "passed");
}

#[test]
fn adr0009_i6_diagnostic_remedies() {
    let fixture = Fixture::new();
    fs::write(fixture.input(), b"fixture").unwrap();
    let diagnostics = vec![
        diagnostic(
            "RSC-007",
            "ERROR",
            "Referenced resource EPUB/missing.xhtml could not be found",
            "EPUB/main.xhtml",
            8,
        ),
        diagnostic(
            "TEST-UNKNOWN",
            "ERROR",
            "Unknown fault",
            "EPUB/nav.xhtml",
            -1,
        ),
    ];
    fixture.report(&report("5.3.0", 2, 0, diagnostics), 1);
    let output = fixture.cli(&["--format", "json"]);
    assert_status(&output, 1);
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["diagnostics"][1]["source_message"], "Unknown fault");
    assert_eq!(json["diagnostics"][1]["source_code"], "TEST-UNKNOWN");
    let output = fixture.cli(&[]);
    assert_status(&output, 1);
    let output = String::from_utf8(output.stdout).unwrap();
    for diagnostic in json["diagnostics"].as_array().unwrap() {
        let message = diagnostic["message"].as_str().unwrap();
        let remedy = diagnostic["remedy"].as_str().unwrap();
        assert!(message.contains(diagnostic["locations"][0]["path"].as_str().unwrap()));
        assert!(output.contains(message));
        assert!(!remedy.is_empty());
        assert!(output.contains(&format!("Suggested fix: {remedy}")));
    }
}

const PACKAGE: &str = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:identifier id="id">urn:uuid:ef7c21a9-ba3f-4a6d-af98-ba580fcc738d</dc:identifier>
  <dc:title>Book</dc:title><dc:language>ja</dc:language>
  <meta property="dcterms:modified">2026-12-13T00:00:00Z</meta>
</metadata><manifest>
  <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
  <item id="chapter" href="main.xhtml" media-type="application/xhtml+xml" properties="mathml"/>
  <item id="cover" href="cover.png" media-type="image/png" properties="cover-image"/>
</manifest><spine><itemref idref="chapter"/></spine></package>"#;

fn write_epub(path: &Path, package: &str) {
    let mut image_data = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut image_data, 2, 2);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[0; 12]).unwrap();
    }
    let entries: [(&str, &[u8]); 6] = [
        ("mimetype", b"application/epub+zip"),
        (
            "META-INF/container.xml",
            br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="EPUB/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        ("EPUB/book.opf", package.as_bytes()),
        ("EPUB/cover.png", &image_data),
        (
            "EPUB/nav.xhtml",
            br#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" lang="ja"><head><title>Contents</title></head><body><nav epub:type="toc"><h1>Contents</h1><ol><li><a href="main.xhtml">Chapter</a></li></ol></nav></body></html>"#,
        ),
        (
            "EPUB/main.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml" lang="ja"><head><title>Chapter</title></head>
<body><p>数式 <math xmlns="http://www.w3.org/1998/Math/MathML"><mfrac><mn>1</mn><mn>2</mn></mfrac></math></p></body></html>"#.as_bytes(),
        ),
    ];
    let mut archive = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in entries {
        archive.start_file(name, options).unwrap();
        archive.write_all(data).unwrap();
    }
    archive.finish().unwrap();
}

const STORES: [Store; 4] = [
    Store::Kindle,
    Store::AppleBooks,
    Store::Kobo,
    Store::GooglePlayBooks,
];

fn with_store_args(command: &mut Command) -> &mut Command {
    for store in STORES {
        command.args(["--store", store.as_str()]);
    }
    command
}

#[test]
fn adr0009_i4_report_provenance() {
    let fixture = Fixture::new();
    write_epub(&fixture.input(), PACKAGE);
    let input_bytes = fs::read(fixture.input()).unwrap();
    let checker_input_file = fixture.0.join("checker-input");
    let report = report("5.3.0", 0, 0, vec![]);
    fixture.script(&format!(
        r#"{CHECKER_ARGUMENTS}
fixture_dir=$(dirname "$0")
test "$(basename "$5")" = 'book with spaces.epub' || exit 77
cmp -s "$5" "$fixture_dir/book with spaces.epub" || exit 78
printf '%s' "$5" > "$fixture_dir/checker-input" || exit 79
cat <<'MEGILLAH_REPORT'
{report}
MEGILLAH_REPORT"#
    ));
    let report = validate_epub_for_stores(&fixture.input(), &fixture.options(), &STORES).unwrap();
    let generated = fs::read_to_string(checker_input_file).unwrap();
    assert!(
        !Path::new(&generated).exists(),
        "validation snapshot must be cleaned up"
    );
    assert_eq!(fs::read(fixture.input()).unwrap(), input_bytes);
    let report = serde_json::to_value(report).unwrap();
    assert_eq!(report["schema_version"], 2);
    assert_eq!(
        report["sha256"],
        format!("{:x}", Sha256::digest(&input_bytes))
    );
    assert_eq!(report["epubcheck"]["schema_version"], 2);
    assert_eq!(
        report["stores"]
            .as_array()
            .unwrap()
            .iter()
            .map(|store| store["store"].as_str().unwrap())
            .collect::<Vec<_>>(),
        STORES.map(|store| store.as_str())
    );
    for store in report["stores"].as_array().unwrap() {
        assert_eq!(store["profile_version"], 1);
        assert!(!store["checked_rules"].as_array().unwrap().is_empty());
        assert!(!store["preview"]["instruction"].as_str().unwrap().is_empty());
        assert!(
            store["preview"]["reference_url"]
                .as_str()
                .unwrap()
                .starts_with("https://")
        );
    }
}

#[test]
#[ignore = "requires a real EPUBCheck executable"]
fn adr0009_a1_epubcheck_warning() {
    let fixture = Fixture::new();
    let clean = fixture.0.join("clean.epub");
    let warning = fixture.0.join("warning.epub");
    write_epub(&clean, PACKAGE);
    let warning_package = PACKAGE.replace(
        "urn:uuid:ef7c21a9-ba3f-4a6d-af98-ba580fcc738d",
        "urn:uuid:invalid-uuid",
    );
    write_epub(&warning, &warning_package);

    for (path, status, warnings) in [(clean, 0, 0), (warning, 1, 1)] {
        let output = validation_command(&path)
            .args(["--format", "json"])
            .output()
            .unwrap();
        assert_status(&output, status);
        let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
        let report = validate_epub(&path, &ValidationOptions::default()).unwrap();
        assert_eq!(actual, serde_json::to_value(report).unwrap());
        assert_eq!(actual["counts"]["error"], 0);
        assert_eq!(actual["counts"]["warning"], warnings);
        if warnings == 1 {
            assert!(
                actual["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| {
                        entry["source_code"] == "OPF-085" && entry["severity"] == "warning"
                    })
            );
        }
    }
}

#[test]
#[ignore = "requires a real EPUBCheck executable"]
fn adr0009_a2_cli_matches_store_api() {
    let fixture = Fixture::new();
    let input = fixture.input();
    write_epub(&input, PACKAGE);
    let options = ValidationOptions::default();
    let report = validate_epub_for_stores(&input, &options, &STORES).unwrap();
    assert!(report.epubcheck.passes_strict(), "{:#?}", report.epubcheck);
    assert!(!report.passes_strict());

    let output = with_store_args(&mut validation_command(&input))
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert_status(&output, 1);
    assert!(output.stderr.is_empty());
    let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual, serde_json::to_value(&report).unwrap());
    assert_eq!(actual["stores"][0]["automatic_status"], "passed");
    assert_eq!(actual["stores"][1]["automatic_status"], "passed");
    assert_eq!(actual["stores"][2]["automatic_status"], "passed");
    assert_eq!(actual["stores"][3]["automatic_status"], "failed");
    assert_eq!(
        actual["stores"][3]["diagnostics"][0]["rule"],
        "google-play-books.mathml"
    );

    let output = with_store_args(&mut validation_command(&input))
        .output()
        .unwrap();
    assert_status(&output, 1);
    let human = String::from_utf8(output.stdout).unwrap();
    assert!(human.contains("google-play-books (profile 1): failed"));
    for store in &report.stores {
        assert!(human.contains(store.preview.reference_url));
    }
}
