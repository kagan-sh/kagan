#[cfg(unix)]
fn unix_only() -> u8 {
    1
}

fn both() -> u8 {
    /* an older shape called unix_only() here, so this is not a use */
    2
}
