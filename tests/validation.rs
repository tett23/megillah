#![cfg(unix)]

use megillah::{ValidationOptions, validate_epub};
use serde_json::{Value, json};
use std::fs;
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
            "test \"$#\" = 3 && test \"$1\" = --json && test \"$2\" = - && test \"$3\" = \"$EXPECTED_INPUT\" || exit 75\ncat <<'MEGILLAH_REPORT'\n{body}\nMEGILLAH_REPORT\nexit {status}"
        ));
    }

    fn cli(&self, additional: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_megillah"))
            .arg("validate")
            .arg(self.input())
            .args(["--epubcheck", self.checker().to_str().unwrap()])
            .args(additional)
            .env(
                "EXPECTED_INPUT",
                self.input().canonicalize().unwrap_or_else(|_| self.input()),
            )
            .output()
            .unwrap()
    }

    fn report(&self, body: &Value, status: i32) {
        self.output(&body.to_string(), status);
    }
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
fn adr0004_i1_validation_statuses() {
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
        0,
    );
    assert_status(&fixture.cli(&[]), 0);
    assert_status(&fixture.cli(&["--fail-on-warnings"]), 1);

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
            r#"{"checker": {"checkerVersion": "5.3.0", "nFatal": 0, "nError": 1, "nWarning": 0, "nUsage": 0}, "messages": []}"#,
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
    fixture.script("test \"$#\" = 3 && test \"$1\" = --json && test \"$2\" = - || exit 75\ntest \"$(basename \"$3\")\" = 'book with spaces.epub' || exit 76\ncat <<'MEGILLAH_REPORT'\n{\"checker\":{\"checkerVersion\":\"5.3.0\",\"nFatal\":0,\"nError\":1,\"nWarning\":0,\"nUsage\":0},\"messages\":[{\"ID\":\"OPF-014\",\"severity\":\"ERROR\",\"message\":\"Missing property\",\"locations\":[{\"path\":\"EPUB/main.xhtml\",\"line\":-1,\"column\":-1}],\"additionalLocations\":0}]}\nMEGILLAH_REPORT\nexit 1");

    let library = validate_epub(&fixture.input(), &fixture.options()).unwrap();
    assert!(!library.passes(false));
    let cli = fixture.cli(&["--format", "json"]);
    assert_status(&cli, 1);
    assert!(cli.stderr.is_empty());
    let json = serde_json::from_slice::<Value>(&cli.stdout).unwrap();
    assert_eq!(json, serde_json::to_value(library).unwrap());
    assert_eq!(json["schema_version"], 1);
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
    assert_eq!(diagnostics[3]["message"], "Generic parse error");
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
    assert_eq!(json["schema_version"], 1);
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
