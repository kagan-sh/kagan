use clap::Parser as _;

use crate::Cli;

#[test]
fn offscreen_flag_is_its_own_mode() {
    let cli = Cli::try_parse_from(["kg", "--offscreen"]).expect("the flag parses");
    assert!(cli.launch.offscreen);
    assert!(!cli.launch.headless);
}

#[test]
fn offscreen_and_headless_do_not_combine() {
    assert!(Cli::try_parse_from(["kg", "--offscreen", "--headless"]).is_err());
}

#[test]
fn safe_mode_is_a_global_flag() {
    assert!(
        Cli::try_parse_from(["kg", "--safe-mode"])
            .unwrap()
            .safe_mode
    );
    assert!(
        Cli::try_parse_from(["kg", "--safe-mode", "status"])
            .unwrap()
            .safe_mode
    );
    assert!(
        Cli::try_parse_from(["kg", "status", "--safe-mode"])
            .unwrap()
            .safe_mode
    );
}
