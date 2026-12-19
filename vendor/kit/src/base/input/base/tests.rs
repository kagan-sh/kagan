use super::*;

#[test]
fn capture_refuses_oversized_grapheme() {
    let mut text = String::from("a");
    for _ in 0..128 {
        text.push('\u{0301}');
    }
    assert!(text.len() > usize::from(u8::MAX));
    assert_eq!(text.graphemes(true).count(), 1);
    assert!(A11yTextRuns::capture(&text, None, 1.0, |_| None).is_none());
}

#[test]
fn capture_chunks_long_lines_at_u8_max() {
    let text = "a ".repeat(130);
    let runs = A11yTextRuns::capture(&text, None, 1.0, |_| None).expect("captured");
    assert_eq!(runs.runs.len(), 2);
    let [first, second] = runs.runs.as_slice() else {
        unreachable!();
    };
    assert_eq!(first.start, 0);
    assert_eq!(first.len(), RUN_CHARACTERS);
    assert_eq!(first.character_lengths, vec![1; RUN_CHARACTERS]);
    assert_eq!(first.word_starts, (2..=254).step_by(2).collect::<Vec<u8>>());
    assert!(first.continues);
    assert_eq!(second.start, RUN_CHARACTERS);
    assert_eq!(second.len(), 5);
    assert_eq!(second.character_lengths, vec![1; 5]);
    assert_eq!(second.word_starts, vec![1, 3]);
    assert!(!second.continues);
    assert_eq!(first.text, "a ".repeat(127) + "a");
    assert_eq!(second.text, " a a ");
}
