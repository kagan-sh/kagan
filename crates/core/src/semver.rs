use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// A semantic version: `major.minor.patch[-prerelease][+build]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pre: String,
    build: String,
}

impl Version {
    #[must_use]
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
            pre: String::new(),
            build: String::new(),
        }
    }

    /// Parses a semantic version.
    ///
    /// # Errors
    ///
    /// The text does not follow `SemVer` 2.0.0 syntax.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let (without_build, build) = match text.split_once('+') {
            Some((version, build)) => {
                validate_identifiers(build, false)?;
                (version, build)
            }
            None => (text, ""),
        };
        let (core, pre) = match without_build.split_once('-') {
            Some((core, pre)) => {
                validate_identifiers(pre, true)?;
                (core, pre)
            }
            None => (without_build, ""),
        };
        let mut parts = core.split('.');
        let major = numeric_part(parts.next())?;
        let minor = numeric_part(parts.next())?;
        let patch = numeric_part(parts.next())?;
        if parts.next().is_some() {
            return Err(Error::new("unexpected text after the patch version"));
        }
        Ok(Self {
            major,
            minor,
            patch,
            pre: pre.to_owned(),
            build: build.to_owned(),
        })
    }

    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    fn precedence(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| compare_prerelease(&self.pre, &other.pre))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.precedence(other)
            .then_with(|| self.build.cmp(&other.build))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(formatter, "-{}", self.pre)?;
        }
        if !self.build.is_empty() {
            write!(formatter, "+{}", self.build)?;
        }
        Ok(())
    }
}

impl FromStr for Version {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// A `SemVer` version requirement: comma-separated comparators such as `>=1.2.3, <2.0.0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReq {
    comparators: Vec<Comparator>,
}

impl VersionReq {
    /// Parses a version requirement such as `>=0.1.0`, `^1.2`, or `*`.
    ///
    /// # Errors
    ///
    /// A comparator is malformed.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::new("empty version requirement"));
        }
        if matches!(text, "*" | "x" | "X") {
            return Ok(Self {
                comparators: Vec::new(),
            });
        }
        let comparators = text
            .split(',')
            .map(parse_comparator)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { comparators })
    }

    #[must_use]
    pub fn matches(&self, version: &Version) -> bool {
        if !self.comparators.iter().all(|item| item.matches(version)) {
            return false;
        }
        !version.is_prerelease()
            || self
                .comparators
                .iter()
                .any(|item| item.pre_compatible(version))
    }
}

