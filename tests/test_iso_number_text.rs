#![cfg(feature = "prolog")]
//! Adapted WG17 number_chars cases; source and serialized execution.
//! https://www.complang.tuwien.ac.at/ulrich/iso-prolog/number_chars
//! Cases 2–9, 10–15, 31–36, 47 and 53 (retrieved 2026-12-01).
mod support;
use support::check;
#[test]
fn complete_lists_are_parsed_even_when_number_is_bound() {
    check("main :- number_chars(1,['0','1']),number_chars(1.0e9,['1','.','0','E','9']),number_codes(1,[48,49]),number_codes(16,[48,120,49,48]),write(ok),nl.", "ok\n", true);
}
#[test]
fn complete_invalid_spelling_raises_syntax_error() {
    for predicate in ["number_chars", "number_codes"] {
        for text in [
            "[]",
            if predicate == "number_chars" {
                "[a]"
            } else {
                "[97]"
            },
        ] {
            check(&format!("main :- catch({predicate}(1,{text}),error(syntax_error(_),_),C=yes),C==yes,write(ok),nl."), "ok\n", true);
        }
    }
}
#[test]
fn incomplete_lists_generate_spelling_and_preserve_failure_bindings() {
    check("main :- number_chars(10,[A,B]),A=='1',B=='0',number_codes(12,[49|T]),T==[50],(number_chars(1,[X,X])->fail;var(X)),(number_chars(1,['.'|Y])->fail;var(Y)),write(ok),nl.", "ok\n", true);
}
#[test]
fn noncharacters_raise_character_errors_before_generation() {
    for list in ["[0]", "[[]]", "[_,[]]", "[' ',[]]", "['too long']"] {
        check(&format!("main :- catch(number_chars(1,{list}),error(type_error(character,_),_),C=yes),C==yes,write(ok),nl."), "ok\n", true);
    }
}
#[test]
fn partial_input_and_malformed_lists_have_structured_errors() {
    check("main :- catch(number_chars(N,['0'|_]),error(instantiation_error,_),A=yes),A==yes,var(N),catch(number_chars(_,[_]),error(instantiation_error,_),B=yes),B==yes,catch(number_codes(1,[49|bad]),error(type_error(list,_),_),C=yes),C==yes,catch(number_chars(1+1,['2']),error(type_error(number,1+1),_),D=yes),D==yes,write(ok),nl.", "ok\n", true);
}
#[test]
fn parsing_preserves_number_types_and_does_not_evaluate_expressions() {
    check("main :- number_chars(N,['1','.','0']),N==1.0,\\+number_chars(1,['1','.','0']),catch(number_chars(_,['1','+','1']),error(syntax_error(_),_),C=yes),C==yes,write(ok),nl.", "ok\n", true);
}

#[test]
fn cyclic_lists_and_invalid_codes_terminate_with_formal_errors() {
    check("main :- L=[49|L],catch(number_codes(1,L),error(type_error(list,_),_),A=yes),A==yes,catch(number_codes(_,[-1]),error(representation_error(character_code),_),B=yes),B==yes,catch(number_codes(1,[a]),error(type_error(integer,a),_),C=yes),C==yes,catch(char_code(42,_),error(type_error(character,42),_),D=yes),D==yes,write(ok),nl.", "ok\n", true);
}

