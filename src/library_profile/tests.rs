use super::*;
use crate::library::tests::epub;
use std::fs;

#[test]
fn adr0012_i3_fresh_and_identical_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let source = epub(
        dir.path(),
        "book.epub",
        "<dc:title>Trial</dc:title>",
        "Before",
    );
    let changed = epub(
        dir.path(),
        "edited.epub",
        "<dc:title>Trial</dc:title>",
        "After",
    );
    let mut runs = 0;
    let error = collect_trials(&source, 2, |input| {
        let scratch = tempfile::tempdir_in(dir.path()).unwrap();
        let library = Library::open(scratch.path()).unwrap();
        assert!(library.list().unwrap().entries.is_empty());
        let result = measure_trial(input, &library)?;
        let opened = library.open_book(&result.id).unwrap();
        assert_eq!(opened.resume, Some(Resume::Restored));
        assert!(opened.diagnostic.is_none());
        assert_eq!(opened.reader.position().spine_index, 1);
        assert_eq!(opened.reader.position().element_id, None);
        assert_eq!(opened.reader.position().utf8_offset, 0);
        runs += 1;
        if runs == 1 {
            fs::copy(&changed, input).unwrap();
        }
        Ok(result)
    })
    .unwrap_err();

    assert_eq!(runs, 2);
    assert_eq!(error.input(), source);
    assert!(error.target.contains("run 2"));
    assert!(error.to_string().contains("changed between measured runs"));
}
