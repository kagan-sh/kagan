use super::bare_ids;

#[test]
fn a_bare_id_is_found_and_a_word_ending_in_one_is_not() {
    assert_eq!(bare_ids("continue thr_abc here"), ["thr_abc"]);
    assert!(bare_ids("notathr_abc").is_empty());
    assert!(bare_ids("thr_").is_empty());
}

#[test]
fn a_markdown_quoted_id_counts() {
    assert_eq!(bare_ids("see `thr_abc` next"), ["thr_abc"]);
}

#[test]
fn a_trailing_punctuation_stays_outside_and_repeats_count_once() {
    assert_eq!(bare_ids("see (thr_a1), then thr_b2."), ["thr_a1", "thr_b2"]);
    assert_eq!(bare_ids("thr_a thr_a"), ["thr_a"]);
}
