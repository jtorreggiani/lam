#![cfg(feature = "prolog")]
//! Focused Cor.3 regressions, including adapted WG17 variable_names cases.
//! Sources: https://webstore.ansi.org/preview-pages/DS/preview_M318054CURES.pdf
//! https://www.complang.tuwien.ac.at/ulrich/iso-prolog/variable_names
//! Retrieved 2026-12-01. This is not a complete corrigendum or external suite.
mod support;
use support::check;

#[test]
fn named_variables_preserve_aliases_and_leftmost_name() {
    // WG17 14–16, 21–22: order refers to the option, not variable IDs.
    check("main :- X=Y,write_term(f(X,Y,Z),[quoted(true),variable_names(['First'=Y,'Second'=X,'Last'=Z])]),nl,var(X),var(Z),X\\==Z.", "f(First, First, Last)\n", true);
}
#[test]
fn names_are_raw_atoms_not_restricted_variable_identifiers() {
    // WG17 2,4–6,50,65: quoted(true) must not quote the supplied name.
    for name in ["X", "_", "lower", "x+y", "))", "_/*.*/", ""] {
        check(
            &format!(
                "main :- write_term(X,[quoted(true),variable_names(['{name}'=X])]),nl,var(X)."
            ),
            &format!("{name}\n"),
            true,
        );
    }
}
#[test]
fn names_ignore_bound_values_and_do_not_bind_variables() {
    // WG17 11,12,27,74: nonvariable association values are valid but ignored.
    check("main :- T=f(X),write_term(T,[variable_names(['Bad'=T,'Good'=X,'Ignored'=42])]),nl,var(X),write_term('$VAR'(9),[quoted(true),variable_names(['_'='$VAR'(9)])]),nl.", "f(Good)\n'$VAR'(9)\n", true);
}
#[test]
fn last_variable_names_option_replaces_previous_mapping() {
    // WG17 71; aliases within one option still choose the leftmost entry.
    check(
        "main :- write_term(X,[variable_names(['Bad'=X]),variable_names(['Good'=X])]),nl,var(X).",
        "Good\n",
        true,
    );
}
#[test]
fn naming_is_local_to_each_write_call() {
    check("main :- write_term(X,[variable_names(['First'=X])]),nl,write_term(X,[variable_names(['Second'=X])]),nl,var(X).", "First\nSecond\n", true);
}
#[test]
fn invalid_names_raise_option_errors_before_output() {
    // WG17 1,7–10,30–36,51–52,67–68. An inner malformed list is
    // a bad option, unlike a malformed outer Options list.
    for names in ["_", "[_]", "[_=X]", "['X'=X|_]"] {
        check(&format!("main :- catch(write_term(X,[variable_names({names})]),error(instantiation_error,_),Caught=yes),Caught==yes,var(X),write(ok),nl."), "ok\n", true);
    }
    for names in [
        "1",
        "bad",
        "[[]]",
        "[X-'X']",
        "[7=X]",
        "[f(a)=X]",
        "['X'=X|bad]",
        "[ok=ok,7=ok]",
    ] {
        check(&format!("main :- O=variable_names({names}),catch(write_term(X,[O]),error(domain_error(write_option,O),_),Caught=yes),Caught==yes,var(X),write(ok),nl."), "ok\n", true);
    }
}
#[test]
fn later_invalid_options_prevent_all_output() {
    check("main :- catch(write_term(X,[variable_names(['Named'=X]),quoted(_)]),error(instantiation_error,_),Caught=yes),Caught==yes,var(X),write(ok),nl.", "ok\n", true);
}
#[test]
fn boolean_option_variables_require_instantiation() {
    for name in ["quoted", "ignore_ops", "numbervars"] {
        check(&format!("main :- catch(write_term(a,[{name}(X)]),error(instantiation_error,_),Caught=yes),Caught==yes,var(X),write(ok),nl."), "ok\n", true);
    }
}
#[test]
fn unknown_options_with_variables_raise_domain_errors() {
    // WG17 56: an unknown option cannot become valid by instantiation.
    check("main :- O=unknown(X),catch(write_term(a,[O]),error(domain_error(write_option,O),_),A=yes),A==yes,catch(open('unused',read,_,[O]),error(domain_error(stream_option,O),_),B=yes),B==yes,catch(close(user_output,[O]),error(domain_error(close_option,O),_),C=yes),C==yes,var(X),write(ok),nl.", "ok\n", true);
}
#[test]
fn outer_option_lists_keep_list_type_errors() {
    check("main :- catch(write_term(a,not_a_list),error(type_error(list,not_a_list),_),A=yes),A==yes,catch(write_term(a,[quoted(true)|_]),error(instantiation_error,_),B=yes),B==yes,write(ok),nl.", "ok\n", true);
}
#[test]
fn braces_use_syntax_except_when_operators_are_ignored() {
    check("main :- write_term({a,b},[quoted(true)]),nl,write_term({{a}},[]),nl,write_canonical({a}),nl.", "{a , b}\n{{a}}\n'{}'(a)\n", true);
}
#[test]
fn unary_minus_parenthesizes_infix_operand() {
    // WG17 43–44: ^ binds more tightly than -, but parentheses are required.
    check(
        "main :- write_term(-X^2,[variable_names(['X'=X])]),nl,X=1,write_term(-X^2,[]),nl.",
        "- (X ^ 2)\n- (1 ^ 2)\n",
        true,
    );
}
#[test]
fn operator_atoms_and_bar_are_unambiguous_in_output() {
    check(
        "main :- write_term(f(+),[]),nl,op(1100,xfy,'|'),write_term('|'(a,b),[quoted(true)]),nl.",
        "f((+))\na | b\n",
        true,
    );
}
#[test]
fn named_variables_explicit_stream_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("named.pl");
    check(&format!("main :- open('{}',write,S),write_term(S,f(X,Y,X),[quoted(true),variable_names(['Alpha'=X,'Beta'=Y])]),put_char(S,'.'),close(S),open('{}',read,R),read_term(R,T,[variable_names(Names)]),close(R),T=f(A,B,A),A\\==B,Names=['Alpha'=A,'Beta'=B],var(X),var(Y),write(ok),nl.",path.display(),path.display()), "ok\n", true);
}

