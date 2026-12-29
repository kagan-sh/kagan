use std::ffi::OsString;

use super::{ProgramEnvironment, home_set, read_environment};

#[test]
fn a_program_environment_names_its_path_and_shell() {
    let environment = ProgramEnvironment {
        path: "/work/bin".into(),
        shell: "/bin/zsh".into(),
    };
    assert_eq!(
        read_environment(Some(environment)),
        (
            Some(OsString::from("/work/bin")),
            None,
            Some(OsString::from("/bin/zsh")),
        )
    );
}

#[test]
fn the_home_variable_is_home_and_an_empty_name_is_no_folder() {
    assert_eq!(super::home_variable(), "HOME");
    assert_eq!(home_set(""), None);
    assert_eq!(home_set("NO_SUCH_HOME_VARIABLE"), None);
}
