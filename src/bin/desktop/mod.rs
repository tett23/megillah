use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use megillah::{BookId, ContentsEntry, Limits, Position, Reader, RenderSettings, Resume, Target};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{DragDropEvent, NewWindowResponse, WebView, WebViewBuilder};

mod shelf;
use shelf::{ImportReport, Shelf, ShelfView, diagnostic, library};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Action {
    Ready,
    Open,
    ShowLibrary,
    AddToLibrary,
    SearchLibrary {
        query: String,
    },
    OpenLibraryBook {
        id: String,
    },
    RequestLibraryRemoval {
        id: String,
    },
    FinishLibraryRemoval {
        request_id: u64,
        confirmed: bool,
    },
    Follow {
        href: String,
    },
    Contents {
        index: usize,
    },
    Step {
        direction: i8,
    },
    Back,
    Settings {
        vertical: bool,
        font_size: u16,
    },
    Position {
        display_id: u64,
        element_id: Option<String>,
        utf8_offset: usize,
    },
}

enum AppEvent {
    Action(Action),
    FileDrop(Vec<PathBuf>),
}

#[derive(Debug, PartialEq, Eq)]
enum DropUpdate {
    Ignored,
    Reported,
    Opened,
}

#[derive(Serialize)]
struct TocRow {
    label: String,
    depth: usize,
    index: Option<usize>,
}

#[derive(Serialize)]
struct View<'a> {
    document: Option<String>,
    current: Option<Position>,
    display_id: u64,
    contents: Vec<TocRow>,
    vertical: bool,
    font_size: u16,
    can_back: bool,
    can_previous: bool,
    can_next: bool,
    message: String,
    shelf: Option<ShelfView<'a>>,
    library_activity: &'a [ImportReport],
    removal: Option<RemovalView<'a>>,
}

struct RemovalRequest {
    id: BookId,
    request_id: u64,
}

#[derive(Serialize)]
struct RemovalView<'a> {
    request_id: u64,
    title: &'a str,
    original_file_name: &'a str,
}

enum ReadingSource {
    File(Option<PathBuf>),
    Shelf(BookId),
}

struct Reading {
    reader: Reader,
    title: String,
    source: ReadingSource,
}

struct App {
    data_dir: Option<PathBuf>,
    reading: Option<Reading>,
    shelf: Shelf,
    message: String,
    display_id: u64,
    last_removal_request: u64,
    pending_removal: Option<RemovalRequest>,
}

