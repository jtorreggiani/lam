#![cfg(feature = "prolog")]
//! Adapted WG17 syntax subset: 5,6,7,9,10,11,16,17,101,102,104,108,116,117,177,213.
//! Source: https://www.complang.tuwien.ac.at/ulrich/iso-prolog/conformity_testing
//! Retrieved 2026-12-01. These exercise read/2 followed by call/1, not merely
//! our source compiler. This is sixteen cases, not the complete external suite.
mod support;
use support::check;
fn reader_case(input: &str, syntax_error: bool) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("query.pl");
    std::fs::write(&path, input).unwrap();
    let goal = if syntax_error {
        "catch(read(S,_),error(syntax_error(_),_),Caught=yes),Caught==yes"
    } else {
        "read(S,G),call(G)"
    };
    check(
        &format!(
            "main :- open('{}',read,S),{goal},close(S),write(ok),nl.",
            path.display()
        ),
        "ok\n",
        true,
    );
}
#[test]
fn wg17_101_octal_escape() {
    reader_case("a = '\\141\\'.\n", false);
}
#[test]
fn wg17_102_unterminated_octal() {
    reader_case("a = '\\141'.\n", true);
}
#[test]
fn wg17_108_hex_escape() {
    reader_case("a = '\\x61\\'.\n", false);
}
#[test]
fn wg17_104_invalid_escape() {
    reader_case("X = '\\9'.\n", true);
}

// Adapted lexical probes from WG17 cases 5, 6, 7, 9, 10, 11, 16, 17.
// Atom/variable names and assertions differ; expected lexical behavior is retained.
#[test]
fn wg17_5_raw_tab_in_quotes() {
    reader_case("Z = 'p\tq'.\n", true);
}
#[test]
fn wg17_6_raw_newline_in_quotes() {
    reader_case("Z = 'p\nq'.\n", true);
}
#[test]
fn wg17_7_empty_continued_atom() {
    reader_case("'' = '\\\n'.\n", false);
}
#[test]
fn wg17_9_continued_atom_preserves_text() {
    reader_case("pq = 'p\\\nq'.\n", false);
}
#[test]
fn wg17_10_continuation_preserves_following_space() {
    reader_case("'p q' = 'p\\\n q'.\n", false);
}
#[test]
fn wg17_11_escaped_space_is_invalid() {
    reader_case("Z = '\\ '.\n", true);
}
#[test]
fn wg17_16_control_escape_extension_rejected() {
    reader_case("Z = '\\cp'.\n", true);
}
#[test]
fn wg17_17_escape_extension_rejected() {
    reader_case("Z = '\\e'.\n", true);
}

#[test]
fn wg17_116_doubled_quote_character_code() {
    reader_case("0''' = 39.\n", false);
}
#[test]
fn wg17_117_single_quote_character_code_is_invalid() {
    reader_case("integer(0'').\n", true);
}
#[test]
fn wg17_177_raw_tab_character_code_is_invalid() {
    reader_case("0'\\t = 0'\t.\n", true);
}

#[test]
fn wg17_213_continued_quoted_operator_after_zero() {
    reader_case("X is 0'\\\n+'1, X = 1.\n", false);
}
