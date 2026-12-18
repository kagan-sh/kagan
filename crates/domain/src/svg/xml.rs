use std::collections::{HashMap, HashSet};

const XML_URI: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_URI: &str = "http://www.w3.org/2000/xmlns/";
const MAX_DEPTH: usize = 128;

pub(super) struct Document<'a> {
    pub(super) root: Element<'a>,
}

pub(super) struct Element<'a> {
    name: &'a str,
    pub(super) attributes: Vec<Attribute<'a>>,
    children: Vec<Node<'a>>,
}

pub(super) struct Attribute<'a> {
    pub(super) name: &'a str,
    pub(super) value: String,
}

enum Node<'a> {
    Element(Element<'a>),
    Text(String),
}

impl Element<'_> {
    pub(super) fn name(&self) -> &str {
        self.name
    }

    pub(super) fn text(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            if let Node::Text(text) = child {
                out.push_str(text);
            }
        }
        out
    }
}

impl Document<'_> {
    pub(super) fn elements(&self) -> Vec<&Element<'_>> {
        let mut out = Vec::new();
        let mut stack = vec![&self.root];
        while let Some(element) = stack.pop() {
            out.push(element);
            for child in element.children.iter().rev() {
                if let Node::Element(child) = child {
                    stack.push(child);
                }
            }
        }
        out
    }
}

pub(super) fn parse(text: &str) -> Result<Document<'_>, ()> {
    if text.chars().any(|c| !is_xml_char(c)) {
        return Err(());
    }
    let mut parser = Parser { text, pos: 0 };
    parser.skip_misc()?;
    if parser.eof()
        || !parser.starts_with("<")
        || parser.starts_with("</")
        || parser.starts_with("<!")
        || parser.starts_with("<?")
    {
        return Err(());
    }
    let mut namespaces = HashMap::new();
    namespaces.insert("xml".to_owned(), XML_URI.to_owned());
    let root = parser.parse_element(&namespaces, 0)?;
    parser.skip_misc()?;
    if !parser.eof() {
        return Err(());
    }
    Ok(Document { root })
}