impl App {
    fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            data_dir,
            reading: None,
            shelf: Shelf::default(),
            message: String::new(),
            display_id: 0,
            last_removal_request: 0,
            pending_removal: None,
        }
    }

    fn open(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let path = path.canonicalize()?;
        let input = File::open(&path)?;
        let limits = Limits::default();
        if input.metadata()?.len() > limits.input_bytes as u64 {
            return Err(
                io::Error::other("resource_limit: EPUB exceeds the input size limit").into(),
            );
        }
        let mut bytes = Vec::new();
        input
            .take(limits.input_bytes as u64 + 1)
            .read_to_end(&mut bytes)?;
        let mut reader = Reader::new(megillah::open(&bytes, limits)?);
        reader.document()?;

        let position_file = legacy_position_file(self.data_dir.as_deref(), &path);
        if let Some(saved) = position_file.as_deref().and_then(read_position)
            && reader.restore(&saved) == Resume::DifferentEdition
        {
            self.message = format!(
                "warning: {} — the saved position belongs to an earlier edition. Continue from the beginning or reopen the earlier EPUB.",
                path.display()
            );
        }
        self.pending_removal = None;
        self.reading = Some(Reading {
            reader,
            title: path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
            source: ReadingSource::File(position_file),
        });
        Ok(())
    }

    fn save(&self) -> Result<(), String> {
        let Some(reading) = &self.reading else {
            return Ok(());
        };
        let position = reading.reader.position();
        match &reading.source {
            ReadingSource::Shelf(id) => library(self.data_dir.as_deref())?
                .save_position(id, position)
                .map_err(diagnostic),
            ReadingSource::File(Some(path)) => save_position_file(path, position).map_err(|error| {
                format!(
                    "error: {} — could not save the reading position ({error}). Check free disk space and application data directory permissions.",
                    path.display()
                )
            }),
            ReadingSource::File(None) => Ok(()),
        }
    }

    fn import_library(&mut self, paths: &[PathBuf]) {
        self.shelf.import(self.data_dir.as_deref(), paths);
    }

    fn shelf_view(&self) -> Option<ShelfView<'_>> {
        self.reading.is_none().then(|| self.shelf.view())
    }

    fn open_library_book(&mut self, id: &BookId) {
        if self.shelf.entry(id).is_some()
            && let Err(error) = self.try_open_library_book(id)
        {
            self.message = error;
            self.shelf.refresh(self.data_dir.as_deref());
        }
    }

    fn try_open_library_book(&mut self, id: &BookId) -> Result<(), String> {
        let entry = self.shelf.entry(id).ok_or_else(|| {
            format!("error: {id} — the library entry is unavailable. Check the library and add the original EPUB again.")
        })?;
        let opened = Shelf::open_book(self.data_dir.as_deref(), id)?;
        self.message = opened.diagnostic.map_or_else(String::new, diagnostic);
        self.pending_removal = None;
        self.reading = Some(Reading {
            reader: opened.reader,
            title: entry.title.clone(),
            source: ReadingSource::Shelf(id.clone()),
        });
        Ok(())
    }

    fn drop_files(&mut self, paths: &[PathBuf]) -> DropUpdate {
        if paths.is_empty() || self.pending_removal.is_some() {
            return DropUpdate::Ignored;
        }
        self.shelf.import_dropped(self.data_dir.as_deref(), paths);
        for index in 0..self.shelf.activity().len() {
            if let Some(id) = self.shelf.imported_book(index) {
                match self.try_open_library_book(&id) {
                    Ok(()) => return DropUpdate::Opened,
                    Err(error) => self.shelf.report_open_failure(index, &error),
                }
            }
        }
        DropUpdate::Reported
    }

    fn show_library_activity(&self, webview: &WebView) -> Result<(), Box<dyn std::error::Error>> {
        webview.evaluate_script(&format!(
            "window.displayImportActivity({}, true)",
            serde_json::to_string(self.shelf.activity())?
        ))?;
        Ok(())
    }

    fn removal_view(&self) -> Option<RemovalView<'_>> {
        let request = self.pending_removal.as_ref()?;
        let entry = self.shelf.entry(&request.id)?;
        Some(RemovalView {
            request_id: request.request_id,
            title: &entry.title,
            original_file_name: &entry.original_file_name,
        })
    }

    fn request_library_removal(&mut self, id: &str) -> bool {
        let Ok(id) = id.parse() else {
            return false;
        };
        if self.pending_removal.is_some() || self.shelf.entry(&id).is_none() {
            return false;
        }
        self.last_removal_request += 1;
        self.pending_removal = Some(RemovalRequest {
            id,
            request_id: self.last_removal_request,
        });
        true
    }

    fn finish_library_removal(&mut self, request_id: u64, confirmed: bool) -> bool {
        let Some(request) = self
            .pending_removal
            .take_if(|request| request.request_id == request_id)
        else {
            return false;
        };
        if confirmed && let Err(error) = self.shelf.remove(self.data_dir.as_deref(), &request.id) {
            self.message = error;
        }
        true
    }

    fn update(&mut self, action: Action) -> bool {
        if matches!(action, Action::Ready) {
            if self.reading.is_none() {
                self.shelf.refresh(self.data_dir.as_deref());
            }
            return true;
        }
        if !matches!(action, Action::Position { .. }) {
            self.message.clear();
        }
        match action {
            Action::Ready => unreachable!(),
            Action::Open => {
                let Some(file) = rfd::FileDialog::new()
                    .set_title("Open EPUB")
                    .add_filter("EPUB", &["epub"])
                    .pick_file()
                else {
                    return false;
                };
                if let Err(error) = self.open(&file) {
                    self.message = open_error(&file, error.as_ref());
                }
                true
            }
            Action::ShowLibrary => {
                self.pending_removal = None;
                self.reading = None;
                self.shelf.refresh(self.data_dir.as_deref());
                true
            }
            Action::AddToLibrary if self.reading.is_none() => {
                let Some(files) = rfd::FileDialog::new()
                    .set_title("Add to Library")
                    .add_filter("EPUB", &["epub"])
                    .pick_files()
                else {
                    return false;
                };
                self.import_library(&files);
                true
            }
            Action::SearchLibrary { query } if self.reading.is_none() => {
                self.shelf.query = query;
                true
            }
            Action::OpenLibraryBook { id } if self.reading.is_none() => {
                let Ok(id) = id.parse() else {
                    return false;
                };
                self.open_library_book(&id);
                true
            }
            Action::RequestLibraryRemoval { id } if self.reading.is_none() => {
                self.request_library_removal(&id)
            }
            Action::FinishLibraryRemoval {
                request_id,
                confirmed,
            } if self.reading.is_none() => self.finish_library_removal(request_id, confirmed),
            action => self.update_reading(action),
        }
    }

    fn update_reading(&mut self, action: Action) -> bool {
        let Some(reading) = &mut self.reading else {
            return false;
        };
        let reader = &mut reading.reader;
        let result = match action {
            Action::Follow { href } => reader.follow(&href),
            Action::Contents { index } => {
                let mut targets = Vec::new();
                toc(reader.book().contents(), 0, &mut Vec::new(), &mut targets);
                let Some(target) = targets.get(index) else {
                    return false;
                };
                reader.open_target(target.clone())
            }
            Action::Step { direction: -1 } => reader.step(-1),
            Action::Step { direction: 1 } => reader.step(1),
            Action::Back => {
                if !reader.back() {
                    return false;
                }
                Ok(())
            }
            Action::Settings {
                vertical,
                font_size,
            } => {
                reader.set_settings(RenderSettings {
                    vertical,
                    font_size,
                });
                return true;
            }
            Action::Position {
                display_id,
                element_id,
                utf8_offset,
            } => {
                if display_id == self.display_id
                    && reader.record_position(element_id.as_deref(), utf8_offset)
                    && let Err(error) = self.save()
                {
                    self.message = error;
                    return true;
                }
                return false;
            }
            _ => return false,
        };
        if let Err(error) = result {
            self.message = error.to_string();
        } else if let Err(error) = self.save() {
            self.message = error;
        }
        true
    }

    fn show(&mut self, webview: &WebView) -> Result<(), Box<dyn std::error::Error>> {
        self.display_id += 1;
        let defaults = RenderSettings::default();
        let mut view = View {
            document: None,
            current: None,
            display_id: self.display_id,
            contents: Vec::new(),
            vertical: defaults.vertical,
            font_size: defaults.font_size,
            can_back: false,
            can_previous: false,
            can_next: false,
            message: self.message.clone(),
            shelf: self.shelf_view(),
            library_activity: self.shelf.activity(),
            removal: self.removal_view(),
        };
        if let Some(reading) = &self.reading {
            let reader = &reading.reader;
            let position = reader.position();
            match reader.document() {
                Ok(document) => view.document = Some(document),
                Err(error) => view.message = error.to_string(),
            }
            view.current = Some(position.clone());
            view.can_back = reader.can_back();
            view.can_previous = position.spine_index > 0;
            view.can_next = position.spine_index + 1 < reader.book().chapter_count();
            let settings = reader.settings();
            view.vertical = settings.vertical;
            view.font_size = settings.font_size;
            toc(
                reader.book().contents(),
                0,
                &mut view.contents,
                &mut Vec::new(),
            );
        }
        webview.evaluate_script(&format!(
            "window.displayMegillah({})",
            serde_json::to_string(&view)?
        ))?;
        Ok(())
    }
}

