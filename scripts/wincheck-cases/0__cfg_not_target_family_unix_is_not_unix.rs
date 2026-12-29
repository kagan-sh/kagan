#[cfg(not(target_family = "unix"))]
fn windows_only() -> u8 {
    1
}

fn both() -> u8 {
    windows_only()
}
