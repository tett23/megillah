use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use megillah::{ContentsEntry, Limits, Position, Reader, RenderSettings, Resume, Target};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{NewWindowResponse, WebView, WebViewBuilder};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Action {
    Ready,
    Open,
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
        element_id: Option<String>,
        utf8_offset: usize,
    },
}

#[derive(Serialize)]
struct TocRow {
    label: String,
    depth: usize,
    index: Option<usize>,
}

#[derive(Serialize)]
struct View {
    document: Option<String>,
    current: Option<Position>,
    contents: Vec<TocRow>,
    vertical: bool,
    font_size: u16,
    can_back: bool,
    can_previous: bool,
    can_next: bool,
    message: String,
}

#[derive(Default)]
struct App {
    reader: Option<Reader>,
    position_file: Option<PathBuf>,
    title: Option<String>,
    message: String,
}

impl App {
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

        let position_file = dirs::data_local_dir().map(|directory| {
            let key = Sha256::digest(path.as_os_str().as_encoded_bytes());
            directory.join("megillah").join(format!("{key:x}.json"))
        });
        if let Some(saved) = position_file
            .as_deref()
            .and_then(|file| std::fs::read(file).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
        {
            if reader.restore(&saved) == Resume::DifferentEdition {
                self.message =
                    "The book changed. The saved position belongs to an earlier edition.".into();
            }
        }
        self.reader = Some(reader);
        self.position_file = position_file;
        self.title = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        let (Some(reader), Some(path)) = (&self.reader, &self.position_file) else {
            return Ok(());
        };
        let Some(directory) = path.parent() else {
            return Ok(());
        };
        std::fs::create_dir_all(directory)?;
        let pending = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending)?;
        let transaction = (|| {
            serde_json::to_writer(&mut file, reader.position())?;
            file.flush()?;
            file.sync_all()?;
            std::fs::rename(&pending, path)
        })();
        if transaction.is_err() {
            let _ = std::fs::remove_file(&pending);
        }
        transaction
    }

    fn update(&mut self, action: Action) -> bool {
        if matches!(action, Action::Ready) {
            return true;
        }
        self.message.clear();
        if matches!(action, Action::Open) {
            if let Some(file) = rfd::FileDialog::new()
                .add_filter("EPUB", &["epub"])
                .pick_file()
            {
                if let Err(error) = self.open(&file) {
                    self.message = error.to_string();
                }
            }
            return true;
        }
        let Some(reader) = &mut self.reader else {
            return false;
        };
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
            Action::Step { .. } => return false,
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
                element_id,
                utf8_offset,
            } => {
                if reader.record_position(element_id.as_deref(), utf8_offset) {
                    if let Err(error) = self.save() {
                        eprintln!("Could not save the reading position: {error}");
                    }
                }
                return false;
            }
            Action::Ready | Action::Open => unreachable!(),
        };
        if let Err(error) = result {
            self.message = error.to_string();
        } else if let Err(error) = self.save() {
            self.message = format!("Could not save the reading position: {error}");
        }
        true
    }

    fn show(&self, webview: &WebView) -> Result<(), Box<dyn std::error::Error>> {
        let defaults = RenderSettings::default();
        let mut view = View {
            document: None,
            current: None,
            contents: Vec::new(),
            vertical: defaults.vertical,
            font_size: defaults.font_size,
            can_back: false,
            can_previous: false,
            can_next: false,
            message: self.message.clone(),
        };
        if let Some(reader) = &self.reader {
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
    let event_loop = EventLoopBuilder::<Action>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let links = proxy.clone();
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
                let _ = proxy.send_event(action);
            }
        })
        .with_navigation_handler(move |url| {
            if let Some(encoded) = url.strip_prefix(megillah::CHAPTER_LINK_PREFIX) {
                if let Ok(bytes) = URL_SAFE_NO_PAD.decode(encoded) {
                    if let Ok(href) = String::from_utf8(bytes) {
                        let _ = links.send_event(Action::Follow { href });
                    }
                }
                return false;
            }
            matches!(url.as_str(), SHELL_URL | "about:blank" | "about:srcdoc")
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build(&window)?;
    let mut app = App::default();
    if let Some(path) = std::env::args_os().nth(1) {
        if let Err(error) = app.open(Path::new(&path)) {
            app.message = error.to_string();
        }
    }

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(action) => {
                if !app.update(action) {
                    return;
                }
                if let Some(title) = &app.title {
                    window.set_title(&format!("{title} — Megillah"));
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
