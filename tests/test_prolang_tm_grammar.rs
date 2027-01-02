//! The VSCode TextMate grammar for prolang cannot be generated from the Pest
//! grammar, so this test keeps it from drifting: every case-insensitive
//! keyword the Pest grammar reserves (`^"word"`) must appear in one of the
//! keyword alternation groups of the TextMate grammar.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

fn workspace_path(rel: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(rel)
        .to_string_lossy()
        .into_owned()
}

/// Keywords the Pest grammar matches case-insensitively: `^"word"`.
fn pest_keywords(grammar: &str) -> BTreeSet<String> {
    let mut keywords = BTreeSet::new();
    let mut rest = grammar;
    while let Some(start) = rest.find("^\"") {
        rest = &rest[start + 2..];
        let end = rest.find('"').expect("unterminated ^\"...\" literal");
        let word = &rest[..end];
        rest = &rest[end + 1..];
        if !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase()) {
            keywords.insert(word.to_string());
        }
    }
    keywords
}

/// Words listed in the TextMate grammar's `\b(a|b|...)\b` alternation groups.
fn tm_keyword_groups(tm_source: &str) -> BTreeSet<String> {
    // In the JSON source a regex group boundary appears as the literal
    // characters `\\b(` ... `)\\b`.
    let mut words = BTreeSet::new();
    let mut rest = tm_source;
    while let Some(start) = rest.find("\\\\b(") {
        rest = &rest[start + 4..];
        let Some(end) = rest.find(")\\\\b") else {
            break;
        };
        let group = &rest[..end];
        rest = &rest[end + 4..];
        for word in group.split('|') {
            if !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase()) {
                words.insert(word.to_string());
            }
        }
    }
    words
}

#[test]
fn tm_grammar_covers_every_pest_keyword() {
    let pest = fs::read_to_string(workspace_path("languages/prolang/grammar/english.pest"))
        .expect("read pest grammar");
    let tm = fs::read_to_string(workspace_path(
        "editors/vscode/syntaxes/prolang.tmLanguage.json",
    ))
    .expect("read TextMate grammar");

    let expected = pest_keywords(&pest);
    assert!(
        !expected.is_empty(),
        "no ^\"...\" keywords found in the pest grammar; extraction is broken"
    );

    let highlighted = tm_keyword_groups(&tm);
    let missing: Vec<&String> = expected.difference(&highlighted).collect();
    assert!(
        missing.is_empty(),
        "keywords in languages/prolang/grammar/english.pest missing from \
         editors/vscode/syntaxes/prolang.tmLanguage.json: {missing:?}"
    );
}

#[test]
fn tm_grammar_is_valid_json() {
    let tm = fs::read_to_string(workspace_path(
        "editors/vscode/syntaxes/prolang.tmLanguage.json",
    ))
    .expect("read TextMate grammar");
    serde_json::from_str::<serde_json::Value>(&tm).expect("grammar must be valid JSON");
}
