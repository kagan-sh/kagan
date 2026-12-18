use std::ops::Range;

use unicode_bidi::{BidiClass, bidi_class};

#[derive(Clone, Copy)]
enum CharacterKind {
    Word,
    Whitespace,
    Newline,
    Other,
}

impl From<char> for CharacterKind {
    fn from(character: char) -> Self {
        if is_word_character(character) {
            Self::Word
        } else if matches!(character, '\n' | '\r') {
            Self::Newline
        } else if character.is_whitespace() {
            Self::Whitespace
        } else {
            Self::Other
        }
    }
}

/// Scripts are listed one by one rather than taken from `char::is_alphanumeric`,
/// which would also join runs of CJK ideographs that have no spaces to break on.
pub(crate) fn is_word_character(character: char) -> bool {
    character == '_'
        || character.is_ascii_alphanumeric()
        || matches!(character, '\u{00C0}'..='\u{024F}' | '\u{0400}'..='\u{04FF}' | '\u{1E00}'..='\u{1EFF}' | '\u{0300}'..='\u{036F}')
        || is_hebrew_or_arabic_word_character(character)
        || is_greek_word_character(character)
        || is_devanagari_word_character(character)
        // Hangul jamo, compatibility jamo and syllables. Korean separates words with spaces.
        || matches!(character, '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{AC00}'..='\u{D7A3}')
}

/// Letters, digits and combining marks (niqqud, harakat) of the Hebrew and Arabic
/// blocks. Their punctuation and symbols, such as `،` and `؟`, still break words.
fn is_hebrew_or_arabic_word_character(character: char) -> bool {
    matches!(
        character,
        '\u{0590}'..='\u{05FF}' // Hebrew
            | '\u{0600}'..='\u{06FF}' // Arabic
            | '\u{0750}'..='\u{077F}' // Arabic Supplement
            | '\u{0870}'..='\u{08FF}' // Arabic Extended-B, Arabic Extended-A
            | '\u{FB1D}'..='\u{FB4F}' // Hebrew presentation forms
            | '\u{FB50}'..='\u{FDFF}' // Arabic Presentation Forms-A
            | '\u{FE70}'..='\u{FEFF}' // Arabic Presentation Forms-B
            | '\u{10EC0}'..='\u{10EFF}' // Arabic Extended-C
    ) && (character.is_alphanumeric() || bidi_class(character) == BidiClass::NSM)
}

/// Letters, digits and combining marks of the Greek and Greek Extended blocks.
/// Their punctuation, such as the Greek question mark `;`, still breaks words.
fn is_greek_word_character(character: char) -> bool {
    matches!(character, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}')
        && (character.is_alphanumeric() || bidi_class(character) == BidiClass::NSM)
}

/// Letters, digits and marks of the Devanagari block. Its punctuation, such
/// as the danda `।`, still breaks words.
fn is_devanagari_word_character(character: char) -> bool {
    matches!(character, '\u{0900}'..='\u{097F}')
        && (character.is_alphanumeric()
            || bidi_class(character) == BidiClass::NSM
            // Spacing vowel signs (Mc), such as `ा` and `ि`, belong to the
            // word too, but they are neither alphanumeric nor non-spacing.
            || matches!(character, '\u{0903}' | '\u{093B}' | '\u{093E}'..='\u{0940}' | '\u{0949}'..='\u{094C}' | '\u{094E}'..='\u{094F}'))
}

pub(crate) fn word_range_from_chars(
    offset: usize,
    character: char,
    previous: impl Iterator<Item = char>,
    following: impl Iterator<Item = char>,
) -> Range<usize> {
    let kind = CharacterKind::from(character);
    let connects = |next| {
        matches!(
            (kind, CharacterKind::from(next)),
            (CharacterKind::Word, CharacterKind::Word)
                | (CharacterKind::Whitespace, CharacterKind::Whitespace)
        )
    };
    let start = previous
        .take(128)
        .take_while(|character| connects(*character))
        .fold(offset, |offset, character| offset - character.len_utf8());
    let end = following
        .take(128)
        .take_while(|character| connects(*character))
        .fold(offset + character.len_utf8(), |offset, character| {
            offset + character.len_utf8()
        });
    start..end
}

pub(crate) fn word_range_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let mut offset = clip_offset_left(text, offset);
    if offset == text.len() {
        // A click past the last character, as on a Latin word or number that
        // ends a right-to-left paragraph, selects the word ending there.
        let last = text
            .chars()
            .next_back()
            .filter(|c| !matches!(c, '\n' | '\r'))?;
        offset -= last.len_utf8();
    }
    let character = text[offset..].chars().next()?;
    let end = offset + character.len_utf8();
    Some(word_range_from_chars(
        offset,
        character,
        text[..offset].chars().rev(),
        text[end..].chars(),
    ))
}

pub(crate) fn line_range_at(text: &str, offset: usize) -> Range<usize> {
    let offset = clip_offset_left(text, offset);
    let start = text[..offset].rfind('\n').map_or(0, |newline| newline + 1);
    let end = text[offset..]
        .find('\n')
        .map_or(text.len(), |newline| offset + newline);
    start..end
}

fn clip_offset_left(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}