impl FromStr for VersionReq {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.comparators.is_empty() {
            return formatter.write_str("*");
        }
        for (index, comparator) in self.comparators.iter().enumerate() {
            if index > 0 {
                formatter.write_str(", ")?;
            }
            comparator.fmt(formatter)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Exact,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Tilde,
    Caret,
    Wildcard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Comparator {
    op: Op,
    major: u64,
    minor: Option<u64>,
    patch: Option<u64>,
    pre: String,
}

impl Comparator {
    fn matches(&self, version: &Version) -> bool {
        match self.op {
            Op::Exact | Op::Wildcard => self.exact(version),
            Op::Greater => self.greater(version),
            Op::GreaterEq => self.exact(version) || self.greater(version),
            Op::Less => self.less(version),
            Op::LessEq => self.exact(version) || self.less(version),
            Op::Tilde => self.tilde(version),
            Op::Caret => self.caret(version),
        }
    }

    fn exact(&self, version: &Version) -> bool {
        version.major == self.major
            && self.minor.is_none_or(|minor| version.minor == minor)
            && self.patch.is_none_or(|patch| version.patch == patch)
            && version.pre == self.pre
    }

    fn greater(&self, version: &Version) -> bool {
        if version.major != self.major {
            return version.major > self.major;
        }
        let Some(minor) = self.minor else {
            return false;
        };
        if version.minor != minor {
            return version.minor > minor;
        }
        let Some(patch) = self.patch else {
            return false;
        };
        if version.patch != patch {
            return version.patch > patch;
        }
        compare_prerelease(&version.pre, &self.pre) == Ordering::Greater
    }

    fn less(&self, version: &Version) -> bool {
        if version.major != self.major {
            return version.major < self.major;
        }
        if let Some(minor) = self.minor {
            if version.minor != minor {
                return version.minor < minor;
            }
        } else {
            return false;
        }
        if let Some(patch) = self.patch {
            if version.patch != patch {
                return version.patch < patch;
            }
        } else {
            return false;
        }
        compare_prerelease(&version.pre, &self.pre) == Ordering::Less
    }

    fn tilde(&self, version: &Version) -> bool {
        if version.major != self.major {
            return false;
        }
        if self.minor.is_some_and(|minor| version.minor != minor) {
            return false;
        }
        if let Some(patch) = self.patch
            && version.patch != patch
        {
            return version.patch > patch;
        }
        compare_prerelease(&version.pre, &self.pre) != Ordering::Less
    }

    fn caret(&self, version: &Version) -> bool {
        if version.major != self.major {
            return false;
        }
        let Some(minor) = self.minor else {
            return true;
        };
        let Some(patch) = self.patch else {
            return if self.major > 0 {
                version.minor >= minor
            } else {
                version.minor == minor
            };
        };
        if self.major > 0 {
            if version.minor != minor {
                return version.minor > minor;
            }
            if version.patch != patch {
                return version.patch > patch;
            }
        } else if minor > 0 {
            if version.minor != minor || version.patch != patch {
                return version.minor == minor && version.patch > patch;
            }
        } else if version.minor != minor || version.patch != patch {
            return false;
        }
        compare_prerelease(&version.pre, &self.pre) != Ordering::Less
    }

    fn pre_compatible(&self, version: &Version) -> bool {
        self.major == version.major
            && self.minor == Some(version.minor)
            && self.patch == Some(version.patch)
            && !self.pre.is_empty()
    }
}

impl fmt::Display for Comparator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let op = match self.op {
            Op::Exact => "=",
            Op::Greater => ">",
            Op::GreaterEq => ">=",
            Op::Less => "<",
            Op::LessEq => "<=",
            Op::Tilde => "~",
            Op::Caret => "^",
            Op::Wildcard => "",
        };
        formatter.write_str(op)?;
        write!(formatter, "{}", self.major)?;
        if let Some(minor) = self.minor {
            write!(formatter, ".{minor}")?;
            if let Some(patch) = self.patch {
                write!(formatter, ".{patch}")?;
                if !self.pre.is_empty() {
                    write!(formatter, "-{}", self.pre)?;
                }
            } else if self.op == Op::Wildcard {
                formatter.write_str(".*")?;
            }
        } else if self.op == Op::Wildcard {
            formatter.write_str(".*")?;
        }
        Ok(())
    }
}

