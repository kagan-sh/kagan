use std::ops::Range;

use crate::Grid;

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
mod tests;
