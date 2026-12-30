#![cfg(feature = "prolog")]
//! Power boundary regressions: ISO 9.3.1 and Cor.2/Cor.3 9.3.10.
mod support;
use support::check;

#[test]
fn nonzero_power_underflow_is_an_error() {
    for expression in [
        "2.0^(-1075)",
        "2.0**(-1075)",
        "(-2.0)^(-1075)",
        "0.5^1075",
        "0.5**1075",
    ] {
        check(&format!("main :- catch(X is {expression},error(evaluation_error(underflow),_),Caught=yes),Caught==yes,var(X),write(ok),nl."), "ok\n", true);
    }
}
#[test]
fn subnormal_and_exact_zero_results_remain_valid() {
    check("main :- X is 2.0^(-1074),X>0.0,Y is 2.0**(-1074),X==Y,Z is 0.0^3,Z==0.0,A is 0.0^0,A==1.0,B is 0^0,B==1,write(ok),nl.", "ok\n", true);
}
#[test]
fn negative_float_base_retains_integer_exponent_parity() {
    for op in ["^", "**"] {
        check(&format!("main :- A is (-1.0){op}9007199254740993,A== -1.0,B is (-1.0){op}(-9007199254740993),B== -1.0,C is (-1.0){op}9007199254740992,C==1.0,write(ok),nl."), "ok\n", true);
    }
}
#[test]
fn power_domain_overflow_and_evaluated_operand_errors() {
    for (expression, formal) in [
        ("0.0^(-1)", "evaluation_error(undefined)"),
        ("(-2.0)^0.5", "evaluation_error(undefined)"),
        ("2.0^1024", "evaluation_error(float_overflow)"),
        ("2^60", "evaluation_error(int_overflow)"),
        ("(1+1)^(-1)", "type_error(float,2)"),
        ("2^X", "instantiation_error"),
    ] {
        check(&format!("main :- catch(_ is {expression},error({formal},_),Caught=yes),Caught==yes,write(ok),nl."), "ok\n", true);
    }
}