#[test]
fn integer_negative_powers_require_a_float_base() {
    for base in [-3, -2, 2, 3] {
        check(&format!("main :- catch(X is ({base})^(-1),error(type_error(float,{base}),_),Caught=yes),Caught==yes,var(X),write(ok),nl."), "ok\n", true);
    }
    check(
        "main :- X is 2.0^(-1),X==0.5,Y is 2^(-1.0),Y==0.5,Z is 2**(-1),Z==0.5,write(ok),nl.",
        "ok\n",
        true,
    );
}
#[test]
fn integer_power_exceptional_bases_keep_integer_results() {
    check("main :- A is 1^(-7),A==1,B is (-1)^(-7),B== -1,C is (-1)^(-8),C==1,D is 0^0,D==1,catch(_ is 0^(-1),error(evaluation_error(undefined),_),Caught=yes),Caught==yes,write(ok),nl.", "ok\n", true);
}
#[test]
fn processor_limit_and_unknown_flag_errors() {
    check("main :- current_prolog_flag(max_arity,A),N is A+1,catch(functor(_,foo,N),error(representation_error(max_arity),_),C=yes),C==yes,catch(set_prolog_flag(date,anything),error(domain_error(prolog_flag,date),_),D=yes),D==yes,write(ok),nl.", "ok\n", true);
}

#[test]
fn prefix_minus_distinguishes_numbers_from_structures() {
    check("main :- A = - (1),A=='-'(1),B = - -1,B=='-'(-1),C = -1,C== -1,write_term(A,[]),nl,write_term(B,[]),nl,write_canonical(A),nl.", "- (1)\n- -1\n'-'(1)\n", true);
}
#[test]
fn bar_operator_round_trips_without_changing_list_tails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bar.pl");
    check(&format!("main :- op(1100,xfy,'|'),open('{}',write,W),write_term(W,'|'(a,'|'(b,c)),[quoted(true)]),put_char(W,'.'),close(W),open('{}',read,R),read(R,T),close(R),T=='|'(a,'|'(b,c)),[a|b]=='.'(a,b),write(ok),nl.",path.display(),path.display()), "ok\n", true);
}

#[test]
fn negative_integer_power_matrix_including_large_exponents() {
    use lam::machine::{
        arithmetic::MIN_INTEGER,
        error_handling::MachineError,
        numeric::{apply_binary, Number},
        term::Term,
    };
    for base in -16..=16 {
        for exponent in [-1, -2, -3, -100, MIN_INTEGER, MIN_INTEGER + 1] {
            let result = apply_binary("^", Number::Integer(base), Number::Integer(exponent));
            match base {
                1 => assert_eq!(result.unwrap().term(), Term::Const(1)),
                -1 => assert_eq!(
                    result.unwrap().term(),
                    Term::Const(if exponent % 2 == 0 { 1 } else { -1 })
                ),
                0 => assert!(
                    matches!(result, Err(MachineError::ArithmeticError(s)) if s == "undefined")
                ),
                _ => assert_eq!(
                    format!("{:?}", result.unwrap_err()),
                    format!("{:?}", MachineError::type_error("float", Term::Const(base)))
                ),
            }
        }
    }
}
#[test]
fn empty_and_layout_only_sources_are_valid_texts() {
    for source in [
        "",
        "  \n\t",
        "% comment without newline",
        "/* comment */ \n",
    ] {
        assert!(lam::prolog::parser::parse_program(source)
            .unwrap()
            .is_empty());
    }
}
#[test]
fn variable_iterated_goal_is_not_instantiated_to_existential() {
    check("main :- catch(bagof(X,G,_),error(instantiation_error,_),Caught=yes),Caught==yes,var(G),var(X),bagof(Y,Z^(Z=ok,Y=answer),[answer]),var(Z),write(ok),nl.", "ok\n", true);
}
#[test]
fn asserted_variable_body_is_converted_to_call() {
    check("main :- assertz((p(X):-X)),clause(p(Y),Body),Body==call(Y),p(true),catch(p(1),error(type_error(callable,1),_),Caught=yes),Caught==yes,write(ok),nl.", "ok\n", true);
}
#[test]
fn cyclic_name_lists_are_rejected_without_output() {
    check("main :- Names=['Name'=X|Names],catch(write_term(X,[variable_names(Names)]),error(domain_error(write_option,_),_),Caught=yes),Caught==yes,var(X),write(ok),nl.", "ok\n", true);
}

#[test]
fn body_conversion_recurses_only_through_control_constructs() {
    check(":- dynamic p/1. p(X) :- X. main :- clause(p(Y),B),B==call(Y),assertz((q(X):-(true,X;call(X)))),clause(q(Z),C),C==((true,call(Z));call(Z)),assertz((r(X):-(X->true;fail))),clause(r(A),D),D==(call(A)->true;fail),write(ok),nl.", "ok\n", true);
}
