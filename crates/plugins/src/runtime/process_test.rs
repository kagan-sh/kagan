use super::*;

#[test]
fn a_timeout_is_capped_at_ten_minutes() {
    assert_eq!(
        capped_timeout(None).unwrap(),
        Duration::from_secs(60),
        "no timeout still waits a minute"
    );
    assert_eq!(
        capped_timeout(Some(1000.0)).unwrap(),
        Duration::from_secs(1)
    );
    assert_eq!(
        capped_timeout(Some(3_600_000.0)).unwrap(),
        MAX_TIMEOUT,
        "an hour is capped at ten minutes"
    );
    assert!(capped_timeout(Some(f64::NAN)).is_err());
    assert!(capped_timeout(Some(-1.0)).is_err());
}

#[test]
fn output_over_eight_mib_is_refused() {
    use futures::io::Cursor;
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt as _;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt as _;

    let run = |stdout: Vec<u8>, stderr: Vec<u8>| {
        futures::executor::block_on(pipes(
            Cursor::new(Vec::new()),
            Cursor::new(stdout),
            Cursor::new(stderr),
            futures::future::ready(Ok(ExitStatus::from_raw(0))),
            None,
        ))
    };
    run(vec![b'x'; 1024], vec![b'y'; 1024]).unwrap();
    run(vec![b'x'; MAX_OUTPUT_BYTES], vec![b'y'; MAX_OUTPUT_BYTES]).unwrap();
    for (stdout, stderr) in [
        (vec![b'x'; MAX_OUTPUT_BYTES + 1], Vec::new()),
        (Vec::new(), vec![b'y'; MAX_OUTPUT_BYTES + 1]),
    ] {
        let error = run(stdout, stderr).unwrap_err().to_string();
        assert!(error.contains("8 MiB"), "{error}");
    }
}
