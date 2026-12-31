use std::path::Path;

/// Load the real entry point from a test workspace. The outer Prolog unit
/// can add a probe or override the server settings without editing sources.
pub fn write_program(path: &Path, clauses: &str) {
    let main = concat!(env!("CARGO_MANIFEST_DIR"), "/languages/prolog/examples/agent/main.pl")
        .replace('\\', "/")
        .replace('\'', "''");
    std::fs::write(path, format!(":- ensure_loaded('{main}').\n{clauses}\n")).unwrap();
}
