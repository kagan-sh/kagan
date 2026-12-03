use std::path::Path;

use super::{Mention, find};

fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/main.rs"), "").unwrap();
    std::fs::write(dir.path().join("notes.md"), "").unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs/release notes.md"), "").unwrap();
    dir
}

fn titled(mentions: &[Mention]) -> Vec<&str> {
    mentions
        .iter()
        .map(|mention| mention.title.as_str())
        .collect()
}

#[test]
fn a_named_file_becomes_a_link_to_it() {
    let dir = folder();
    let mentions = find(dir.path(), "read @src/main.rs and say what it does");
    assert_eq!(titled(&mentions), ["src/main.rs"]);
    let mention = &mentions[0];
    assert_eq!(mention.name, "main.rs");
    let uri = url::Url::parse(&mention.uri).unwrap();
    assert_eq!(uri.scheme(), "file");
    assert_eq!(uri.to_file_path().unwrap(), dir.path().join("src/main.rs"));
}

#[test]
fn a_quoted_path_may_hold_spaces() {
    let dir = folder();
    let mentions = find(dir.path(), "summarise @\"docs/release notes.md\" please");
    assert_eq!(titled(&mentions), ["docs/release notes.md"]);
}

#[test]
fn a_word_that_names_no_file_stays_words() {
    let dir = folder();
    assert!(find(dir.path(), "mail me at a@example.com").is_empty());
    assert!(find(dir.path(), "@missing.rs is not there").is_empty());
    assert!(find(dir.path(), "@../outside.rs").is_empty());
    assert!(find(dir.path(), "@src is a folder").is_empty());
}

#[test]
fn a_file_named_twice_is_one_link() {
    let dir = folder();
    let mentions = find(dir.path(), "@notes.md then @notes.md");
    assert_eq!(titled(&mentions), ["notes.md"]);
}

#[test]
fn an_at_inside_a_word_is_not_a_mention() {
    let dir = folder();
    let folder = Path::new(dir.path());
    assert!(find(folder, "user@notes.md").is_empty());
}
