use helper::run_program;

#[cfg(unix)]
fn runs_json() {
    let manifest = r#"{
        "sidecar": [{ "program": "tree.sh" }]
    }"#;
    let inline = "{\"sidecar\": [{ \"program\": \"x\" }]}";
    run_program(manifest, inline);
}