struct RawAttribute<'a> {
    name: &'a str,
    value: String,
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn eof(&self) -> bool {
        self.pos >= self.text.len()
    }

    fn bytes(&self) -> &'a [u8] {
        self.text.as_bytes()
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.text[self.pos..].starts_with(prefix)
    }

    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        while self
            .bytes()
            .get(self.pos)
            .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.pos += 1;
        }
        self.pos > start
    }

    fn skip_misc(&mut self) -> Result<(), ()> {
        loop {
            self.skip_ws();
            if self.starts_with("<!--") {
                self.parse_comment()?;
            } else if self.starts_with("<?") {
                self.parse_pi()?;
            } else {
                return Ok(());
            }
        }
    }

    fn parse_name(&mut self) -> Result<&'a str, ()> {
        let rest = &self.text[self.pos..];
        let first = rest.chars().next().ok_or(())?;
        if !is_name_start(first) {
            return Err(());
        }
        let mut end = first.len_utf8();
        for (index, c) in rest.char_indices().skip(1) {
            if is_name_char(c) {
                end = index + c.len_utf8();
            } else {
                break;
            }
        }
        self.pos += end;
        Ok(&self.text[self.pos - end..self.pos])
    }

    fn parse_element(
        &mut self,
        parent: &HashMap<String, String>,
        depth: usize,
    ) -> Result<Element<'a>, ()> {
        if depth > MAX_DEPTH {
            return Err(());
        }
        self.pos += 1;
        let qname = self.parse_name()?;
        let (prefix, local) = split_qname(qname)?;
        let mut raw = Vec::new();
        let mut self_closing = false;
        loop {
            let spaced = self.skip_ws();
            if self.eof() {
                return Err(());
            }
            match self.bytes()[self.pos] {
                b'>' => {
                    self.pos += 1;
                    break;
                }
                b'/' => {
                    self.pos += 1;
                    if self.bytes().get(self.pos) != Some(&b'>') {
                        return Err(());
                    }
                    self.pos += 1;
                    self_closing = true;
                    break;
                }
                _ => {
                    if !spaced {
                        return Err(());
                    }
                    let name = self.parse_name()?;
                    split_qname(name)?;
                    self.skip_ws();
                    if self.bytes().get(self.pos) != Some(&b'=') {
                        return Err(());
                    }
                    self.pos += 1;
                    self.skip_ws();
                    let quote = *self.bytes().get(self.pos).ok_or(())?;
                    if quote != b'"' && quote != b'\'' {
                        return Err(());
                    }
                    self.pos += 1;
                    let start = self.pos;
                    while self
                        .bytes()
                        .get(self.pos)
                        .is_some_and(|byte| *byte != quote)
                    {
                        if self.bytes()[self.pos] == b'<' {
                            return Err(());
                        }
                        self.pos += 1;
                    }
                    if self.eof() {
                        return Err(());
                    }
                    let value = decode_entities(&self.text[start..self.pos], true)?;
                    self.pos += 1;
                    raw.push(RawAttribute { name, value });
                }
            }
        }
        let (namespaces, attributes) = resolve_namespaces(raw, prefix, parent)?;
        let mut children = Vec::new();
        if !self_closing {
            self.parse_children(qname, &namespaces, depth, &mut children)?;
        }
        Ok(Element {
            name: local,
            attributes,
            children,
        })
    }

    fn parse_children(
        &mut self,
        qname: &'a str,
        namespaces: &HashMap<String, String>,
        depth: usize,
        children: &mut Vec<Node<'a>>,
    ) -> Result<(), ()> {
        loop {
            if self.eof() {
                return Err(());
            }
            if self.starts_with("</") {
                self.pos += 2;
                let close = self.parse_name()?;
                self.skip_ws();
                if self.bytes().get(self.pos) != Some(&b'>') || close != qname {
                    return Err(());
                }
                self.pos += 1;
                return Ok(());
            }
            if self.starts_with("<!--") {
                self.parse_comment()?;
                continue;
            }
            if self.starts_with("<![CDATA[") {
                let text = self.parse_cdata()?;
                children.push(Node::Text(text.to_owned()));
                continue;
            }
            if self.starts_with("<?") {
                self.parse_pi()?;
                continue;
            }
            if self.starts_with("<!") {
                return Err(());
            }
            if self.starts_with("<") {
                let child = self.parse_element(namespaces, depth + 1)?;
                children.push(Node::Element(child));
                continue;
            }
            let start = self.pos;
            let end = self.text[start..]
                .find('<')
                .map_or(self.text.len(), |index| start + index);
            let raw = &self.text[start..end];
            if raw.contains("]]>") {
                return Err(());
            }
            let decoded = decode_entities(raw, false)?;
            if !decoded.is_empty() {
                children.push(Node::Text(decoded));
            }
            self.pos = end;
        }
    }

    fn parse_comment(&mut self) -> Result<(), ()> {
        let start = self.pos + 4;
        let end = self.text[start..].find("-->").ok_or(())? + start;
        let body = &self.text[start..end];
        if body.contains("--") || body.ends_with('-') {
            return Err(());
        }
        self.pos = end + 3;
        Ok(())
    }

    fn parse_cdata(&mut self) -> Result<&'a str, ()> {
        let start = self.pos + 9;
        let end = self.text[start..].find("]]>").ok_or(())? + start;
        self.pos = end + 3;
        Ok(&self.text[start..end])
    }

    fn parse_pi(&mut self) -> Result<(), ()> {
        self.pos += 2;
        let _target = self.parse_name()?;
        let end = self.text[self.pos..].find("?>").ok_or(())?;
        self.pos += end + 2;
        Ok(())
    }
}

