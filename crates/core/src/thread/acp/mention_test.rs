use super::{Mention, Target, find, prompt_note};

fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/main.rs"), "").unwrap();
    std::fs::write(dir.path().join("notes.md"), "").unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs/release notes.md"), "").unwrap();
    dir
}

fn named(found: &[Target]) -> Vec<String> {
    found
        .iter()
        .map(|found| match found {
            Target::File(path) => format!("file:{path}"),
            Target::Folder(path) => format!("folder:{path}"),
            Target::Thread(id) => format!("thread:{id}"),
            Target::Project(id) => format!("project:{id}"),
        })
        .collect()
}

#[test]
fn a_named_file_is_a_file() {
    let dir = folder();
    assert_eq!(
        named(&find(dir.path(), "read @src/main.rs and say what it does")),
        ["file:src/main.rs"]
    );
}

#[test]
fn a_named_folder_is_a_folder() {
    let dir = folder();
    assert_eq!(
        named(&find(dir.path(), "look in @docs/ first")),
        ["folder:docs/"]
    );
}

#[test]
fn a_quoted_path_may_hold_spaces() {
    let dir = folder();
    assert_eq!(
        named(&find(
            dir.path(),
            "summarise @\"docs/release notes.md\" please"
        )),
        ["file:docs/release notes.md"]
    );
}

#[test]
fn a_thread_and_a_project_are_named_by_id() {
    let dir = folder();
    assert_eq!(
        named(&find(
            dir.path(),
            "@thread:thr_abc ask @project:prj_1 what changed"
        )),
        ["thread:thr_abc", "project:prj_1"]
    );
    assert!(find(dir.path(), "@thread:../bad").is_empty());
}

#[test]
fn a_sentence_may_end_a_mention_with_punctuation() {
    let dir = folder();
    assert_eq!(
        named(&find(dir.path(), "see @notes.md, then @thread:thr_a.")),
        ["file:notes.md", "thread:thr_a"]
    );
}

#[test]
fn a_word_that_names_nothing_stays_words() {
    let dir = folder();
    assert!(find(dir.path(), "mail me at a@example.com").is_empty());
    assert!(find(dir.path(), "@missing.rs is not there").is_empty());
    assert!(find(dir.path(), "@../outside.rs").is_empty());
    assert!(find(dir.path(), "@@src").is_empty());
}

#[test]
fn a_thing_named_twice_is_one_mention() {
    let dir = folder();
    assert_eq!(
        named(&find(
            dir.path(),
            "@notes.md then @notes.md and @thread:thr_a, @thread:thr_a"
        )),
        ["file:notes.md", "thread:thr_a"]
    );
}

#[test]
fn a_bare_thread_id_is_a_thread() {
    let dir = folder();
    assert_eq!(
        named(&find(dir.path(), "continue thr_abc here")),
        ["thread:thr_abc"]
    );
    assert_eq!(
        named(&find(dir.path(), "see (thr_a1), then thr_b2.")),
        ["thread:thr_a1", "thread:thr_b2"]
    );
}

#[test]
fn a_bare_thread_id_needs_a_boundary() {
    let dir = folder();
    assert!(find(dir.path(), "notathr_abc").is_empty());
    assert!(find(dir.path(), "thr_").is_empty());
}

#[test]
fn a_backtick_quoted_thread_id_is_a_thread() {
    let dir = folder();
    assert_eq!(
        named(&find(dir.path(), "see `thr_abc` next")),
        ["thread:thr_abc"]
    );
}

#[test]
fn a_bare_and_a_named_thread_are_one_mention() {
    let dir = folder();
    assert_eq!(
        named(&find(dir.path(), "@thread:thr_abc and thr_abc")),
        ["thread:thr_abc"]
    );
}

#[test]
fn a_thread_note_names_the_id_and_the_read_command() {
    let mention = Mention {
        name: "Fix login".into(),
        title: "thread thr_abc".into(),
        uri: "kg://thread/thr_abc".into(),
        description: None,
        of: Some(kg_domain::MentionOf::Thread),
    };
    let note = prompt_note(&[mention]).unwrap();
    assert!(note.contains("Referenced threads:"));
    assert!(note.contains("Fix login"));
    assert!(note.contains("thr_abc"));
    assert!(note.contains("kg thread events thr_abc --json"));
}

#[test]
fn a_note_skips_non_threads() {
    let mention = Mention {
        name: "notes.md".into(),
        title: "notes.md".into(),
        uri: "file:///notes.md".into(),
        description: None,
        of: None,
    };
    assert!(prompt_note(&[mention]).is_none());
}
