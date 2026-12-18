use crate::host::disk::write_atomic;

#[test]
fn an_atomic_write_keeps_the_targets_suffix_in_its_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("settings.md");
    std::fs::create_dir(dir.path().join("settings.tmp")).unwrap();
    write_atomic(&target, "kept\n").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept\n");
}
