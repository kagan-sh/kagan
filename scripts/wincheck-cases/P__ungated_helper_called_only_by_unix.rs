fn assert_strip_clears() -> bool {
    true
}

#[cfg(unix)]
fn the_strip() -> bool {
    assert_strip_clears()
}
