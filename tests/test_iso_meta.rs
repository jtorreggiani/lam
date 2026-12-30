#![cfg(feature = "prolog")]
use lam::{
    machine::{core::Machine, error_handling::MachineError, instruction::Instruction, term::Term},
    prolog::compiler::compile_prolog,
};
mod support;
use support::check;

#[test]
fn closures_append_arguments_and_preserve_aliasing() {
    check(
        "p(a,b). main :- F=p(a), call(F,X), write(X), nl.",
        "b\n",
        true,
    );
    check("main :- call('=',X,Y), X=ok, write(Y), nl.", "ok\n", true);
    check(
        "p(a,b,c,d,e,f,g). main :- call(p,a,b,c,d,e,f,g), write(ok), nl.",
        "ok\n",
        true,
    );
    check(
        "p(a,b,c,d,e,f,g). main :- call(p(a,b,c),d,e,f,g), write(ok), nl.",
        "ok\n",
        true,
    );
}
#[test]
fn variable_goals_and_nested_calls_share_bindings() {
    check(
        "p(1). p(2). run(G) :- G. main :- run(p(X)), write(X), nl, fail.",
        "1\n2\nfalse.\n",
        false,
    );
    check(
        "main :- G=(X=ok, write(X)), call(call(G)), nl.",
        "ok\n",
        true,
    );
    check(
        "main :- call(is(X, +(2,3))), call(integer,X), write(X), nl.",
        "5\n",
        true,
    );
}
#[test]
fn meta_cuts_are_opaque_to_the_caller_and_transparent_within_the_goal() {
    check(
        "a(1). a(2). main :- a(X), call(!), write(X), nl, fail.",
        "1\n2\nfalse.\n",
        false,
    );
    check(
        "p :- call((!,fail)). p :- write(ok). main :- p,nl.",
        "ok\n",
        true,
    );
    check(
        "main :- call(((X=1; X=2), !)), write(X), nl, fail.",
        "1\nfalse.\n",
        false,
    );
    check(
        "p :- G=!, G, fail. p :- write(ok). main :- p,nl.",
        "ok\n",
        true,
    );
    check(
        "main :- G=!, call(((X=1;X=2),G)), write(X), nl, fail.",
        "1\nfalse.\n",
        false,
    );
}
#[test]
fn conditions_negation_and_repeat_work_through_meta_calls() {
    check(
        "main :- call(((X=1;X=2) -> write(X); write(bad))), nl.",
        "1\n",
        true,
    );
    check(
        "main :- call((\\+ (X=1,fail),var(X))), write(ok), nl.",
        "ok\n",
        true,
    );
    check("main :- call((repeat, !)), write(ok), nl.", "ok\n", true);
    check(
        "main :- call(';',fail,true), call('->',true,true), write(ok), nl.",
        "ok\n",
        true,
    );
}
#[test]
fn invalid_calls_are_hard_structured_errors() {
    for (source, formal) in [
        ("main :- call(X).", "instantiation_error"),
        ("main :- X.", "instantiation_error"),
        ("main :- call(1).", "type_error"),
        ("main :- call((fail,1)).", "type_error"),
        ("main :- call(1,a).", "type_error"),
        ("main :- \\+ call(1).", "type_error"),
    ] {
        let (code, _) = compile_prolog(source).unwrap();
        match Machine::new(0, code).run().unwrap_err() {
            MachineError::Exception(Term::Compound(f, args)) => {
                assert_eq!(f.as_ref(), "error");
                let actual = match &args[0] {
                    Term::Str(s) | Term::Compound(s, _) => s.as_ref(),
                    _ => panic!(),
                };
                assert_eq!(actual, formal, "{source}");
            }
            other => panic!("{source}: {other:?}"),
        }
    }
}
#[test]
fn dynamic_arity_grows_register_file() {
    let (code, _) =
        compile_prolog("p(a,b,c,d,e,f,g,h,i,j,k,l). main :- call(p(a,b,c,d,e,f,g,h,i,j,k),l).")
            .unwrap();
    Machine::new(0, code).run().unwrap();
}
#[test]
fn templates_are_reused_across_values_and_variable_activations() {
    fn run(n: usize) -> usize {
        let source =
            format!("loop(0). loop(N) :- N>0, call((M is N-1,true)), loop(M). main :- loop({n}).");
        let (code, _) = compile_prolog(&source).unwrap();
        let mut machine = Machine::new(10, code);
        let original = machine.code.len();
        machine.run().unwrap();
        machine.code.len() - original
    }
    assert_eq!(run(2), run(10000));
}
#[test]
fn a_final_meta_instruction_returns_to_original_end_of_program() {
    let mut machine = Machine::new(
        0,
        vec![Instruction::MetaCall {
            args: vec![Term::Str("true".into())].into(),
        }],
    );
    machine.run().unwrap();
    assert!(machine.control_stack.is_empty());
    assert!(machine.var_base_stack.is_empty());
}

#[test]
fn every_standard_call_arity_appends_in_order() {
    for arity in 1..=8 {
        let supplied = (1..arity).map(|i| format!(",{i}")).collect::<String>();
        let head = (1..arity)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let source = if arity == 1 {
            "p. main :- call(p),write(ok),nl.".to_string()
        } else {
            format!("p({head}). main :- call(p{supplied}),write(ok),nl.")
        };
        check(&source, "ok\n", true);
    }
}

#[test]
fn conversion_uses_entry_bindings_but_preserves_later_variable_meta_calls() {
    check(
        "main :- call(((X=1;X=2),G=!,G)),write(X),nl,fail.",
        "1\n2\nfalse.\n",
        false,
    );
    check(
        "main :- A=(X=1;X=2),B=!,call((A,B)),write(X),nl,fail.",
        "1\nfalse.\n",
        false,
    );
    check(
        "main :- X=1,catch(call((write(bad),X)),error(type_error(callable,_),_),write(ok)),nl.",
        "ok\n",
        true,
    );
}
