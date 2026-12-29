use super::{Files, Trigger, folders_of};

#[test]
fn a_file_list_caches_its_folders_once_when_loaded() {
    let files = vec![
        "src/chat/main.rs".to_owned(),
        "src/lib.rs".to_owned(),
        "README.md".to_owned(),
    ];
    assert_eq!(folders_of(&files), ["src/", "src/chat/"]);
    assert!(folders_of(&[]).is_empty());
}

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
