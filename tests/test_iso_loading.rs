#![cfg(feature = "prolog")]
use lam::{machine::instruction_parser::parse_instructions, prolog::compiler::compile_prolog_file};
use std::{path::Path, process::Command};
fn run(files: &[(&str, &str)], expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let p = dir.path().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let path = dir.path().join("main.pl");
    let (code, _) = compile_prolog_file(&path).unwrap();
    let serialized = code.iter().map(|i| format!("{i}\n")).collect::<String>();
    assert_eq!(parse_instructions(&serialized).unwrap(), code);
    let binary = env!("CARGO_BIN_EXE_lamc");
    let direct = Command::new(binary)
        .arg(&path)
        .arg("--execute")
        .current_dir("/")
        .output()
        .unwrap();
    assert!(direct.status.success(), "{direct:?}");
    assert!(direct.stderr.is_empty(), "{direct:?}");
    assert_eq!(String::from_utf8(direct.stdout).unwrap(), expected);
    let compiled = Command::new(binary)
        .arg(&path)
        .current_dir("/")
        .output()
        .unwrap();
    assert!(compiled.status.success(), "{compiled:?}");
    // Serialized execution must not depend on any original source files.
    for (name, _) in files {
        std::fs::remove_file(dir.path().join(name)).unwrap();
    }
    let out = Command::new(binary)
        .arg(path.with_extension("lam"))
        .current_dir("/")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout)
            .unwrap()
            .split_once('\n')
            .unwrap()
            .1,
        expected
    );
}
#[test]
fn includes_resolve_relative_paths_and_preserve_clause_order() {
    run(
        &[
            (
                "main.pl",
                ":- include('sub/one.pl'). p(last). main :- findall(X,p(X),L),write(L),nl.",
            ),
            ("sub/one.pl", "p(first). :- include('two.pl')."),
            ("sub/two.pl", "p(second)."),
        ],
        "[first, second, last]\n",
    );
}
#[test]
fn ensure_loaded_deduplicates_canonical_paths_and_cycles() {
    run(&[("main.pl",":- ensure_loaded('a'). :- ensure_loaded('./a.pl'). main :- findall(X,p(X),[a]),write(ok),nl."),("a.pl",":- ensure_loaded('main.pl'). p(a).")],"ok\n");
}
#[test]
fn repeated_include_is_textual_insertion() {
    run(&[("main.pl",":- include('part.pl'). :- include('part.pl'). main :- findall(X,p(X),[a,a]),write(ok),nl."),("part.pl","p(a).")],"ok\n");
}
#[test]
fn included_reader_settings_affect_following_source() {
    run(&[("main.pl",":- include('settings.pl'). fact(a joins b). main :- fact(joins(a,b)),\"hi\"=hi,write(ok),nl."),("settings.pl",":- op(600,xfx,joins). :- set_prolog_flag(double_quotes,atom).")],"ok\n");
}
#[test]
fn unit_initialization_runs_after_dependencies_and_in_source_order() {
    run(&[("main.pl",":- initialization(write(parent1)). :- ensure_loaded('child.pl'). :- initialization(write(parent2)). main :- nl."),("child.pl",":- initialization(write(child1)). :- initialization(write(child2)).")],"child1child2parent1parent2\n");
}
#[test]
fn multifile_definitions_accumulate_across_units() {
    run(&[("main.pl",":- ensure_loaded('a.pl'). :- ensure_loaded('b.pl'). main :- findall(X,p(X),[a,b]),write(ok),nl."),("a.pl",":- multifile p/1. p(a)."),("b.pl",":- multifile p/1. p(b).")],"ok\n");
}
#[test]
fn later_non_multifile_unit_replaces_previous_definition() {
    run(&[("main.pl",":- ensure_loaded('a.pl'). :- ensure_loaded('b.pl'). main :- findall(X,p(X),[b]),write(ok),nl."),("a.pl","p(a)."),("b.pl","p(b).")],"ok\n");
}
#[test]
fn missing_invalid_and_recursive_includes_are_diagnosed() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("main.pl");
    for (text, fragment) in [
        (":- include('absent.pl').", "Cannot load"),
        (":- include(_).", "source-file atom"),
        (":- include('main.pl').", "Recursive include"),
    ] {
        std::fs::write(&p, text).unwrap();
        let err = compile_prolog_file(Path::new(&p)).unwrap_err().to_string();
        assert!(err.contains(fragment), "{err}");
    }
}

#[test]
fn parent_completion_replaces_children_and_keeps_textual_includes() {
    run(&[
        ("main.pl", "p(outer). :- ensure_loaded('child.pl'). :- include('part.pl'). main :- findall(X,p(X),L),write(L),nl."),
        ("part.pl", "p(included)."),
        ("child.pl", ":- multifile p/1. p(child). :- ensure_loaded('grand.pl')."),
        ("grand.pl", ":- multifile p/1. p(grand)."),
    ],"[outer, included]\n");
}

#[test]
fn unicode_lookahead_preserves_quoted_delimiters_and_comments() {
    run(&[("main.pl", "/* λ */ note('猫.%'). % π\n main :- note('猫.%'),write(ok),nl.")], "ok\n");
}
