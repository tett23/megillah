use crate::{
    Book, Error, ErrorKind, Position, RenderSettings, RenderedChapter, Target, render_chapter,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resume {
    Restored,
    DifferentEdition,
    InvalidPosition,
}

/// Host-neutral navigation and presentation state for a book.
pub struct Reader {
    book: Book,
    position: Position,
    history: Vec<Position>,
    settings: RenderSettings,
}

impl Reader {
    pub fn new(book: Book) -> Self {
        let position = Position {
            sha256: book.sha256().to_owned(),
            spine_index: 0,
            element_id: None,
            utf8_offset: 0,
        };
        Self {
            book,
            position,
            history: Vec::new(),
            settings: RenderSettings::default(),
        }
    }

    pub fn book(&self) -> &Book {
        &self.book
    }

    pub fn position(&self) -> &Position {
        &self.position
    }

    pub fn settings(&self) -> RenderSettings {
        self.settings
    }

    pub fn set_settings(&mut self, mut settings: RenderSettings) {
        settings.font_size = settings.font_size.clamp(10, 48);
        self.settings = settings;
    }

    pub fn render(&self) -> Result<RenderedChapter, Error> {
        render_chapter(&self.book, self.position.spine_index, self.settings)
    }

    /// Returns a self-contained chapter document for a script-disabled frame.
    pub fn document(&self) -> Result<String, Error> {
        chapter_document(&self.book, self.position.spine_index, self.settings)
    }

    pub fn follow(&mut self, href: &str) -> Result<(), Error> {
        let (base, _) = self.book.source(self.position.spine_index)?;
        let target = self.book.resolve(base, href)?;
        self.open_target(target)
    }

    pub fn open_target(&mut self, target: Target) -> Result<(), Error> {
        let index = (0..self.book.chapter_count())
            .find(|&index| {
                self.book.chapter_path(index) == Some(target.path.as_str())
                    || self.book.effective_path(index) == Some(target.path.as_str())
            })
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::Unsupported,
                    &target.path,
                    "target is outside the reading order",
                )
            })?;
        self.go(index, target.fragment)
    }

    pub fn step(&mut self, direction: isize) -> Result<(), Error> {
        let index = self
            .position
            .spine_index
            .checked_add_signed(direction)
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::Missing,
                    "",
                    "chapter is outside the reading order",
                )
            })?;
        self.go(index, None)
    }

    pub fn can_back(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn back(&mut self) -> bool {
        let Some(position) = self.history.pop() else {
            return false;
        };
        self.position = position;
        true
    }

    pub fn restore(&mut self, saved: &Position) -> Resume {
        if self.book.sha256() != saved.sha256 {
            return Resume::DifferentEdition;
        }
        if !self.valid_position(saved) {
            return Resume::InvalidPosition;
        }
        self.position = saved.clone();
        self.history.clear();
        Resume::Restored
    }

    pub fn record_position(&mut self, element_id: Option<&str>, utf8_offset: usize) -> bool {
        let position = Position {
            sha256: self.book.sha256().to_owned(),
            spine_index: self.position.spine_index,
            element_id: element_id.map(str::to_owned),
            utf8_offset,
        };
        if self.position == position || !self.valid_position(&position) {
            return false;
        }
        self.position = position;
        true
    }

    fn go(&mut self, spine_index: usize, element_id: Option<String>) -> Result<(), Error> {
        let path = self.book.chapter_path(spine_index).ok_or_else(|| {
            Error::new(
                ErrorKind::Missing,
                "",
                "chapter is outside the reading order",
            )
        })?;
        let next = Position {
            sha256: self.book.sha256().to_owned(),
            spine_index,
            element_id,
            utf8_offset: 0,
        };
        if !self.valid_position(&next) {
            return Err(Error::new(
                ErrorKind::Missing,
                path,
                "chapter fragment is unavailable",
            ));
        }
        render_chapter(&self.book, spine_index, self.settings)?;
        if self.position != next {
            let previous = std::mem::replace(&mut self.position, next);
            self.history.push(previous);
        }
        Ok(())
    }

    fn valid_position(&self, position: &Position) -> bool {
        valid_position(
            &self.book,
            position.spine_index,
            position.element_id.as_deref(),
            position.utf8_offset,
        )
        .unwrap_or(false)
    }
}

pub(crate) fn chapter_document(
    book: &Book,
    spine_index: usize,
    settings: RenderSettings,
) -> Result<String, Error> {
    let chapter = render_chapter(book, spine_index, settings)?;
    let style = chapter.style.replace('<', "\\3c ");
    let writing_mode = if settings.vertical {
        "vertical-rl"
    } else {
        "horizontal-tb"
    };
    Ok(format!(
        concat!(
            "<!doctype html><html><head><meta charset=\"utf-8\">",
            "<meta http-equiv=\"Content-Security-Policy\" content=\"",
            "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; ",
            "base-uri 'none'; form-action 'none'; object-src 'none'\">",
            "<style>",
            "html{{color-scheme:light dark}}",
            "body{{margin:clamp(16px,4vw,48px);writing-mode:{writing_mode};font-size:{size}px;line-height:1.65}}",
            ".megillah-chapter img{{max-inline-size:100%;block-size:auto}}",
            "{style}</style></head><body>",
            "<main>{body}</main></body></html>"
        ),
        writing_mode = writing_mode,
        style = style,
        size = settings.font_size,
        body = chapter.body,
    ))
}

pub(crate) fn valid_position(
    book: &Book,
    spine_index: usize,
    element_id: Option<&str>,
    mut offset: usize,
) -> Result<bool, Error> {
    let (path, source) = book.source(spine_index)?;
    let document = crate::package::parse_xml(source, path)?;
    let root = document.root_element();
    let element = match element_id {
        Some(id) => root
            .descendants()
            .find(|node| node.is_element() && node.attribute("id") == Some(id)),
        None => Some(
            root.children()
                .find(|node| node.has_tag_name(("http://www.w3.org/1999/xhtml", "body")))
                .unwrap_or(root),
        ),
    };
    let Some(element) = element else {
        return Ok(false);
    };
    for text in element
        .descendants()
        .filter(|node| node.is_text())
        .filter_map(|node| node.text())
    {
        if offset <= text.len() {
            return Ok(text.is_char_boundary(offset));
        }
        offset -= text.len();
    }
    Ok(offset == 0)
}
