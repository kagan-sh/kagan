use kg_domain::DiffFileView;

use super::{Cache, MAX_BYTES, MAX_ENTRIES, cached};

#[test]
fn the_cache_holds_a_bounded_number_of_scopes() {
    let cache = Cache::new();
    for index in 0..200 {
        cached(&cache, &format!("scope-{index}"), "left", "right", |_| ());
    }
    assert!(cache.len() <= MAX_ENTRIES, "{} scopes kept", cache.len());
}

#[test]
fn a_cache_keeps_its_scopes_until_it_is_full() {
    let cache = Cache::new();
    for index in 0..3 {
        cached(&cache, &format!("scope-{index}"), "left", "right", |_| ());
    }
    assert_eq!(cache.len(), 3);
    for index in 3..MAX_ENTRIES {
        cached(&cache, &format!("scope-{index}"), "left", "right", |_| ());
    }
    cached(&cache, "scope-0", "left", "right", |_| ());
    assert_eq!(cache.len(), MAX_ENTRIES);
    cached(&cache, "scope-new", "left", "right", |_| ());
    assert_eq!(cache.len(), 1);
}

#[test]
fn a_cache_past_its_byte_budget_starts_over() {
    let cache = Cache::new();
    cached(&cache, "scope", "left", "right", |entry| {
        let view = DiffFileView {
            file: Some("x".repeat(MAX_BYTES + 1)),
            ..DiffFileView::empty("wide.txt")
        };
        entry.files.insert("wide.txt".into(), view);
    });
    assert_eq!(cache.len(), 0, "a view past the budget is not kept");
}

// The total lives beside the scopes, so a view replaced by a smaller one must give its bytes back.
#[test]
fn a_replaced_wide_view_leaves_the_byte_count() {
    let cache = Cache::new();
    cached(&cache, "scope", "left", "right", |entry| {
        let view = DiffFileView {
            file: Some("x".repeat(MAX_BYTES)),
            ..DiffFileView::empty("wide.txt")
        };
        entry.files.insert("wide.txt".into(), view);
    });
    cached(&cache, "scope", "other-left", "other-right", |entry| {
        let view = DiffFileView {
            file: Some("x".into()),
            ..DiffFileView::empty("small.txt")
        };
        entry.files.insert("small.txt".into(), view);
    });
    assert_eq!(cache.len(), 1, "the replaced view's bytes left the total");
}