fn lexical_case(text: &str, expected: Option<&str>) {
    let codes = format!(
        "[{}]",
        text.chars()
            .map(|c| (c as u32).to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    let goal = match expected {
        Some(number) => format!("number_codes(N,Codes),N==({number}),number_chars(N,Chars),number_chars(M,Chars),M==N"),
        None => "catch(number_codes(N,Codes),error(syntax_error(_),_),A=yes),A==yes,var(N),catch(number_chars(_,Chars),error(syntax_error(_),_),B=yes),B==yes".into(),
    };
    check(&format!("main :- Codes={codes},atom_codes(Text,Codes),atom_chars(Text,Chars),{goal},write(ok),nl."), "ok\n", true);
}
#[test]
fn numeric_text_accepts_leading_layout_comments_and_numeric_notations() {
    // Adapted WG17 cases 18–23 and 28, with further numeric-token boundaries.
    for (text, value) in [
        (" 1", "1"),
        ("\n1", "1"),
        ("/**/1", "1"),
        ("% comment\n1", "1"),
        (" /*a*/ \n/*b*/ - 1", "-1"),
        ("-\t1", "-1"),
        ("0x10", "16"),
        ("0o10", "8"),
        ("0b10", "2"),
        ("1.0E+2", "100.0"),
        (" 0'a", "97"),
        ("0' ", "32"),
        ("0'\\n", "10"),
        ("0'\\x61\\", "97"),
        ("-1152921504606846976", "-1152921504606846976"),
    ] {
        lexical_case(text, Some(value));
    }
}
#[test]
fn numeric_text_rejects_trailing_text_and_general_term_syntax() {
    // Adapted WG17 cases 16–17,24–27,29,48–50.
    for text in [
        "3 ",
        "3\n",
        "3.",
        "3%comment",
        "3/**/",
        "(3)",
        "- (3)",
        "--3",
        "-/**/1",
        "+1",
        "+ 1",
        "'+'1",
        "'-'1",
        "1+1",
        "1e1",
        "1.0e",
        "1.0ee",
        "0X1",
        "0x",
        "0b2",
        "0o8",
        "0'a ",
        "/*",
        "%comment",
        " ",
    ] {
        lexical_case(text, None);
    }
}
#[test]
fn numeric_text_ignores_reader_operator_and_conversion_settings() {
    check("main :- op(0,fy,-),char_conversion('1','2'),set_prolog_flag(char_conversion,on),number_codes(N,[45,49]),N== -1,number_codes(1,[49]),write(ok),nl.", "ok\n", true);
}

#[test]
fn character_code_quotes_and_controls_follow_numeric_grammar() {
    for text in ["0'''", "0'\\'"] {
        lexical_case(text, Some("39"));
    }
    for text in ["0''", "0'\t", "0'\n", "0'\r"] {
        lexical_case(text, None);
    }
    lexical_case("0'\\t", Some("9"));
    check("main :- 0''' = 39,0'\\'=39,write(ok),nl.", "ok\n", true);
}
#[test]
fn empty_atom_operators_are_not_mistaken_for_character_codes() {
    check(
        ":- op(100,xf,''). main :- T=0'',T==''(0),write(ok),nl.",
        "ok\n",
        true,
    );
}

#[test]
fn numeric_limits_raise_representation_errors() {
    // WG17 number_chars_cont cases 80 and 82 permit representation_error(number).
    for text in [
        "9.9e999",
        "0.1e-999",
        "-9.9e999",
        "1152921504606846976",
        "-1152921504606846977",
        "999999999999999999999999",
        "0xffffffffffffffffffff",
    ] {
        let codes = text
            .bytes()
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(",");
        for number in ["N", "1"] {
            check(&format!("main :- atom_codes(A,[{codes}]),atom_chars(A,Cs),catch(number_chars({number},Cs),error(representation_error(number),_),C=yes),C==yes,catch(number_codes({number},[{codes}]),error(representation_error(number),_),D=yes),D==yes,write(ok),nl."), "ok\n", true);
        }
    }
}
#[test]
fn representable_numeric_boundaries_remain_valid() {
    for text in [
        "1152921504606846975",
        "-1152921504606846976",
        "-0x1000000000000000",
        "4.9406564584124654e-324",
        "1.7976931348623157e308",
        "0.0e-999",
    ] {
        lexical_case(text, Some(text));
    }
    check("main :- catch(X is 1152921504606846975+1,error(evaluation_error(int_overflow),_),C=yes),C==yes,var(X),catch(Y is 1.0e308*10.0,error(evaluation_error(float_overflow),_),D=yes),D==yes,var(Y),write(ok),nl.", "ok\n", true);
}
