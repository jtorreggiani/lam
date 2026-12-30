use lam_core::machine::{
    instruction::Instruction::*, instruction_parser::parse_instructions, term::Term, Program,
};
use std::rc::Rc;

#[test]
fn scalar_fact_indices_preserve_aliases_and_retries_across_widths() {
    for width in [2, 4, 5, 12] {
        let mut code = Vec::new();
        let mut expected = Vec::new();
        for i in 0..16 {
            code.push(AssertClause {
                predicate: "rel".into(),
                address: 19 + i * 2,
            });
        }
        let mut args = vec![Term::Var(0); width];
        args[1] = Term::str("target");
        code.push(CallArgs {
            predicate: "rel".into(),
            args: args.into(),
        });
        code.push(PutVar {
            register: 0,
            var_id: 0,
            name: "V".into(),
        });
        code.push(Halt);
        for i in 0..16 {
            let key = Term::Const((i % 5) - 2);
            let mut fields = vec![key.clone(); width];
            fields[1] = Term::str(if i % 3 == 0 { "other" } else { "target" });
            if width > 2 && i % 4 == 0 {
                fields[width - 1] = Term::Const(99);
            } else if i % 3 != 0 {
                expected.push(vec![key]);
            }
            code.push(ClauseHead {
                nvars: 0,
                patterns: Rc::from(fields),
            });
            code.push(Proceed);
        }
        let text = code
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        let mut general = parse_instructions(&text).unwrap();
        // An unreachable general instruction preserves all clause addresses.
        general.push(PutConst {
            register: 0,
            value: 1,
        });
        let lowered = Program::<()>::load(code);
        let fallback = Program::<()>::load(general);
        assert!(lowered.is_lowered());
        assert!(!fallback.is_lowered());
        for program in [lowered, fallback] {
            assert_eq!(
                program.answers(1).collect::<Result<Vec<_>, _>>().unwrap(),
                expected
            );
        }
    }
}

#[test]
fn general_register_count_covers_implicit_and_explicit_operands() {
    use lam_core::machine::core::Vm;
    let args: Rc<[Term]> = vec![Term::Const(42); 15].into();
    for op in [
        ClauseHead {
            nvars: 0,
            patterns: args.clone(),
        },
        CallArgs {
            predicate: "wide".into(),
            args: args.clone(),
        },
        TailCallArgs {
            predicate: "wide".into(),
            args,
        },
        PutTerm {
            register: 14,
            term: Term::Const(1),
        },
        GetTerm {
            register: 14,
            term: Term::Const(1),
        },
    ] {
        assert_eq!(Vm::<()>::max_register_used(&[op]), Some(14));
    }
}
