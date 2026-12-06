use super::{Files, Trigger};

// The file list's own line about the folder it reads: it says it is still reading, then says a
// folder git lists nothing in.
#[test]
fn a_file_list_says_what_it_is_doing_about_its_folder() {
    assert_eq!(Trigger::File.note(&Files::Idle), Some("Reading files…"));
    assert_eq!(
        Trigger::File.note(&Files::Loaded(Vec::new())),
        Some("No files git lists here.")
    );
    assert_eq!(
        Trigger::File.note(&Files::Loaded(vec!["src/main.rs".into()])),
        None
    );
    assert_eq!(Trigger::Command.note(&Files::Idle), None);
}
