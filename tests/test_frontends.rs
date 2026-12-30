//! The same input relations have distinct contracts in the two frontends.
#![cfg(feature = "datalog")]
use std::{fs, process::Command};
use tempfile::tempdir;

fn invoke(extension: &str, source: &str, args: &[&str]) -> std::process::Output {
    let dir = tempdir().unwrap();
    let path = dir.path().join(format!("relations.{extension}"));
    fs::write(&path, source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_lamc"))
        .arg(path)
        .args(args)
        .output()
        .unwrap()
}

const FACTS: &str = "color(b). color(a). color(b). seen(X) :- color(X). ";

#[test]
fn datalog_check_validates_safety_without_enumeration() {
    let valid = invoke("dl", &format!("{FACTS}?- seen(X)."), &["--check"]);
    assert!(valid.status.success());
    assert!(valid.stdout.is_empty());
    let invalid = invoke("dl", "seen(X) :- color(Y).", &["--check"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("unsafe head"));
}

#[test]
fn datalog_returns_a_sorted_set() {
    let result = invoke("dl", &format!("{FACTS}?- seen(X)."), &[]);
    assert!(result.status.success());
    assert_eq!(result.stdout, b"X = a.\nX = b.\n");
}

#[cfg(feature = "prolog")]
#[test]
fn prolog_keeps_source_order_and_multiplicity() {
    let source = format!("{FACTS}main :- seen(X),write(X),nl,fail. main.");
    let result = invoke("pl", &source, &["-x"]);
    assert!(result.status.success());
    assert_eq!(result.stdout, b"b\na\nb\n");
}
