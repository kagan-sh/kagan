use super::composer::{Shown, Turn};
use super::ids;

#[test]
fn ids_order_places_rows_blocks_and_parts_in_document_order() {
    let first = ids::order(1, 0, 0);
    let next_place = ids::order(1, 1, 0);
    let next_row = ids::order(2, 0, 0);
    assert!(first < next_place);
    assert!(next_place < next_row);
    assert_eq!(ids::order(1, 0, 1), first + 1);
}

#[test]
fn composer_turn_states_follow_answering_running_and_stopping() {
    assert!(matches!(Turn::of(true, true), Turn::Answering));
    assert!(matches!(Turn::of(false, true), Turn::Waiting));
    assert!(matches!(Turn::of(false, false), Turn::Stopped));
    assert!(Turn::Waiting.running());
    assert!(!Turn::Stopped.running());
}

#[test]
fn composer_chip_shows_only_for_running_unarchived_turns() {
    let shown = |turn, archived| Shown {
        turn,
        ready: true,
        focused: false,
        archived,
    };
    assert!(shown(Turn::Waiting, false).chip());
    assert!(!shown(Turn::Stopped, false).chip());
    assert!(!shown(Turn::Waiting, true).chip());
}
