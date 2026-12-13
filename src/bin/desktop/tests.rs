use super::{Action, App};
use std::io::Write;
use std::path::Path;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn write_epub(path: &Path, title: &str) {
    let package = format!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:megillah:shelf:test</dc:identifier><dc:title>{title}</dc:title><dc:creator>Ｅｘａｍｐｌｅ</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="first" href="first.xhtml" media-type="application/xhtml+xml"/><item id="second" href="second.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="first"/><itemref idref="second"/></spine></package>"#
    );
    let mut zip = ZipWriter::new(std::fs::File::create(path).unwrap());
    for (file, contents) in [
        ("mimetype", "application/epub+zip"),
        (
            "META-INF/container.xml",
            r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        ("book.opf", &package),
        (
            "nav.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol><li><a href="first.xhtml">First</a></li><li><a href="second.xhtml">Second</a></li></ol></nav></body></html>"#,
        ),
        (
            "first.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>First</title></head><body><p>Chapter one</p></body></html>"#,
        ),
        (
            "second.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Second</title></head><body><p>Chapter two</p></body></html>"#,
        ),
    ] {
        zip.start_file(
            file,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(contents.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn adr0010_i4_desktop_legacy_and_shelf_positions_survive_restart() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path().join("data");
    let first = directory.path().join("first.epub");
    let second = directory.path().join("second.epub");
    write_epub(&first, "First");
    write_epub(&second, "Second");

    let mut app = App::new(Some(data.clone()));
    assert!(app.shelf_view().unwrap().entries.is_empty());

    app.open(&first).unwrap();
    assert!(app.shelf_view().is_none());
    assert!(app.update(Action::Step { direction: 1 }));
    assert!(app.update(Action::ShowLibrary));
    assert!(app.shelf_view().unwrap().entries.is_empty());

    app.import_library(&[first.clone(), second]);
    let shelf = app.shelf_view().unwrap();
    assert_eq!(shelf.entries.len(), 2);
    let id = shelf
        .entries
        .iter()
        .find(|entry| entry.title == "First")
        .unwrap()
        .id
        .parse()
        .unwrap();

    let mut app = App::new(Some(data.clone()));
    assert!(app.update(Action::Ready));
    assert_eq!(app.shelf_view().unwrap().entries.len(), 2);
    app.open_library_book(&id);
    assert_eq!(
        app.reading.as_ref().unwrap().reader.position().spine_index,
        1
    );
    assert!(app.update(Action::Step { direction: -1 }));

    let mut app = App::new(Some(data));
    app.import_library(&[first]);
    app.open_library_book(&id);
    assert_eq!(
        app.reading.as_ref().unwrap().reader.position().spine_index,
        0
    );
}

#[test]
fn adr0010_i2_desktop_batch_reports_every_file_and_filters_titles_or_creators() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first.epub");
    let broken = directory.path().join("broken.epub");
    let second = directory.path().join("second.epub");
    write_epub(&first, "&lt;A&gt;");
    write_epub(&second, "Second");
    std::fs::write(&broken, b"broken").unwrap();

    let mut app = App::new(Some(directory.path().join("data")));
    app.import_library(&[first, broken, second]);
    let shelf = app.shelf_view().unwrap();
    assert_eq!(shelf.entries.len(), 2);
    assert_eq!(shelf.activity.len(), 3);
    assert_eq!(shelf.activity[0].label, "Added");
    assert_eq!(shelf.activity[1].label, "Failed");
    assert!(shelf.activity[1].message.contains("broken.epub"));
    assert_eq!(shelf.activity[2].label, "Added");

    assert!(app.update(Action::SearchLibrary {
        query: "example".into()
    }));
    assert_eq!(app.shelf_view().unwrap().entries.len(), 2);
    assert!(app.update(Action::SearchLibrary {
        query: "<a>".into()
    }));
    let shelf = app.shelf_view().unwrap();
    assert_eq!(shelf.entries.len(), 1);
    assert_eq!(shelf.entries[0].title, "<A>");
}

#[test]
fn adr0010_i3_desktop_removal_requires_confirmation_for_current_request() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("original.epub");
    write_epub(&input, "First");
    let mut app = App::new(Some(directory.path().join("data")));
    app.import_library(std::slice::from_ref(&input));
    let id = app.shelf_view().unwrap().entries[0].id.clone();

    assert!(!app.update(Action::FinishLibraryRemoval {
        request_id: 1,
        confirmed: true,
    }));
    assert!(app.update(Action::RequestLibraryRemoval { id: id.clone() }));
    let first_request = app.removal_view().unwrap().request_id;
    assert_eq!(app.shelf_view().unwrap().entries.len(), 1);
    assert!(app.update(Action::FinishLibraryRemoval {
        request_id: first_request,
        confirmed: false,
    }));
    assert!(app.removal_view().is_none());
    assert_eq!(app.shelf_view().unwrap().entries.len(), 1);

    assert!(app.update(Action::RequestLibraryRemoval { id }));
    let second_request = app.removal_view().unwrap().request_id;
    assert_ne!(first_request, second_request);
    assert!(!app.update(Action::FinishLibraryRemoval {
        request_id: first_request,
        confirmed: true,
    }));
    assert_eq!(app.shelf_view().unwrap().entries.len(), 1);
    assert!(app.update(Action::FinishLibraryRemoval {
        request_id: second_request,
        confirmed: true,
    }));
    assert!(app.removal_view().is_none());
    assert!(app.shelf_view().unwrap().entries.is_empty());
    assert!(input.is_file());
}

#[test]
fn adr0013_i1_drop_resumes_registered_edition() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path().join("data");
    let original = directory.path().join("original.epub");
    let duplicate = directory.path().join("renamed.EPUB");
    write_epub(&original, "Original");
    std::fs::copy(&original, &duplicate).unwrap();
    let mut app = App::new(Some(data.clone()));

    app.open(&original).unwrap();
    assert!(app.update(Action::Step { direction: 1 }));
    let saved = app.reading.as_ref().unwrap().reader.position().clone();
    assert_eq!(app.drop_files(&[original]), super::DropUpdate::Opened);
    assert_eq!(app.reading.as_ref().unwrap().reader.position(), &saved);
    assert!(matches!(
        &app.reading.as_ref().unwrap().source,
        super::ReadingSource::Shelf(id) if id.as_ref() == saved.sha256
    ));

    let mut reopened = App::new(Some(data));
    assert_eq!(reopened.drop_files(&[duplicate]), super::DropUpdate::Opened);
    assert_eq!(reopened.reading.as_ref().unwrap().reader.position(), &saved);
    assert_eq!(reopened.shelf.activity()[0].label, "Already in library");
    assert_eq!(reopened.shelf.view().entries.len(), 1);
}

