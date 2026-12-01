use lam::machine::arithmetic::{evaluate, parse_expression, MAX_INTEGER, MIN_INTEGER};
use lam::machine::core::Machine;
use lam::machine::error_handling::MachineError;
use lam::machine::heap::HeapMachine;
use lam::machine::instruction::{CmpOp, Instruction};
use lam::machine::instruction_parser::parse_instructions;
use lam::machine::term::Term;
use lam::prolog::compiler::compile_prolog;
use std::process::Command;

// Exercise both actual CLI paths, including instruction serialization/parsing.
fn assert_answer(expr: &str, answer: i64) {
    let dir = tempfile::tempdir().unwrap();
    let pl = dir.path().join("number.pl");
    std::fs::write(&pl, format!("?- X is {expr}.\n")).unwrap();
    let binary = env!("CARGO_BIN_EXE_lamc");
    let direct = Command::new(binary).arg(&pl).arg("--execute").output().unwrap();
    assert!(direct.status.success(), "{expr}: {:?}", direct);
    assert_eq!(String::from_utf8(direct.stdout).unwrap(), format!("X = {answer}\n"));
    assert!(Command::new(binary).arg(&pl).output().unwrap().status.success());
    let compiled = Command::new(binary).arg(pl.with_extension("lam")).output().unwrap();
    assert!(compiled.status.success(), "{expr}: {:?}", compiled);
    assert_eq!(String::from_utf8(compiled.stdout).unwrap().lines().skip(1).collect::<Vec<_>>(), vec![format!("X = {answer}")]);
}

#[test]
fn numeric_results_match_through_both_cli_paths() {
    for (expr, expected) in [
        ("2147483647 + 1", 2147483648),
        ("4294967296 * 2", 8589934592),
        ("1152921504606846975", MAX_INTEGER),
        ("-1152921504606846976", MIN_INTEGER),
        ("-7 // 3", -2),
        ("7 // -3", -2),
        ("-7 // -3", 2),
        ("7 mod 3", 1),
        ("-7 mod 3", 2),
        ("7 mod -3", -2),
        ("-7 mod -3", -1),
        ("-1152921504606846976 mod -1", 0),
        ("-1152921504606846976 // 1", MIN_INTEGER),
        ("(8 + 4) * 3 - 2", 34),
    ] { assert_answer(expr, expected); }
}

fn both_errors(source: &str) {
    let (code, _) = compile_prolog(source).unwrap();
    let text = code.iter().map(|i| format!("{i}\n")).collect::<String>();
    let roundtrip = parse_instructions(&text).unwrap();
    assert_eq!(code, roundtrip);
    let legacy = Machine::new(10, roundtrip).run().unwrap_err();
    let heap = HeapMachine::try_new(&code).expect("must exercise heap engine").run().unwrap_err();
    assert!(matches!(legacy, MachineError::ArithmeticError(_)), "{legacy:?}");
    assert!(matches!(heap, MachineError::ArithmeticError(_)), "{heap:?}");
    assert!(!legacy.is_failure());
    assert!(!heap.is_failure());
}

#[test]
fn arithmetic_errors_do_not_wrap_panic_or_backtrack() {
    for expr in [
        "1152921504606846975 + 1",
        "-1152921504606846976 - 1",
        "1152921504606846975 * 1152921504606846975",
        "-1152921504606846976 // -1",
        "0 - (-1152921504606846976)",
        "1 // 0", "1 mod 0", "Y + 1",
    ] {
        both_errors(&format!("?- X is {expr}."));
        // A second clause must not mask the error by succeeding.
        both_errors(&format!("p(X) :- X is {expr}. p(42). ?- p(X)."));
    }
}

#[test]
fn comparisons_keep_large_values_and_builtin_paths_agree() {
    for op in [CmpOp::Lt, CmpOp::Gt, CmpOp::Le, CmpOp::Ge, CmpOp::Eq, CmpOp::Ne] {
        let (a, b) = (4294967296, 0);
        let expected = op.holds(a, b);
        for fused in [true, false] {
            let instruction = if fused {
                Instruction::Compare { op, lhs: Term::Const(a), rhs: Term::Const(b) }
            } else {
                Instruction::CallArgs { predicate: op.symbol().into(), args: vec![Term::Const(a), Term::Const(b)].into() }
            };
            let code = vec![instruction, Instruction::Halt];
            assert_eq!(Machine::new(10, code.clone()).run().is_ok(), expected);
            assert_eq!(HeapMachine::try_new(&code).unwrap().run().is_ok(), expected);
        }
    }
}

#[test]
fn numeric_literals_and_standalone_evaluator_obey_range() {
    for expr in ["1152921504606846976", "-1152921504606846977", "999999999999999999999999999"] {
        assert!(compile_prolog(&format!("?- X = {expr}.")).is_err());
        assert!(parse_instructions(&format!("PUT_CONST R0, {expr}")).is_err());
        assert!(parse_expression(expr).is_err());
    }
    let min = parse_expression("-1152921504606846976").unwrap();
    assert_eq!(evaluate(&min, &[]).unwrap(), MIN_INTEGER);
    for expr in ["1152921504606846975 + 1", "-1152921504606846976 / -1", "1 / 0"] {
        assert!(matches!(evaluate(&parse_expression(expr).unwrap(), &[]), Err(MachineError::ArithmeticError(_))));
    }
}

#[test]
fn bound_expression_terms_are_evaluated_in_both_engines() {
    let (code, _) = compile_prolog("?- E = 2147483647 + 1, X is E, X > 2147483647.").unwrap();
    Machine::new(10, code.clone()).run().unwrap();
    HeapMachine::try_new(&code).unwrap().run().unwrap();
}

#[test]
fn builtin_term_and_register_arithmetic_share_overflow_rules() {
    use lam::machine::arithmetic::Expression;
    let expr = Term::compound("+", vec![Term::Const(MAX_INTEGER), Term::Const(1)]);
    let mut machine = Machine::new(10, vec![]);
    assert!(matches!(machine.eval_arith_term(&expr), Err(MachineError::ArithmeticError(_))));
    let register_code = vec![Instruction::ArithmeticIs {
        target: 0,
        expression: Expression::Add(Box::new(Expression::Const(MAX_INTEGER)), Box::new(Expression::Const(1))),
    }];
    assert!(matches!(Machine::new(10, register_code).run(), Err(MachineError::ArithmeticError(_))));
    let builtin_code = vec![Instruction::CallArgs {
        predicate: "is".into(), args: vec![Term::Var(0), expr].into(),
    }, Instruction::Halt];
    assert!(matches!(Machine::new(10, builtin_code.clone()).run(), Err(MachineError::ArithmeticError(_))));
    assert!(matches!(HeapMachine::try_new(&builtin_code).unwrap().run(), Err(MachineError::ArithmeticError(_))));
}
