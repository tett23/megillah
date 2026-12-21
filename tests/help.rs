use std::process::Command;

fn run_megillah(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_megillah"))
        .args(args)
        .output()
        .expect("run megillah binary")
}

#[test]
fn adr0016_i1_no_args_outputs_human_help_with_ai_hint() {
    let output = run_megillah(&[]);
    assert!(
        output.status.success(),
        "expected exit code 0, got {:?}, stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    assert!(stdout.contains("Usage:"), "missing Usage: in:\n{stdout}");
    assert!(
        stdout.contains("Subcommands:"),
        "missing Subcommands: in:\n{stdout}"
    );
    assert!(
        stdout.contains("open"),
        "missing open subcommand in:\n{stdout}"
    );
    assert!(
        stdout.contains("validate"),
        "missing validate subcommand in:\n{stdout}"
    );
    assert!(
        stdout.contains("help"),
        "missing help subcommand in:\n{stdout}"
    );
    assert!(
        stdout.contains("AI Help:"),
        "missing AI Help: section in:\n{stdout}"
    );
    assert!(
        stdout.contains("megillah help [<SUBCOMMAND>...] --ai"),
        "missing --ai hint in:\n{stdout}"
    );

    // --help and -h at root should also succeed with the same root help
    for flag in ["--help", "-h"] {
        let help_output = run_megillah(&[flag]);
        assert!(help_output.status.success(), "{flag} should exit 0");
        assert_eq!(
            String::from_utf8_lossy(&help_output.stdout),
            stdout,
            "{flag} stdout should match no-args stdout"
        );
    }

    // Unknown top-level command should fail without falling back to GUI
    let unknown = run_megillah(&["unknown-top-level-cmd"]);
    assert!(!unknown.status.success(), "unknown command should fail");
    assert!(
        !unknown.stderr.is_empty(),
        "unknown command should write to stderr"
    );
}

#[test]
fn adr0016_i2_open_without_desktop_fails_with_message() {
    let help = run_megillah(&["open", "--help"]);
    assert!(
        help.status.success(),
        "megillah open --help should exit 0, stderr: {}",
        String::from_utf8_lossy(&help.stderr)
    );
    let help_stdout = String::from_utf8(help.stdout).expect("utf-8 stdout");
    assert!(
        help_stdout.contains("Usage:\n  megillah open"),
        "unexpected open --help output:\n{help_stdout}"
    );

    #[cfg(not(all(target_os = "macos", feature = "desktop")))]
    {
        let output = run_megillah(&["open"]);
        assert!(
            !output.status.success(),
            "megillah open without desktop feature should fail"
        );
        let stderr = String::from_utf8(output.stderr).expect("utf-8 stderr");
        assert!(
            !stderr.trim().is_empty(),
            "megillah open without desktop feature should print an error to stderr"
        );
    }
}

#[test]
fn adr0016_i3_help_defaults_to_human_and_rejects_conflicting_flags() {
    let default_help = run_megillah(&["help"]);
    assert!(default_help.status.success());

    let human_help = run_megillah(&["help", "--human"]);
    assert!(human_help.status.success());

    assert_eq!(
        default_help.stdout, human_help.stdout,
        "`megillah help` and `megillah help --human` must produce identical stdout"
    );

    let sub_default = run_megillah(&["help", "validate"]);
    let sub_human = run_megillah(&["help", "validate", "--human"]);
    assert!(sub_default.status.success());
    assert!(sub_human.status.success());
    assert_eq!(sub_default.stdout, sub_human.stdout);

    let help_flag = run_megillah(&["help", "--help"]);
    assert!(help_flag.status.success());
    let help_flag_stdout = String::from_utf8(help_flag.stdout).expect("utf-8 stdout");
    assert!(
        help_flag_stdout.contains("Usage:\n  megillah help [<SUBCOMMAND>...] [--human | --ai]")
    );

    let conflict = run_megillah(&["help", "--human", "--ai"]);
    assert!(
        !conflict.status.success(),
        "conflicting --human and --ai must fail"
    );
    assert!(
        conflict.stdout.is_empty(),
        "conflict stdout should be empty"
    );
    assert!(
        !conflict.stderr.is_empty(),
        "conflict stderr should be non-empty"
    );
}

#[test]
fn adr0016_i4_help_ai_outputs_valid_json_for_root_and_subcommands() {
    let root_out = run_megillah(&["help", "--ai"]);
    assert!(
        root_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&root_out.stderr)
    );
    let root_json: serde_json::Value =
        serde_json::from_slice(&root_out.stdout).expect("valid JSON for root");
    assert_eq!(root_json["schema_version"], "1");
    assert_eq!(root_json["command"], "megillah");
    assert_eq!(root_json["path"], serde_json::json!(["megillah"]));
    assert!(root_json["about"].is_string());
    assert!(root_json["usage"].is_string());
    assert!(root_json["args"].is_array());
    assert!(root_json["options"].is_array());
    assert!(root_json["examples"].is_array());
    let subcommands = root_json["subcommands"]
        .as_array()
        .expect("subcommands array");
    let names: Vec<&str> = subcommands
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect();
    for expected in [
        "open",
        "validate",
        "profile",
        "profile-library",
        "export",
        "help",
    ] {
        assert!(
            names.contains(&expected),
            "root subcommands missing {expected}: {names:?}"
        );
    }

    for sub in [
        "open",
        "validate",
        "profile",
        "profile-library",
        "export",
        "help",
    ] {
        let out = run_megillah(&["help", sub, "--ai"]);
        assert!(
            out.status.success(),
            "help {sub} --ai failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let doc: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("valid JSON for subcommand");
        assert_eq!(doc["schema_version"], "1");
        assert_eq!(doc["command"], sub);
        assert_eq!(doc["path"], serde_json::json!(["megillah", sub]));
        assert!(doc["args"].is_array());
        assert!(doc["options"].is_array());
        assert!(doc["subcommands"].is_array());
        assert!(doc["examples"].is_array());
    }

    // Check validate details specifically
    let val_out = run_megillah(&["help", "--ai", "validate"]);
    assert!(val_out.status.success());
    let val_doc: serde_json::Value =
        serde_json::from_slice(&val_out.stdout).expect("valid JSON for validate");
    assert!(
        !val_doc["args"].as_array().unwrap().is_empty(),
        "validate should have args"
    );
    assert!(
        !val_doc["options"].as_array().unwrap().is_empty(),
        "validate should have options"
    );
    assert!(
        !val_doc["examples"].as_array().unwrap().is_empty(),
        "validate should have examples"
    );
}

#[test]
fn adr0016_i5_help_unknown_subcommand_fails_with_nonzero_exit() {
    for args in [
        &["help", "unknown-cmd"][..],
        &["help", "unknown-cmd", "--ai"][..],
        &["help", "validate", "extra", "--ai"][..],
        &["help", "validate", "extra"][..],
    ] {
        let out = run_megillah(args);
        assert!(
            !out.status.success(),
            "expected failure for {args:?}, got {:?}",
            out.status
        );
        assert!(
            out.stdout.is_empty(),
            "expected empty stdout for {args:?}, got: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            !out.stderr.is_empty(),
            "expected non-empty stderr for {args:?}"
        );
    }
}
