fn helper() -> u8 {
    1
}

#[cfg(unix)]
fn unix_only() -> u8 {
    2
}

fn both() -> u8 {
    helper() + unix_only()
}
