use std::ops::Range;

/// The screen as cells, at the rows on screen and the place the person scrolled to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    pub lines: Vec<Vec<Cell>>,
    pub cursor: Option<GridCursor>,
    /// Arrow keys send `ESC O` instead of `ESC [`.
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub mouse: Option<Mouse>,
    /// The selected columns of each line: (line, columns).
    pub selection: Vec<(usize, Range<usize>)>,
    /// Whether each line goes on in the next one, because the terminal wrapped it.
    pub wrapped: Vec<bool>,
    /// Links the program set on its text (OSC 8): (line, columns, uri).
    pub hyperlinks: Vec<(usize, Range<usize>, String)>,
    /// Rows the view is scrolled back into history.
    pub display_offset: usize,
    /// Lines kept above the screen.
    pub history_size: usize,
    /// Screen version this grid was built from.
    pub version: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridCursor {
    pub line: usize,
    pub column: usize,
}

/// The mouse reports a program asked for. `sgr` is the wire form (1006); without it, the legacy one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub motion: Motion,
    pub sgr: bool,
}

/// Which mouse movements a program wants: none but clicks, moves while a button is held, or all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Click,
    Drag,
    All,
}

/// One column. The column after a wide character holds a space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
    pub zerowidth: ZeroWidth,
    pub fg: GridColor,
    pub bg: GridColor,
    pub weight: Weight,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

/// Zero-width characters that follow a cell's character.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZeroWidth(Option<Box<ZeroWidthChars>>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct ZeroWidthChars(Box<[char]>);

impl ZeroWidth {
    /// Number of zero-width characters.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |chars| chars.0.len())
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// The zero-width characters.
    #[must_use]
    pub fn as_slice(&self) -> &[char] {
        self.0.as_ref().map_or(&[], |chars| &chars.0)
    }

    /// Iterates the zero-width characters.
    pub fn iter(&self) -> impl Iterator<Item = char> + '_ {
        self.as_slice().iter().copied()
    }
}

impl From<&[char]> for ZeroWidth {
    fn from(chars: &[char]) -> Self {
        if chars.is_empty() {
            Self::default()
        } else {
            Self(Some(Box::new(ZeroWidthChars(chars.into()))))
        }
    }
}

impl From<Vec<char>> for ZeroWidth {
    fn from(chars: Vec<char>) -> Self {
        if chars.is_empty() {
            Self::default()
        } else {
            Self(Some(Box::new(ZeroWidthChars(chars.into_boxed_slice()))))
        }
    }
}

/// Inverse video is already applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridColor {
    Foreground,
    Background,
    /// One of the 16 ANSI colors. The client colors it from its theme.
    Ansi(Ansi),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ansi {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
}

impl Ansi {
    pub const ALL: [Self; 16] = [
        Self::Black,
        Self::Red,
        Self::Green,
        Self::Yellow,
        Self::Blue,
        Self::Magenta,
        Self::Cyan,
        Self::White,
        Self::BrightBlack,
        Self::BrightRed,
        Self::BrightGreen,
        Self::BrightYellow,
        Self::BrightBlue,
        Self::BrightMagenta,
        Self::BrightCyan,
        Self::BrightWhite,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Normal,
    Bold,
    Dim,
}

/// The http and https links in `text`, as byte ranges. A link stops at whitespace, a quote or an
/// angle bracket, and leaves out trailing punctuation and closing brackets it did not open.
#[must_use]
pub fn links(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = scheme(&text[from..]).map(|at| from + at) {
        let rest = &text[start..];
        let length = rest
            .find(|c: char| c.is_whitespace() || c.is_control() || "\"'<>`".contains(c))
            .unwrap_or(rest.len());
        let end = start + trimmed(&rest[..length]);
        if text[start..end]
            .split_once("://")
            .is_some_and(|(_, host)| !host.is_empty())
        {
            found.push(start..end);
        }
        from = end.max(start + 1);
    }
    found
}

const HTTP: &str = "http://";
const HTTPS: &str = "https://";
const MAILTO: &str = "mailto:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkScheme {
    Blocked,
    Web,
    Mail,
}

/// The scheme of a link the program or text named.
#[must_use]
pub fn link_scheme(uri: &str) -> LinkScheme {
    if uri.starts_with(HTTP) || uri.starts_with(HTTPS) {
        LinkScheme::Web
    } else if uri.starts_with(MAILTO) {
        LinkScheme::Mail
    } else {
        LinkScheme::Blocked
    }
}

fn scheme(text: &str) -> Option<usize> {
    [text.find(HTTP), text.find(HTTPS)]
        .into_iter()
        .flatten()
        .min()
}

fn trimmed(link: &str) -> usize {
    let mut end = link.len();
    while let Some(last) = link[..end].chars().next_back() {
        let open = match last {
            ')' => '(',
            ']' => '[',
            '}' => '{',
            '.' | ',' | ':' | ';' | '!' | '?' => {
                end -= 1;
                continue;
            }
            _ => break,
        };
        let text = &link[..end];
        if text.matches(open).count() >= text.matches(last).count() {
            break;
        }
        end -= 1;
    }
    end
}

impl Grid {
    /// The link under a cell: the program's own http, https or mailto hyperlink there, or an http
    /// or https link in the text, followed across rows the terminal wrapped.
    #[must_use]
    pub fn link_at(&self, line: usize, column: usize) -> Option<String> {
        if let Some((_, _, uri)) = self
            .hyperlinks
            .iter()
            .find(|(row, columns, _)| *row == line && columns.contains(&column))
        {
            return (link_scheme(uri) != LinkScheme::Blocked).then(|| uri.clone());
        }
        let wraps = |row: usize| self.wrapped.get(row).copied().unwrap_or(false);
        let mut row = line;
        while row > 0 && wraps(row - 1) {
            row -= 1;
        }
        let mut text = String::new();
        let mut at = None;
        loop {
            for (index, cell) in self.lines.get(row)?.iter().enumerate() {
                if (row, index) == (line, column) {
                    at = Some(text.len());
                }
                text.push(cell.c);
            }
            if !wraps(row) {
                break;
            }
            row += 1;
        }
        let at = at?;
        links(&text)
            .into_iter()
            .find(|range| range.contains(&at))
            .map(|range| text[range].to_owned())
    }
}

#[cfg(test)]
#[path = "grid_test.rs"]
mod tests;
