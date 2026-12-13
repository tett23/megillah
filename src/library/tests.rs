use super::*;
use std::sync::Barrier;
use tempfile::tempdir;
use zip::write::SimpleFileOptions;

pub(crate) fn epub(root: &Path, name: &str, metadata: &str, second: &str) -> PathBuf {
    let path = root.join(name);
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    let package = format!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
        <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">{metadata}</metadata>
        <manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
        <item id="first" href="first.xhtml" media-type="application/xhtml+xml"/>
        <item id="second" href="second.xhtml" media-type="application/xhtml+xml"/></manifest>
        <spine><itemref idref="first"/><itemref idref="second"/></spine></package>"#
    );
    let chapter = |text: &str| {
        format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p id="text">{text}</p></body></html>"#
        )
    };
    for (file, content) in [
        ("mimetype", "application/epub+zip"),
        (
            "META-INF/container.xml",
            r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0">
            <rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        ("book.opf", &package),
        (
            "nav.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
            <nav epub:type="toc"><ol><li><a href="first.xhtml">First</a></li><li><a href="second.xhtml">Second</a></li></ol></nav></body></html>"#,
        ),
        ("first.xhtml", &chapter("First")),
        ("second.xhtml", &chapter(second)),
    ] {
        zip.start_file(
            file,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

fn added(library: &Library, path: &Path) -> BookId {
    match library.import(&[path.to_owned()]).unwrap().remove(0) {
        ImportOutcome::Added { id, .. } => id,
        unexpected => panic!("expected added book: {unexpected:?}"),
    }
}

fn second_position(library: &Library, id: &BookId) -> Position {
    let mut opened = library.open_book(id).unwrap();
    opened.reader.step(1).unwrap();
    opened.reader.position().clone()
}

#[test]
fn adr0010_i1_book_identity() {
    let home = tempdir().unwrap();
    let library = Library::open(&home.path().join("library")).unwrap();
    let data = "<dc:title> Ｃａｆé &amp; Straße </dc:title><dc:title>Ignored</dc:title><dc:creator>  </dc:creator><dc:creator>Μαΐου</dc:creator><dc:creator>Two</dc:creator>";
    let first = epub(home.path(), "one.epub", data, "One");
    let duplicate = home.path().join("same content.epub");
    fs::copy(&first, &duplicate).unwrap();
    let second = epub(home.path(), "new edition.epub", data, "Two");
    let id = added(&library, &first);
    let position = second_position(&library, &id);
    library.save_position(&id, &position).unwrap();
    let results = library.import(&[duplicate, second]).unwrap();
    assert!(
        matches!(&results[0], ImportOutcome::Duplicate { id: duplicate_id, .. } if duplicate_id == &id)
    );
    assert!(matches!(&results[1], ImportOutcome::Added { id: new_id, .. } if new_id != &id));
    let entries = library.list().unwrap().entries;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].id, id);
    assert_eq!(entries[0].title, "Ｃａｆé & Straße");
    assert_eq!(entries[0].creators, ["Μαΐου", "Two"]);
    assert!(entries[0].matches("cafe\u{301} & STRASSE"));
    assert!(!entries[0].matches("Τw"));
    assert!(entries[0].matches("TWO"));
    assert_eq!(library.open_book(&id).unwrap().reader.position(), &position);
    assert_eq!(entries[0].original_file_name, "one.epub");
}

#[test]
fn adr0010_i2_independent_imports() {
    let home = tempdir().unwrap();
    let library = Library::open(&home.path().join("library")).unwrap();
    assert!(library.list().unwrap().entries.is_empty());
    let first = epub(home.path(), "one.epub", "", "One");
    let broken = epub(home.path(), "broken.epub", "", "</a>");
    let second = epub(home.path(), "two.epub", "", "Two");
    let mut outcomes = library
        .import(&[first, broken.clone(), second.clone()])
        .unwrap();
    assert!(matches!(outcomes.remove(0), ImportOutcome::Added { .. }));
    assert!(
        matches!(outcomes.remove(0), ImportOutcome::Failed { error, .. } if error.path == broken && error.item.as_deref() == Some("second.xhtml") && !error.suggestion.is_empty())
    );
    let occupied = library
        .root
        .join(library.list().unwrap().entries[0].id.as_ref());
    fs::write(occupied.join("obstruction"), b"untouched").unwrap();
    let third = epub(home.path(), "three.epub", "", "Three");
    let workers = Barrier::new(2);
    std::thread::scope(|scope| {
        let import = || {
            let other = Library::open(&library.root).unwrap();
            workers.wait();
            other
                .import(std::slice::from_ref(&third))
                .unwrap()
                .remove(0)
        };
        let worker = scope.spawn(import);
        let results = [import(), worker.join().unwrap()];
        assert_eq!(
            results
                .iter()
                .filter(|o| matches!(o, ImportOutcome::Added { .. }))
                .count(),
            1
        );
        assert_eq!(
            results
                .iter()
                .filter(|o| matches!(o, ImportOutcome::Duplicate { .. }))
                .count(),
            1
        );
    });
    let fourth = epub(home.path(), "four.epub", "", "Four");
    let fourth_id = crate::open(&fs::read(&fourth).unwrap(), Limits::default())
        .unwrap()
        .sha256()
        .to_owned();
    let blocked = library.root.join(fourth_id);
    fs::write(&blocked, b"blocked").unwrap();
    let outcomes = library.import(&[fourth]).unwrap();
    assert!(matches!(outcomes[0], ImportOutcome::Failed { .. }));
    assert_eq!(fs::read(blocked).unwrap(), b"blocked");
    let pending = library.root.join(".import-incomplete");
    fs::create_dir(&pending).unwrap();
    fs::write(pending.join("book.epub"), b"partial").unwrap();
    let listing = library.list().unwrap();
    assert_eq!(listing.entries.len(), 3);
    assert_eq!(listing.diagnostics.len(), 1);
    assert!(
        listing
            .entries
            .iter()
            .any(|entry| entry.title == "two.epub")
    );
    assert_eq!(
        fs::read(occupied.join("obstruction")).unwrap(),
        b"untouched"
    );
}

#[test]
fn adr0010_i3_original_is_preserved() {
    let home = tempdir().unwrap();
    let library = Library::open(&home.path().join("library")).unwrap();
    let source = epub(home.path(), "source.epub", "", "Source");
    let bytes = fs::read(&source).unwrap();
    let id = added(&library, &source);
    assert_eq!(
        fs::read(library.root.join(id.as_ref()).join("book.epub")).unwrap(),
        bytes
    );
    let moved = home.path().join("moved.epub");
    fs::rename(source, &moved).unwrap();
    let position = second_position(&library, &id);
    library.save_position(&id, &position).unwrap();
    library.remove(&id).unwrap();
    assert!(library.list().unwrap().entries.is_empty());
    assert!(library.save_position(&id, &position).is_err());
    assert!(!library.root.join(id.as_ref()).exists());
    assert_eq!(fs::read(moved).unwrap(), bytes);
}

#[test]
fn adr0010_i4_resume_same_edition() {
    let home = tempdir().unwrap();
    let root = home.path().join("library");
    let library = Library::open(&root).unwrap();
    let source = epub(home.path(), "source.epub", "", "Source");
    let id = added(&library, &source);
    let position = second_position(&library, &id);
    assert!(matches!(
        library
            .import_with_positions(&[(source.clone(), Some(position.clone()))])
            .unwrap()[0],
        ImportOutcome::Duplicate { .. }
    ));
    let restarted = Library::open(&root).unwrap();
    let opened = restarted.open_book(&id).unwrap();
    assert_eq!(opened.reader.position(), &position);
    assert_eq!(opened.resume, Some(Resume::Restored));
    assert!(opened.diagnostic.is_none());
    let mut legacy_first = position.clone();
    legacy_first.spine_index = 0;
    library
        .import_with_positions(&[(source.clone(), Some(legacy_first))])
        .unwrap();
    assert_eq!(
        restarted.open_book(&id).unwrap().reader.position(),
        &position
    );
    let edition = epub(home.path(), "new edition.epub", "", "New");
    let outcomes = library
        .import_with_positions(&[(edition, Some(position.clone()))])
        .unwrap();
    let ImportOutcome::Added { id: other_id, .. } = &outcomes[0] else {
        panic!()
    };
    assert!(library.save_position(other_id, &position).is_err());
    let other = restarted.open_book(other_id).unwrap();
    assert_eq!(other.reader.position().spine_index, 0);
    assert_eq!(other.resume, None);
    let file = restarted.root.join(id.as_ref()).join("reading.json");
    let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    saved["position"]["sha256"] = serde_json::Value::String(other_id.to_string());
    fs::write(&file, serde_json::to_vec(&saved).unwrap()).unwrap();
    let stale = restarted.open_book(&id).unwrap();
    assert_eq!(stale.reader.position().spine_index, 0);
    assert_eq!(stale.resume, Some(Resume::DifferentEdition));
    assert_eq!(
        stale.diagnostic.unwrap().severity,
        DiagnosticSeverity::Warning
    );
    fs::write(&file, "{\n invalid").unwrap();
    let invalid = restarted.open_book(&id).unwrap();
    assert_eq!(invalid.reader.position().spine_index, 0);
    let warning = invalid.diagnostic.unwrap();
    assert_eq!(warning.path, file);
    assert_eq!(warning.line, Some(2));
}

#[test]
fn adr0010_i5_damaged_entry_is_isolated() {
    let home = tempdir().unwrap();
    let library = Library::open(&home.path().join("library")).unwrap();
    let first = epub(
        home.path(),
        "one.epub",
        "<dc:title> </dc:title><dc:title>Ignored</dc:title>",
        "One",
    );
    let second = epub(home.path(), "two.epub", "", "Two");
    let first_id = added(&library, &first);
    let second_id = added(&library, &second);
    assert_eq!(
        library
            .list()
            .unwrap()
            .entries
            .iter()
            .find(|entry| entry.id == first_id)
            .unwrap()
            .title,
        "one.epub"
    );
    let managed = library.root.join(first_id.as_ref()).join("book.epub");
    fs::copy(second, &managed).unwrap();
    assert!(library.open_book(&first_id).is_err());
    fs::remove_file(&managed).unwrap();
    let listing = library.list().unwrap();
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].id, second_id);
    assert_eq!(listing.diagnostics.len(), 1);
    assert_eq!(listing.diagnostics[0].path, managed);
    assert!(
        library
            .open_book(&second_id)
            .unwrap()
            .reader
            .render()
            .is_ok()
    );
    library.remove(&first_id).unwrap();
    assert!(library.list().unwrap().diagnostics.is_empty());
}
