#![cfg(feature = "prolog")]
//! First conformance milestone. These tests are deliberately NOT a claim of
//! complete ISO/IEC 13211-1 conformance; see docs/ISO_CONFORMANCE.md.
use lam::machine::{
    core::Machine,
    numeric::{Float, Number},
};
use lam::prolog::compiler::compile_prolog;
use std::process::{Command, Output};

fn run(source: &str, compiled: bool) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("iso.pl");
    std::fs::write(&path, source).unwrap();
    let binary = env!("CARGO_BIN_EXE_lamc");
    if compiled {
        let result = Command::new(binary).arg(&path).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        Command::new(binary)
            .arg(path.with_extension("lam"))
            .output()
            .unwrap()
    } else {
        Command::new(binary)
            .arg(path)
            .arg("--execute")
            .output()
            .unwrap()
    }
}
fn succeeds(source: &str) {
    for compiled in [false, true] {
        let result = run(source, compiled);
        assert!(
            result.status.success(),
            "compiled={compiled}, source={source}, stderr={}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
#[test]
fn division_operators_and_result_types() {
    succeeds("main :- A is 7 / 2, A = 3.5, float(A), B is 4 / 2, B = 2.0, C is -7 // 3, C = -2, integer(C), D is -7 div 3, D = -3, E is -7 rem 3, E = -1, F is -7 mod 3, F = 2, G is 7 div -3, G = -3, H is 7 mod -3, H = -2, I is 7 rem -3, I = 1.");
}
#[test]
fn float_syntax_and_nested_cached_expressions() {
    succeeds("main :- A is 1 + float(2), A = 3.0, B is 2 * abs(-3), B = 6, C is 1.25e2 + 0.5, C = 125.5, D is -1.25E-2, D = -0.0125, E is +3, E = 3.");
}
#[test]
fn unification_and_numeric_equality_are_distinct() {
    succeeds("main :- 1 =:= 1.0, 1.0 =:= 1, 2 > 1.5, 1.5 < 2, 1.0 =< 1, 1 >= 1.0.");
    for source in ["main :- 1 = 1.0.", "main :- 1 is 1.0.", "main :- 1.0 is 1."] {
        for compiled in [false, true] {
            assert!(!run(source, compiled).status.success());
        }
    }
}
#[test]
fn mixed_comparisons_preserve_integer_precision() {
    succeeds("main :- 9007199254740993 > 9007199254740992.0, 9007199254740993 =\\= 9007199254740992.0, -9007199254740993 < -9007199254740992.0, 1152921504606846975 < 1152921504606846976.0, -1152921504606846976 =:= -1152921504606846976.0.");
}
#[test]
fn query_variables_and_choice_points_are_independent() {
    for compiled in [false, true] {
        let result = run("p(1). p(2). ?- p(X). ?- X = 2.", compiled);
        assert!(result.status.success());
        let out = String::from_utf8(result.stdout).unwrap();
        assert!(out.ends_with("X = 1\nX = 2\n"), "{out}");
        let result = run("p(1). p(2). ?- p(X). ?- fail.", compiled);
        let out = String::from_utf8(result.stdout).unwrap();
        assert_eq!(out.matches("X = ").count(), 1, "{out}");
    }
}
#[test]
fn builtin_names_include_arity() {
    succeeds("is(a). write(a,b,c). main :- is(a), write(a,b,c).");
    let result = run("main :- nl(1).", false);
    assert!(!result.status.success());
}
#[test]
fn type_tests_dereference_variables() {
    succeeds("main :- var(X), X = 1.0, nonvar(X), float(X), number(X), atomic(X), atom(a), compound(f(a)), callable(f(a)), callable(a).");
    for goal in [
        "integer(1.0)",
        "float(1)",
        "atom(1)",
        "number(a)",
        "callable(1)",
        "compound([])",
        "var(a)",
    ] {
        assert!(!run(&format!("main :- {goal}."), false).status.success());
    }
}
#[test]
fn numeric_errors_are_hard_errors() {
    for expr in [
        "1 / 0",
        "1.0 / 0.0",
        "1.0 // 2",
        "1 div 0",
        "1 rem 0",
        "1.0 mod 2",
        "1.0e308 * 1.0e308",
        "1.0e-300 * 1.0e-300",
        "1.0e-300 / 1.0e300",
    ] {
        let source = format!("p(X) :- X is {expr}. p(0). main :- p(X).");
        for compiled in [false, true] {
            let result = run(&source, compiled);
            assert!(!result.status.success(), "{source}");
            assert!(!String::from_utf8_lossy(&result.stderr).contains("panicked"));
        }
    }
}
#[test]
fn rounding_and_conversion_functions() {
    succeeds("main :- A is floor(-2.5), A = -3, B is ceiling(-2.5), B = -2, C is truncate(-2.5), C = -2, D is round(-2.5), D = -3, E is float_integer_part(-2.5), E = -2.0, F is float_fractional_part(-2.5), F = -0.5, G is sign(-2.5), G = -1.0.");
}
#[test]
fn comments_and_empty_programs() {
    succeeds("/* leading\n comment */ main :- X is 8/* denominator */ // 2, X = 4. % last line");
    assert!(compile_prolog("/* an empty program */").unwrap().0.len() == 1);
    assert!(compile_prolog("/* unterminated").is_err());
}
#[test]
fn float_loading_falls_back_before_execution() {
    let (code, _) = compile_prolog("main :- X is 1 / 2, X = 0.5.").unwrap();
    assert!(!lam::machine::Program::load(code.clone()).is_lowered());
    Machine::new(3, code).run().unwrap();
    let (code, _) = compile_prolog("main :- X is 8 // 2, X = 4.").unwrap();
    lowering::lowered(&code)
        .run()
        .unwrap();
}
#[test]
fn finite_float_representation_and_comparison_boundaries() {
    assert!(Float::new(f64::NAN).is_err());
    assert!(Float::new(f64::INFINITY).is_err());
    assert_eq!(Float::new(-0.0).unwrap(), Float::new(0.0).unwrap());
    assert!(Number::Integer(9007199254740993) > Number::float(9007199254740992.0).unwrap());
}

#[test]
fn float_text_preserves_its_type_and_rejects_underflow() {
    for value in [1.0e100, 1.0e-100, 0.0, -12.5] {
        let value = Float::new(value).unwrap();
        let source = value.to_string();
        let term = lam::prolog::parser::parse_term(&source).unwrap();
        assert_eq!(term, lam::prolog::ast::Term::Float(value));
    }
    assert!(compile_prolog("main :- X = 1.0e-400.").is_err());
    assert!(Float::parse_literal("1.0e-400").is_err());
}

#[test]
fn mixed_arithmetic_matches_small_exact_rationals() {
    use lam::machine::numeric::apply_binary;
    // Half-integers are exactly representable, so scaled integer arithmetic
    // supplies an independent oracle rather than repeating float operations.
    for a in -64i64..=64 {
        for twice_b in -64i64..=64 {
            let b = Number::float(twice_b as f64 / 2.0).unwrap();
            let lhs = Number::Integer(a);
            for (op, twice_expected) in [
                ("+", 2 * a + twice_b),
                ("-", 2 * a - twice_b),
                ("*", a * twice_b),
            ] {
                let result = apply_binary(op, lhs, b).unwrap();
                assert!(matches!(result, Number::Float(_)));
                assert_eq!(result.as_float(), twice_expected as f64 / 2.0);
            }
            assert_eq!(lhs.partial_cmp(&b), Some((2 * a).cmp(&twice_b)));
            assert_eq!(b.partial_cmp(&lhs), Some(twice_b.cmp(&(2 * a))));
        }
    }
}

#[test]
fn bound_float_expressions_and_min_max_preserve_types() {
    succeeds("main :- E = 1 / 2, X is E + 1, X = 1.5, A is min(2,3.0), A = 2, B is max(2,3.0), B = 3.0, C is min(2.0,2), C = 2.0.");
}

#[path = "support/lowering.rs"]
mod lowering;
