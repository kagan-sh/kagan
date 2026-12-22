use std::io;

#[cfg(any(windows, test))]
pub(super) fn retry_arm(
    attempts: usize,
    mut arm: impl FnMut() -> io::Result<()>,
    retryable: impl Fn(&io::Error) -> bool,
) -> io::Result<()> {
    let mut remaining = attempts.max(1);
    loop {
        let error = match arm() {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        remaining -= 1;
        if remaining == 0 || !retryable(&error) {
            return Err(error);
        }
    }
}
