use super::*;

#[test]
fn adr0003_i3_failed_export() {
    fn args(extra: &[&str]) -> Vec<OsString> {
        ["book.epub", "--format", "png", "--output", "-"]
            .into_iter()
            .chain(extra.iter().copied())
            .map(OsString::from)
            .collect()
    }
    assert!(parse(args(&["--width", "4096", "--height", "4096"]).into_iter()).is_ok());
    assert!(parse(args(&["--width", "4096", "--height", "4097"]).into_iter()).is_err());
    assert!(
        parse(args(&["--width", "4097", "--height", "1", "--scale", "2"]).into_iter()).is_err()
    );
    assert!(parse(args(&["--width", "0"]).into_iter()).is_err());
    assert!(parse(args(&["--stream"]).into_iter()).is_err());
    assert!(parse(args(&["--scale", "3"]).into_iter()).is_err());

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.epub");
    fs::write(
        &input,
        include_bytes!("../../../fuzz/seeds/open_epub/minimal.epub"),
    )
    .unwrap();
    let source = fs::canonicalize(&input).unwrap();
    let input_metadata = fs::metadata(&source).unwrap();
    assert!(reject_same_file(&source, &input_metadata, &input).is_err());
    let link = dir.path().join("hardlink");
    fs::hard_link(&input, &link).unwrap();
    #[cfg(unix)]
    assert!(reject_same_file(&source, &input_metadata, &link).is_err());
    #[cfg(unix)]
    {
        let symbolic = dir.path().join("symlink");
        std::os::unix::fs::symlink(&input, &symbolic).unwrap();
        assert!(reject_same_file(&source, &input_metadata, &symbolic).is_err());
    }

    let mut command = match parse(args(&[]).into_iter()).unwrap() {
        Action::Export(options) => options,
        Action::Help => panic!("expected export"),
    };
    command.input = input.clone();
    command.viewport.spine_index = 1;
    assert!(
        prepare(&command)
            .unwrap_err()
            .to_string()
            .contains("chapter")
    );
    command.viewport.spine_index = 0;
    command.viewport.anchor = Some("missing-anchor".to_owned());
    assert!(
        prepare(&command)
            .unwrap_err()
            .to_string()
            .contains("anchor")
    );
    command.viewport.anchor = None;
    assert!(prepare(&command).is_ok());

    let output = dir.path().join("result.png");
    fs::write(&output, b"old image").unwrap();
    let failed = atomic_write(&output, &source, &input_metadata, |file| {
        file.write_all(b"partial data")?;
        Err(io::Error::other("simulated failure").into())
    });
    assert!(failed.is_err());
    assert_eq!(fs::read(&output).unwrap(), b"old image");
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        if cfg!(unix) { 4 } else { 3 }
    );
}
