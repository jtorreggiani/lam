use lam_core::machine::{
    instruction::Instruction, instruction_parser::parse_instructions, term::Term, Program,
};

#[test]
fn trailing_numeric_escapes_do_not_consume_the_closing_quote() {
    let text = "λ, (\"x\") \\\u{1b}";
    let code = vec![
        Instruction::PutStr {
            register: 0,
            value: text.into(),
        },
        Instruction::Halt,
    ];
    let source = code
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let parsed = parse_instructions(&source).unwrap();
    assert_eq!(parsed, code);
    let answers = Program::<()>::load(parsed)
        .answers(1)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(answers, [vec![Term::str(text)]]);
}

#[test]
fn preserve_legacy_spacing_and_literal_backslashes() {
    let expected = Instruction::PutStr {
        register: 1,
        value: "a, (b) \\q!".into(),
    };
    for source in [
        "PUT_STR\u{2003}R1  \"a, (b) \\q\\41\\\"",
        r#"PUT_STR R1  ,  "a, (b) \q\x21\""#,
    ] {
        assert_eq!(
            parse_instructions(source).unwrap(),
            std::slice::from_ref(&expected)
        );
    }
    for source in [
        r#"PUT_STR R1,,"x""#,
        "PUT_STR R1 , ",
        r#"PUT_STR R1, "a\x1""#,
    ] {
        assert!(parse_instructions(source).is_err());
    }
}
