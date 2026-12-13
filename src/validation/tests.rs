use super::*;
use serde_json::{Value, json};

fn checker_report(fatal: u64, error: u64, warning: u64, messages: Vec<Value>) -> CheckerReport {
    let value = json!({
        "checker": {
            "checkerVersion": "5.3.0",
            "nFatal": fatal,
            "nError": error,
            "nWarning": warning,
            "nUsage": 0
        },
        "messages": messages,
    });
    parse_report(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn diagnostic(id: &str, severity: &str, message: &str, locations: Vec<Value>) -> Value {
    json!({
        "ID": id,
        "severity": severity,
        "message": message,
        "locations": locations,
        "additionalLocations": 1,
    })
}

fn checked_report(report: CheckerReport, status: i32) -> ValidationReport {
    verify_status(&report, status).unwrap();
    let input = Path::new("/work/原稿.epub");
    normalize(report, input, input)
}

#[test]
fn adr0009_i1_strict_severities() {
    let warning = checked_report(
        checker_report(
            0,
            0,
            1,
            vec![diagnostic("OPF-085", "WARNING", "Invalid UUID", vec![])],
        ),
        1,
    );
    assert_eq!(warning.schema_version, 2);
    assert!(warning.passes(false));
    assert!(!warning.passes_strict());

    let error = checked_report(
        checker_report(
            1,
            0,
            0,
            vec![diagnostic("RSC-002", "FATAL", "No container", vec![])],
        ),
        1,
    );
    assert!(!error.passes(false));
    assert_eq!(error.diagnostics[0].severity, DiagnosticSeverity::Error);
    assert_eq!(error.diagnostics[0].source_severity, "FATAL");

    let advisory = checked_report(
        checker_report(
            0,
            0,
            0,
            vec![
                diagnostic("ACC-009", "USAGE", "Supply alternative text", vec![]),
                diagnostic("INF-001", "INFO", "Custom rule detail", vec![]),
                diagnostic("OPF-001", "SUPPRESSED", "Excluded", vec![]),
            ],
        ),
        0,
    );
    assert_eq!(
        serde_json::to_value(&advisory.counts).unwrap(),
        json!({"error": 0, "warning": 0, "notice": 1, "info": 1})
    );
    assert!(advisory.passes_strict());
    assert_eq!(advisory.diagnostics.len(), 2);
    assert!(
        advisory
            .diagnostics
            .iter()
            .any(|item| item.severity == DiagnosticSeverity::Notice)
    );
}

#[test]
fn adr0009_i2_incomplete_validation() {
    let warning = diagnostic("OPF-085", "WARNING", "Invalid UUID", vec![]);
    let report = checker_report(0, 0, 0, vec![warning.clone()]);
    let error = verify_status(&report, 0).unwrap_err();
    assert_eq!(error.code().as_str(), "M10108");

    let report = checker_report(0, 0, 2, vec![]);
    let error = verify_status(&report, 1).unwrap_err();
    assert_eq!(error.code().as_str(), "M10108");

    // The summary may count more occurrences than there are grouped diagnostic records.
    let report = checker_report(0, 0, 7, vec![warning]);
    assert!(verify_status(&report, 1).is_ok());
    assert_eq!(
        verify_status(&report, 0).unwrap_err().code().as_str(),
        "M10107"
    );

    let unknown = json!({
        "checker": {
            "checkerVersion": "5.3.0",
            "nFatal": 0, "nError": 0, "nWarning": 0, "nUsage": 0
        },
        "messages": [diagnostic("UNSUPPORTED", "NEW", "Unknown result", vec![])],
    });
    let error = parse_report(&serde_json::to_vec(&unknown).unwrap())
        .err()
        .unwrap();
    assert_eq!(error.code().as_str(), "M10106");
}

#[test]
fn adr0009_i5_diagnostic_locations() {
    let report = checker_report(
        0,
        1,
        0,
        vec![diagnostic(
            "RSC-012",
            "ERROR",
            "Fragment #読者 not found",
            vec![
                json!({"path": "/tmp/staging/原稿.epub/EPUB/本文.xhtml", "line": 7, "column": 23}),
                json!({"path": "/tmp/staging/EPUB/注.xhtml", "line": -1, "column": -1}),
                json!({"path": "/tmp/staging/%E5%8E%9F%E7%A8%BF.epub", "line": -1, "column": -1}),
            ],
        )],
    );
    let normalized = normalize(
        report,
        Path::new("/tmp/staging/原稿.epub"),
        Path::new("/work/Books/原稿.epub"),
    );
    let item = &normalized.diagnostics[0];
    assert_eq!(item.locations[0].path.as_deref(), Some("EPUB/本文.xhtml"));
    assert_eq!(item.locations[0].line, Some(7));
    assert_eq!(item.locations[0].column, Some(23));
    assert_eq!(item.locations[1].path.as_deref(), Some("EPUB/注.xhtml"));
    assert_eq!(item.locations[1].line, None);
    assert_eq!(item.locations[1].column, None);
    assert_eq!(item.locations[2].path.as_deref(), Some("原稿.epub"));
    assert_eq!(item.additional_locations, 1);
}

#[test]
fn adr0009_i6_diagnostic_remedies() {
    let report = checker_report(
        0,
        2,
        0,
        vec![
            diagnostic(
                "RSC-012",
                "ERROR",
                "Fragment not found",
                vec![json!({
                    "path": "EPUB/本文.xhtml",
                    "line": 2,
                    "column": 42,
                    "context": "https://e7c696e8-525a-4fe5-8111-73e2e2c73360.epubcheck.w3c.org/EPUB/note.xhtml#absent"
                })],
            ),
            diagnostic(
                "RSC-005",
                "ERROR",
                "Unknown parse error",
                vec![json!({"path": "EPUB/注.xhtml", "line": -1, "column": -1})],
            ),
        ],
    );
    let report = checked_report(report, 1);
    let known = report
        .diagnostics
        .iter()
        .find(|item| item.source_code == "RSC-012")
        .unwrap();
    assert!(known.message.contains("Fragment not found"));
    assert!(known.message.contains("EPUB/note.xhtml#absent"));
    assert!(!known.message.contains("epubcheck.w3c.org"));
    assert!(known.message.contains("EPUB/本文.xhtml"));
    assert_eq!(known.source_message, "Fragment not found");
    assert_eq!(
        known.remedy,
        Some("Add the fragment ID to the target document or correct the reference")
    );
    let unknown = report
        .diagnostics
        .iter()
        .find(|item| item.source_code == "RSC-005")
        .unwrap();
    assert!(unknown.message.contains("Unknown parse error"));
    assert!(unknown.message.contains("EPUB/注.xhtml"));
    assert_eq!(unknown.source_message, "Unknown parse error");
    assert!(unknown.remedy.unwrap().contains("EPUBCheck"));
}
