use std::process::Stdio;

#[cfg(unix)]
fn spawn() {
    std::process::Command::new("sh").stdout(Stdio::null());
}
