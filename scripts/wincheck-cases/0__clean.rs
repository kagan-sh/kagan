use std::process::Stdio;

fn helper() -> u8 {
    1
}

#[cfg(unix)]
fn unix_only() -> u8 {
    helper()
}

fn shared() -> u8 {
    let _ = Stdio::null();
    helper()
}