fn resolve_namespaces<'a>(
    raw: Vec<RawAttribute<'a>>,
    prefix: Option<&str>,
    parent: &HashMap<String, String>,
) -> Result<(HashMap<String, String>, Vec<Attribute<'a>>), ()> {
    let mut namespaces = parent.clone();
    let mut declared: HashSet<String> = HashSet::new();
    for attribute in &raw {
        let (prefix, local) = split_qname(attribute.name)?;
        let value = attribute.value.as_str();
        if prefix.is_none() && local == "xmlns" {
            if value == XML_URI || value == XMLNS_URI || !declared.insert(String::new()) {
                return Err(());
            }
            namespaces.insert(String::new(), value.to_owned());
        } else if prefix == Some("xmlns") {
            if local == "xmlns" {
                return Err(());
            }
            if local == "xml" {
                if value != XML_URI {
                    return Err(());
                }
            } else if value == XML_URI || value == XMLNS_URI {
                return Err(());
            }
            if !declared.insert(local.to_owned()) {
                return Err(());
            }
            if value != XML_URI {
                namespaces.insert(local.to_owned(), value.to_owned());
            }
        }
    }
    if let Some(prefix) = prefix {
        if prefix == "xmlns" {
            return Err(());
        }
        if prefix != "xml" && namespaces.get(prefix).is_none_or(String::is_empty) {
            return Err(());
        }
    }
    let mut attributes = Vec::new();
    let mut seen: HashSet<(Option<String>, &'a str)> = HashSet::new();
    for attribute in raw {
        let (prefix, local) = split_qname(attribute.name)?;
        if (prefix.is_none() && local == "xmlns") || prefix == Some("xmlns") {
            continue;
        }
        let uri = match prefix {
            None => None,
            Some("xml") => Some(XML_URI.to_owned()),
            Some(prefix) => Some(
                namespaces
                    .get(prefix)
                    .filter(|value| !value.is_empty())
                    .ok_or(())?
                    .clone(),
            ),
        };
        if !seen.insert((uri, local)) {
            return Err(());
        }
        attributes.push(Attribute {
            name: local,
            value: attribute.value,
        });
    }
    Ok((namespaces, attributes))
}

fn split_qname(name: &str) -> Result<(Option<&str>, &str), ()> {
    let Some(index) = name.find(':') else {
        valid_name(name)?;
        return Ok((None, name));
    };
    let prefix = &name[..index];
    let local = &name[index + 1..];
    if prefix.is_empty() || local.is_empty() || local.contains(':') {
        return Err(());
    }
    valid_name(prefix)?;
    valid_name(local)?;
    Ok((Some(prefix), local))
}

fn valid_name(name: &str) -> Result<(), ()> {
    let mut chars = name.chars();
    let first = chars.next().ok_or(())?;
    if !is_name_start(first) || !chars.all(is_name_char) {
        return Err(());
    }
    Ok(())
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '_' | ':') || (!c.is_ascii() && c.is_alphabetic())
}

fn is_name_char(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || matches!(c, '-' | '.')
}

fn is_xml_char(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{A}' | '\u{D}' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

fn decode_entities(raw: &str, attribute: bool) -> Result<String, ()> {
    let mut out = String::with_capacity(raw.len());
    let mut at = 0;
    while let Some(offset) = raw[at..].find('&') {
        let start = at + offset;
        push_literal(&mut out, &raw[at..start], attribute);
        let end = raw[start + 1..].find(';').ok_or(())? + start + 1;
        out.push(parse_entity(&raw[start + 1..end])?);
        at = end + 1;
    }
    push_literal(&mut out, &raw[at..], attribute);
    Ok(out)
}

fn push_literal(out: &mut String, text: &str, attribute: bool) {
    if !attribute {
        out.push_str(text);
        return;
    }
    for c in text.chars() {
        out.push(if matches!(c, '\t' | '\n' | '\r') {
            ' '
        } else {
            c
        });
    }
}

fn parse_entity(entity: &str) -> Result<char, ()> {
    match entity {
        "amp" => return Ok('&'),
        "lt" => return Ok('<'),
        "gt" => return Ok('>'),
        "quot" => return Ok('"'),
        "apos" => return Ok('\''),
        _ => {}
    }
    let digits = entity.strip_prefix('#').ok_or(())?;
    let code = if let Some(hex) = digits.strip_prefix(['x', 'X']) {
        if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(());
        }
        u32::from_str_radix(hex, 16).map_err(|_| ())?
    } else {
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(());
        }
        digits.parse::<u32>().map_err(|_| ())?
    };
    let c = char::from_u32(code).ok_or(())?;
    if !is_xml_char(c) {
        return Err(());
    }
    Ok(c)
}
