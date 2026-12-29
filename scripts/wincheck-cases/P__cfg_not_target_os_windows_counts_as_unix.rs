#[cfg(not(target_os = "windows"))]
fn unix_only() -> u8 {
    1
}

fn both() -> u8 {
    unix_only()
}