fn legacy_position_file(data_dir: Option<&Path>, canonical_path: &Path) -> Option<PathBuf> {
    let key = Sha256::digest(canonical_path.as_os_str().as_encoded_bytes());
    data_dir.map(|directory| directory.join(format!("{key:x}.json")))
}

fn read_position(path: &Path) -> Option<Position> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn save_position_file(path: &Path, position: &Position) -> io::Result<()> {
    let Some(directory) = path.parent() else {
        return Ok(());
    };
    std::fs::create_dir_all(directory)?;
    let mut pending = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(&mut pending, position)?;
    pending.flush()?;
    pending.as_file().sync_all()?;
    pending.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn open_error(path: &Path, error: &dyn std::error::Error) -> String {
    format!(
        "error: {} — {error}. Check that the file is a readable EPUB and try opening it again.",
        path.display()
    )
}

fn toc(entries: &[ContentsEntry], depth: usize, rows: &mut Vec<TocRow>, targets: &mut Vec<Target>) {
    for entry in entries {
        let index = entry.target.as_ref().map(|target| {
            let index = targets.len();
            targets.push(target.clone());
            index
        });
        rows.push(TocRow {
            label: entry.label.clone(),
            depth,
            index,
        });
        toc(&entry.children, depth + 1, rows, targets);
    }
}

const SHELL_URL: &str = "megillah://localhost/shell";

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let links = proxy.clone();
    let drops = proxy.clone();
    let window = WindowBuilder::new()
        .with_title("Megillah")
        .with_inner_size(tao::dpi::LogicalSize::new(1000, 740))
        .build(&event_loop)?;
    let webview = WebViewBuilder::new()
        .with_custom_protocol("megillah".into(), |_, request| {
            let mut response = wry::http::Response::builder();
            let body: Cow<'static, [u8]> = if request.uri() == SHELL_URL {
                response = response.header("Content-Type", "text/html; charset=utf-8");
                Cow::Borrowed(include_bytes!("shell.html"))
            } else {
                response = response.status(wry::http::StatusCode::NOT_FOUND);
                Cow::Borrowed(b"")
            };
            response.body(body).expect("valid static response")
        })
        .with_url(SHELL_URL)
        .with_ipc_handler(move |request| {
            if request.uri() != SHELL_URL {
                return;
            }
            if let Ok(action) = serde_json::from_str(request.body()) {
                let _ = proxy.send_event(AppEvent::Action(action));
            }
        })
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                let _ = drops.send_event(AppEvent::FileDrop(paths));
            }
            true
        })
        .with_navigation_handler(move |url| {
            if let Some(encoded) = url.strip_prefix(megillah::CHAPTER_LINK_PREFIX) {
                if let Ok(bytes) = URL_SAFE_NO_PAD.decode(encoded) {
                    if let Ok(href) = String::from_utf8(bytes) {
                        let _ = links.send_event(AppEvent::Action(Action::Follow { href }));
                    }
                }
                return false;
            }
            matches!(url.as_str(), SHELL_URL | "about:blank" | "about:srcdoc")
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build(&window)?;
    let mut app = App::new(dirs::data_local_dir().map(|directory| directory.join("megillah")));
    let open_path = std::env::args_os()
        .nth(1)
        .filter(|arg| arg != std::ffi::OsStr::new("open"))
        .or_else(|| std::env::args_os().nth(2));
    if let Some(path) = open_path {
        if let Err(error) = app.open(Path::new(&path)) {
            app.message = open_error(Path::new(&path), error.as_ref());
        }
    }

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(event) => {
                match event {
                    AppEvent::Action(action) => {
                        if !app.update(action) {
                            return;
                        }
                    }
                    AppEvent::FileDrop(paths) => match app.drop_files(&paths) {
                        DropUpdate::Ignored => return,
                        DropUpdate::Reported if app.reading.is_some() => {
                            if let Err(error) = app.show_library_activity(&webview) {
                                eprintln!("Could not display import results: {error}");
                            }
                            return;
                        }
                        DropUpdate::Reported | DropUpdate::Opened => {}
                    },
                }
                if let Some(reading) = &app.reading {
                    window.set_title(&format!("{} — Megillah", reading.title));
                } else {
                    window.set_title("Library — Megillah");
                }
                if let Err(error) = app.show(&webview) {
                    eprintln!("Could not display the chapter: {error}");
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests;
