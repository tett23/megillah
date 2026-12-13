mod fuzz_support;

use fuzz_support::{MAX_INPUT_BYTES, open_epub, render_epub_chapter, short_mutations};

const ARCHIVE_SEED: &[u8] = include_bytes!("../fuzz/seeds/open_epub/minimal.epub");
const CHAPTER_SEED: &[u8] = include_bytes!("../fuzz/seeds/render_epub_chapter/chapter");

#[test]
fn adr0007_i1_short_mutations_are_reproducible() {
    for seed in [ARCHIVE_SEED, CHAPTER_SEED] {
        let first: Vec<_> = short_mutations(seed).collect();
        assert!(first.len() <= 32);
        assert!(first.iter().all(|input| input.len() <= MAX_INPUT_BYTES));
        assert!(first.iter().any(|input| input == seed));
        assert!(first.iter().any(|input| input != seed));
        assert_eq!(first, short_mutations(seed).collect::<Vec<_>>());
    }

    for input in short_mutations(ARCHIVE_SEED) {
        let _ = open_epub(&input);
    }
    for input in short_mutations(CHAPTER_SEED) {
        let _ = render_epub_chapter(&input);
    }
}

#[test]
fn adr0007_i2_targets_accept_seeds_and_rejected_inputs() {
    let book = open_epub(ARCHIVE_SEED).unwrap().unwrap();
    assert_eq!(book.chapter_count(), 1);
    assert!(open_epub(b"").unwrap().is_err());
    assert!(open_epub(&vec![0; MAX_INPUT_BYTES + 1]).is_none());

    let [horizontal, vertical] = render_epub_chapter(CHAPTER_SEED).unwrap().unwrap();
    for rendered in [horizontal, vertical] {
        assert!(rendered.body.contains("A chapter"));
        assert!(rendered.style.contains("color"));
    }
    assert!(render_epub_chapter(b"").unwrap().is_err());
    assert!(render_epub_chapter(&vec![0; MAX_INPUT_BYTES + 1]).is_none());
}

#[test]
fn adr0007_i3_nightly_triggers_and_job_results() {
    let workflow = include_str!("../.github/workflows/fuzz-nightly.yml");
    assert!(workflow.contains("cron: '17 18 * * *'"));
    assert!(workflow.contains("workflow_dispatch:"));
    assert!(!workflow.contains("pull_request:"));
    assert!(workflow.contains("contents: read"));
    assert!(workflow.contains("fail-fast: false"));
    assert!(workflow.contains("target: [open_epub, render_epub_chapter]"));
    assert!(workflow.contains("timeout-minutes:"));
    assert!(workflow.contains("sh fuzz/run.sh"));
    assert!(!workflow.contains("continue-on-error"));
    assert!(!workflow.contains("upload-artifact"));

    let runner = include_str!("../fuzz/run.sh");
    assert!(runner.contains("-print_final_stats=1"));
    assert!(runner.contains("-max_total_time=600"));
    assert!(runner.contains("-timeout=5"));
    assert!(runner.contains("-rss_limit_mb=2048"));
    assert!(runner.contains("exit \"$status\""));
}

#[cfg(unix)]
#[test]
fn adr0007_i3_runner_reports_failures_without_publishing_raw_logs() {
    let output = std::process::Command::new("sh")
        .args([
            "-c",
            r#"
            rustc() { printf 'fixture rustc\n'; }
            cargo() {
                if [ "$3" = "--version" ]; then
                    printf 'fixture cargo-fuzz\n'
                    return 0
                fi
                printf '#7 pulse\nERROR: libFuzzer: timeout\nraw input text\nstat::number_of_executed_units: 8\n' >&2
                return 9
            }
            . "$0"
            "#,
            "fuzz/run.sh",
            "open_epub",
            "-runs=32",
        ])
        .env("GITHUB_ACTIONS", "true")
        .env("MEGILLAH_FUZZ_SEED", "7007")
        .output()
        .expect("run fuzz wrapper");

    assert_eq!(output.status.code(), Some(9));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("result=failed runs=8 reason=timeout status=9"));
    assert!(!stdout.contains("Local failure log"));
    assert!(!stdout.contains("raw input text"));
    assert!(output.stderr.is_empty());
}
