use kg_domain::SavedProgram;

use super::store;
use crate::Error;

fn program(name: &str, line: &str, pinned: bool) -> SavedProgram {
    SavedProgram {
        name: name.into(),
        line: line.into(),
        pinned,
        acp: false,
        icon: None,
    }
}

#[test]
fn an_upsert_takes_the_new_line_and_keeps_the_pin() {
    let store = store();
    store
        .upsert_saved_program(&program("Careful", "claude --effort high", true))
        .unwrap();
    store
        .upsert_saved_program(&program("careful", "codex", false))
        .unwrap();
    let saved = store.saved_program("CAREFUL").unwrap().unwrap();
    assert_eq!(saved.line, "codex");
    assert!(saved.pinned);
    assert_eq!(store.saved_programs().unwrap().len(), 1);
}

#[test]
fn the_list_puts_pinned_names_first_then_sorts_names_ignoring_case() {
    let store = store();
    store
        .upsert_saved_program(&program("bravo", "codex", false))
        .unwrap();
    store
        .upsert_saved_program(&program("Alpha", "claude", false))
        .unwrap();
    store
        .upsert_saved_program(&program("Zulu", "amp", true))
        .unwrap();
    let names: Vec<_> = store
        .saved_programs()
        .unwrap()
        .into_iter()
        .map(|program| program.name)
        .collect();
    assert_eq!(names, ["Zulu", "Alpha", "bravo"]);
}

#[test]
fn rename_pin_and_delete_refuse_a_name_that_is_not_saved() {
    let store = store();
    store
        .upsert_saved_program(&program("Alpha", "claude", false))
        .unwrap();
    store.rename_saved_program("alpha", "Beta").unwrap();
    assert_eq!(store.saved_program("Beta").unwrap().unwrap().line, "claude");
    assert!(store.saved_program("Alpha").unwrap().is_none());
    store.set_saved_program_pinned("Beta", true).unwrap();
    assert!(store.saved_program("beta").unwrap().unwrap().pinned);
    store.delete_saved_program("Beta").unwrap();
    assert!(store.saved_programs().unwrap().is_empty());
    assert!(matches!(
        store.rename_saved_program("Beta", "Gamma"),
        Err(Error::NotFound { .. })
    ));
    assert!(matches!(
        store.set_saved_program_pinned("Beta", true),
        Err(Error::NotFound { .. })
    ));
    assert!(matches!(
        store.delete_saved_program("Beta"),
        Err(Error::NotFound { .. })
    ));
}

#[test]
fn an_upsert_takes_the_acp_flag_and_icon_and_keeps_the_pin() {
    let store = store();
    store
        .upsert_saved_program(&program("Careful", "claude", true))
        .unwrap();
    store.set_saved_program_pinned("Careful", true).unwrap();
    store
        .upsert_saved_program(&SavedProgram {
            name: "careful".into(),
            line: "npx -y agent --acp".into(),
            pinned: false,
            acp: true,
            icon: Some(std::path::PathBuf::from("/icons/agent.svg")),
        })
        .unwrap();
    let saved = store.saved_program("CAREFUL").unwrap().unwrap();
    assert_eq!(saved.line, "npx -y agent --acp");
    assert!(saved.acp);
    assert_eq!(
        saved.icon,
        Some(std::path::PathBuf::from("/icons/agent.svg"))
    );
    assert!(saved.pinned);
}

// A database from before the icon columns keeps its programs and gains them on open.
#[test]
fn a_database_without_acp_columns_gains_them_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    // `acp` and `icon` are migrations 27 and 28 (zero-based). Slice before both so the open runs
    // them for real.
    let before = 27;
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    crate::schema::migrate(
        &mut conn,
        crate::schema::MIGRATIONS[..before].iter().copied(),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO saved_programs (name, line, pinned) VALUES ('Plain', 'codex', 0)",
        [],
    )
    .unwrap();
    drop(conn);

    let store = crate::Store::open(&path).unwrap();
    assert_eq!(
        store.schema_version().unwrap(),
        i64::try_from(crate::schema::MIGRATIONS.len()).unwrap()
    );
    let plain = store.saved_program("Plain").unwrap().unwrap();
    assert!(!plain.acp);
    assert_eq!(plain.icon, None);
    store
        .upsert_saved_program(&SavedProgram {
            name: "Plain".into(),
            line: "npx -y agent --acp".into(),
            pinned: false,
            acp: true,
            icon: Some(std::path::PathBuf::from("/icons/agent.svg")),
        })
        .unwrap();
    let migrated = store.saved_program("Plain").unwrap().unwrap();
    assert!(migrated.acp);
    assert_eq!(
        migrated.icon,
        Some(std::path::PathBuf::from("/icons/agent.svg"))
    );
}

#[test]
fn saved_programs_round_trip_acp_and_icon() {
    let store = store();
    store
        .upsert_saved_program(&SavedProgram {
            name: "Plain".into(),
            line: "codex".into(),
            pinned: false,
            acp: false,
            icon: None,
        })
        .unwrap();
    store
        .upsert_saved_program(&SavedProgram {
            name: "Agent".into(),
            line: "npx -y agent --acp".into(),
            pinned: false,
            acp: true,
            icon: Some(std::path::PathBuf::from("/icons/agent.svg")),
        })
        .unwrap();
    let saved = store.saved_programs().unwrap();
    let agent = saved
        .iter()
        .find(|program| program.name == "Agent")
        .unwrap();
    assert!(agent.acp);
    assert_eq!(
        agent.icon,
        Some(std::path::PathBuf::from("/icons/agent.svg"))
    );
    let plain = saved
        .iter()
        .find(|program| program.name == "Plain")
        .unwrap();
    assert!(!plain.acp);
    assert_eq!(plain.icon, None);
}
