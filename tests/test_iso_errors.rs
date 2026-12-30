#![cfg(feature = "prolog")]
mod support;
use support::check;
#[test]
fn arithmetic_and_existence_errors_are_catchable() {
    for (goal, formal) in [
        ("X is 1//0", "evaluation_error(zero_divisor)"),
        (
            "X is 1152921504606846975+1",
            "evaluation_error(int_overflow)",
        ),
        ("X is Y+1", "instantiation_error"),
        ("X is floor(1)", "type_error(float,1)"),
        ("X is 1.5//2", "type_error(integer,1.5)"),
        ("X is wat(1)", "type_error(evaluable,wat/1)"),
        ("X is sqrt(-1)", "evaluation_error(undefined)"),
        ("missing(a)", "existence_error(procedure,missing/1)"),
    ] {
        check(
            &format!("main :- catch(({goal}),error({formal},_),write(ok)),nl."),
            "ok\n",
            true,
        );
    }
    check("p :- missing. main :- catch(p,error(existence_error(procedure,missing/0),_),write(ok)),nl.","ok\n",true);
}
#[test]
fn extended_numeric_functions() {
    check("main :- X is sqrt(9)+sin(0)+cos(0),Y is '^'(2,10),Z is '<<'(3,4),write(X),nl,write(Y),nl,write(Z),nl.","4.0\n1024\n48\n",true);
}