fn parse_comparator(text: &str) -> Result<Comparator, Error> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Error::new("empty comparator"));
    }
    let (op, default_op, rest) = if let Some(rest) = text.strip_prefix(">=") {
        (Op::GreaterEq, false, rest)
    } else if let Some(rest) = text.strip_prefix('>') {
        (Op::Greater, false, rest)
    } else if let Some(rest) = text.strip_prefix("<=") {
        (Op::LessEq, false, rest)
    } else if let Some(rest) = text.strip_prefix('<') {
        (Op::Less, false, rest)
    } else if let Some(rest) = text.strip_prefix('=') {
        (Op::Exact, false, rest)
    } else if let Some(rest) = text.strip_prefix('~') {
        (Op::Tilde, false, rest)
    } else if let Some(rest) = text.strip_prefix('^') {
        (Op::Caret, false, rest)
    } else {
        (Op::Caret, true, text)
    };
    let mut op = op;
    let mut text = rest.trim_start();
    let (major, rest) = take_number(text)?;
    text = rest;
    let mut wildcard = false;
    let mut minor = None;
    if let Some(rest) = text.strip_prefix('.') {
        if let Some(rest) = strip_wildcard(rest) {
            wildcard = true;
            if default_op {
                op = Op::Wildcard;
            }
            text = rest;
        } else {
            let (value, rest) = take_number(rest)?;
            minor = Some(value);
            text = rest;
        }
    }
    let mut patch = None;
    if let Some(rest) = text.strip_prefix('.') {
        if let Some(rest) = strip_wildcard(rest) {
            if default_op {
                op = Op::Wildcard;
            }
            text = rest;
        } else if wildcard {
            return Err(Error::new("unexpected text after wildcard"));
        } else {
            let (value, rest) = take_number(rest)?;
            patch = Some(value);
            text = rest;
        }
    }
    let mut pre = String::new();
    if patch.is_some()
        && let Some(rest) = text.strip_prefix('-')
    {
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
            .unwrap_or(rest.len());
        let (value, rest) = rest.split_at(end);
        validate_identifiers(value, true)?;
        value.clone_into(&mut pre);
        text = rest;
    }
    if patch.is_some()
        && let Some(rest) = text.strip_prefix('+')
    {
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
            .unwrap_or(rest.len());
        let (value, rest) = rest.split_at(end);
        validate_identifiers(value, false)?;
        text = rest;
    }
    if !text.trim().is_empty() {
        return Err(Error::new("unexpected text after version requirement"));
    }
    Ok(Comparator {
        op,
        major,
        minor,
        patch,
        pre,
    })
}

fn strip_wildcard(text: &str) -> Option<&str> {
    text.strip_prefix('*')
        .or_else(|| text.strip_prefix('x'))
        .or_else(|| text.strip_prefix('X'))
}

fn take_number(text: &str) -> Result<(u64, &str), Error> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    if end == 0 {
        return Err(Error::new("expected a number"));
    }
    let (digits, rest) = text.split_at(end);
    if digits.len() > 1 && digits.starts_with('0') {
        return Err(Error::new("leading zero in version number"));
    }
    let value = digits
        .parse()
        .map_err(|_| Error::new("version number overflows"))?;
    Ok((value, rest))
}

fn numeric_part(text: Option<&str>) -> Result<u64, Error> {
    let text = text.ok_or_else(|| Error::new("version needs major, minor and patch"))?;
    take_number(text).map(|(value, rest)| {
        if rest.is_empty() {
            Ok(value)
        } else {
            Err(Error::new("unexpected character in version number"))
        }
    })?
}

fn validate_identifiers(text: &str, prerelease: bool) -> Result<(), Error> {
    if text.is_empty() {
        return Err(Error::new("empty identifier"));
    }
    for identifier in text.split('.') {
        if identifier.is_empty() {
            return Err(Error::new("empty identifier"));
        }
        if !identifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(Error::new("invalid identifier character"));
        }
        if prerelease
            && identifier.len() > 1
            && identifier.bytes().all(|byte| byte.is_ascii_digit())
            && identifier.starts_with('0')
        {
            return Err(Error::new("leading zero in prerelease identifier"));
        }
    }
    Ok(())
}

fn compare_prerelease(left: &str, right: &str) -> Ordering {
    if left.is_empty() && right.is_empty() {
        return Ordering::Equal;
    }
    if left.is_empty() {
        return Ordering::Greater;
    }
    if right.is_empty() {
        return Ordering::Less;
    }
    let mut left = left.split('.');
    let mut right = right.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a), Some(b)) => {
                let a_number = a.bytes().all(|byte| byte.is_ascii_digit());
                let b_number = b.bytes().all(|byte| byte.is_ascii_digit());
                let order = match (a_number, b_number) {
                    (true, true) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => a.cmp(b),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "semver_test.rs"]
mod tests;
