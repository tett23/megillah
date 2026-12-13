use megillah::{
    ExportFormat, ImportOutcome, Library, ProfileOptions, Resume, ViewportOptions,
    prepare_viewport, profile_epub_file,
};
use std::fs;

const EPUB: &[u8] = include_bytes!("../fuzz/seeds/open_epub/minimal.epub");

#[test]
fn adr0011_i1_shared_library() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("Example.epub");
    fs::write(&source, EPUB).unwrap();
    let storage = directory.path().join("shared");
    let host = Library::open(&storage).unwrap();
    let outcomes = host.import(&[source]).unwrap();
    let [ImportOutcome::Added { id, .. }] = outcomes.as_slice() else {
        panic!("host import should add one book");
    };
    let other_host = Library::open(&storage).unwrap();
    let listing = other_host.list().unwrap();
    assert!(listing.diagnostics.is_empty());
    assert_eq!(&listing.entries[0].id, id);
    let mut opened = other_host.open_book(id).unwrap();
    assert_eq!(opened.reader.book().sha256(), id.as_ref());
    assert!(opened.reader.record_position(None, 3));
    let position = opened.reader.position().clone();
    other_host.save_position(id, &position).unwrap();
    let reopened = host.open_book(id).unwrap();
    assert_eq!(reopened.resume, Some(Resume::Restored));
    assert_eq!(reopened.reader.position(), &position);
}

#[test]
fn adr0011_i4_headless_host() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("Example.epub");
    fs::write(&source, EPUB).unwrap();
    let host = Library::open(&directory.path().join("library")).unwrap();
    let outcomes = host.import(std::slice::from_ref(&source)).unwrap();
    let [ImportOutcome::Added { id, .. }] = outcomes.as_slice() else {
        panic!("host import should add one book");
    };
    let report = profile_epub_file(&source, &ProfileOptions::default()).unwrap();
    assert_eq!(report.sha256, id.as_ref());
    assert_eq!(report.samples.len(), 1);
    let opened = host.open_book(id).unwrap();
    let viewport = ViewportOptions {
        width: 2,
        height: 2,
        ..ViewportOptions::default()
    };
    let image = prepare_viewport(opened.reader.book(), &viewport)
        .unwrap()
        .with_rgba8(vec![255; 2 * 2 * 4])
        .unwrap();
    let mut png = Vec::new();
    image.write(ExportFormat::Png, &mut png).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let mut json = Vec::new();
    image.write(ExportFormat::Json, &mut json).unwrap();
    let canvas: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(canvas["sha256"], id.as_ref());
    assert_eq!(canvas["width"], 2);
    assert_eq!(canvas["height"], 2);
}