#[test]
fn adr0013_i2_reports_each_dropped_file() {
    let directory = tempfile::tempdir().unwrap();
    let broken = directory.path().join("broken.epub");
    let excluded = directory.path().join("text.txt");
    let first = directory.path().join("first.epub");
    let second = directory.path().join("second.epub");
    std::fs::write(&broken, b"broken").unwrap();
    write_epub(&excluded, "Wrong extension");
    write_epub(&first, "First");
    write_epub(&second, "Second");
    let mut app = App::new(Some(directory.path().join("data")));

    assert_eq!(
        app.drop_files(&[broken, first, excluded, second]),
        super::DropUpdate::Opened
    );
    let labels: Vec<_> = app
        .shelf
        .activity()
        .iter()
        .map(|report| report.label)
        .collect();
    assert_eq!(labels, ["Failed", "Added", "Failed", "Added"]);
    assert!(app.shelf.activity()[0].message.contains("broken.epub"));
    assert!(app.shelf.activity()[2].message.contains("text.txt"));
    assert!(app.shelf.activity()[2].message.contains(".epub extension"));
    assert_eq!(app.reading.as_ref().unwrap().title, "First");
    assert_eq!(app.shelf.view().entries.len(), 2);
}

#[test]
fn adr0013_i3_opens_first_available_book() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path().join("data");
    let first = directory.path().join("first.epub");
    let second = directory.path().join("second.epub");
    let third = directory.path().join("third.epub");
    write_epub(&first, "First");
    write_epub(&second, "Second");
    write_epub(&third, "Third");
    let mut app = App::new(Some(data.clone()));
    app.import_library(std::slice::from_ref(&first));
    let bad_copy = data
        .join("library")
        .join(&app.shelf.view().entries[0].id)
        .join("book.epub");
    std::fs::write(&bad_copy, b"broken copy").unwrap();

    assert_eq!(
        app.drop_files(&[first, second, third]),
        super::DropUpdate::Opened
    );
    assert_eq!(app.reading.as_ref().unwrap().title, "Second");
    assert!(app.shelf.activity()[0].message.contains("book.epub"));
    assert!(app.shelf.activity()[0].message.contains("first.epub"));
    assert_eq!(app.shelf.view().entries.len(), 3);

    assert!(app.update(Action::Step { direction: 1 }));
    let saved = app.reading.as_ref().unwrap().reader.position().clone();
    let folder = directory.path().join("folder.epub");
    let excluded = directory.path().join("text.txt");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(&excluded, b"text").unwrap();
    assert_eq!(
        app.drop_files(&[folder, excluded]),
        super::DropUpdate::Reported
    );
    assert_eq!(app.reading.as_ref().unwrap().reader.position(), &saved);
    assert_eq!(app.shelf.activity().len(), 2);
    assert!(app.shelf.activity()[0].message.contains("regular file"));
}

#[test]
fn adr0013_i4_preserves_original() {
    let directory = tempfile::tempdir().unwrap();
    let original = directory.path().join("original.epub");
    write_epub(&original, "Original");
    let before = std::fs::read(&original).unwrap();
    let data = directory.path().join("data");
    let mut app = App::new(Some(data.clone()));

    assert_eq!(
        app.drop_files(std::slice::from_ref(&original)),
        super::DropUpdate::Opened
    );
    assert_eq!(std::fs::read(&original).unwrap(), before);
    let id = &app.shelf.view().entries[0].id;
    let managed = data.join("library").join(id).join("book.epub");
    assert_eq!(std::fs::read(managed).unwrap(), before);
}

#[test]
fn adr0013_i5_restricts_file_drop_to_native_event() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first.epub");
    let second = directory.path().join("second.epub");
    write_epub(&first, "First");
    write_epub(&second, "Second");
    let mut app = App::new(Some(directory.path().join("data")));
    app.import_library(&[first]);
    let id = app.shelf.view().entries[0].id.clone();
    assert!(app.update(Action::RequestLibraryRemoval { id }));
    let pending = app.removal_view().unwrap().request_id;

    assert_eq!(app.drop_files(&[second]), super::DropUpdate::Ignored);
    assert_eq!(app.removal_view().unwrap().request_id, pending);
    assert!(app.update(Action::FinishLibraryRemoval {
        request_id: pending,
        confirmed: false,
    }));
    assert_eq!(app.drop_files(&[]), super::DropUpdate::Ignored);
    assert!(app.reading.is_none());
    assert_eq!(app.shelf.view().entries.len(), 1);
    assert!(
        serde_json::from_str::<Action>(r#"{"action":"file_drop","paths":["/tmp/second.epub"]}"#)
            .is_err()
    );
}
