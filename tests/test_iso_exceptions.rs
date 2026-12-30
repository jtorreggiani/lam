#![cfg(feature = "prolog")]
use lam::{
    machine::{core::Machine, error_handling::MachineError},
    prolog::compiler::compile_prolog,
};
mod support;
use support::check;

#[test]
fn catch_restores_bindings_and_preserves_the_ball() {
    check(
        "main :- catch((X=before, throw(ball(X))), ball(Y), (var(X),write(Y))), nl.",
        "before\n",
        true,
    );
    check(
        "main :- catch((X=a, throw(b)), X, write(X)), nl.",
        "b\n",
        true,
    );
    check(
        "main :- catch((X=a, !, throw(ball(X))), ball(Y), (var(X),write(Y))), nl.",
        "a\n",
        true,
    );
}
#[test]
fn nearest_matching_handler_and_rethrow() {
    check(
        "main :- catch(catch(throw(a),b,write(bad)),a,write(ok)), nl.",
        "ok\n",
        true,
    );
    check(
        "main :- catch(catch(throw(a),a,throw(b)),b,write(ok)), nl.",
        "ok\n",
        true,
    );
    check("main :- catch(catch(throw(pair(a,b)),pair(X,c),write(bad)),pair(a,b),(var(X),write(ok))), nl.", "ok\n", true);
}
#[test]
fn handler_is_restored_on_redo_and_inactive_after_success() {
    check(
        "main :- catch((X=1;throw(ball)),ball,X=2), write(X), nl, fail.",
        "1\n2\nfalse.\n",
        false,
    );
    check(
        "main :- catch((catch(true,a,write(bad)),throw(a)),a,write(ok)), nl.",
        "ok\n",
        true,
    );
    check(
        "main :- catch((catch((true;throw(a)),a,write(inner)),fail),a,write(bad)).",
        "innerfalse.\n",
        false,
    );
}
#[test]
fn failure_does_not_invoke_recovery_and_recovery_can_fail_or_branch() {
    check("main :- catch(fail,_,write(bad)).", "false.\n", false);
    check(
        "p :- catch(throw(a),a,fail). p :- write(ok). main :- p,nl.",
        "ok\n",
        true,
    );
    check(
        "p :- catch(throw(a),a,call('=',1,2)). p :- write(ok). main :- p,nl.",
        "ok\n",
        true,
    );
    check(
        "main :- catch(throw(a),a,(X=1;X=2)), write(X),nl,fail.",
        "1\n2\nfalse.\n",
        false,
    );
}
#[test]
fn catch_and_recovery_are_cut_opaque() {
    check(
        "p :- catch((!,fail),_,true). p :- write(ok). main :- p,nl.",
        "ok\n",
        true,
    );
    check(
        "p :- catch(throw(a),a,(!,fail)). p :- write(ok). main :- p,nl.",
        "ok\n",
        true,
    );
    check(
        "a(1). a(2). main :- a(X),catch(throw(a),a,!),write(X),nl,fail.",
        "1\n2\nfalse.\n",
        false,
    );
}
#[test]
fn thrown_variables_are_fresh_and_keep_internal_sharing() {
    check(
        "main :- catch(throw(pair(X,X)),pair(A,B),(A=ok,var(X),write(B))), nl.",
        "ok\n",
        true,
    );
    check(
        "main :- catch((X=f(Y),throw(pair(X,Y))),pair(f(A),B),(A=ok,write(B),var(X),var(Y))),nl.",
        "ok\n",
        true,
    );
}
#[test]
fn meta_call_errors_are_catchable() {
    check(
        "main :- catch(call(X),error(instantiation_error,_),write(ok)),nl.",
        "ok\n",
        true,
    );
    check(
        "main :- catch(call(1),error(type_error(callable,1),_),write(ok)),nl.",
        "ok\n",
        true,
    );
    check(
        "main :- catch(throw(X),error(instantiation_error,_),write(ok)),nl.",
        "ok\n",
        true,
    );
    check(
        "main :- catch(catch(throw(a),a,call(X)),error(instantiation_error,_),write(ok)),nl.",
        "ok\n",
        true,
    );
}
#[test]
fn exception_does_not_retry_unrelated_alternatives() {
    let (code, _) = compile_prolog("p :- throw(a). p. main :- p.").unwrap();
    assert!(matches!(
        Machine::new(10, code).run(),
        Err(MachineError::Exception(_))
    ));
}

#[test]
fn cyclic_exception_graphs_survive_unwinding() {
    check(
        "main :- catch((X=f(X),throw(ball(X))),ball(Y),(var(X),Y=f(Z),Z=f(_),write(ok))),nl.",
        "ok\n",
        true,
    );
}

#[test]
fn immediate_rethrows_do_not_recurse_on_the_host_stack() {
    let source = "layer(0) :- throw(ball). layer(N) :- N>0,M is N-1,catch(layer(M),ball,throw(ball)). main :- catch(layer(1000),ball,true).";
    let (code, _) = compile_prolog(source).unwrap();
    Machine::new(10, code).run().unwrap();
}

#[test]
fn invalid_control_reports_the_whole_callable_term_before_any_goal_runs() {
    check("main :- catch(call((write(bad),1)),error(type_error(callable,(write(bad),1)),_),write(ok)),nl.", "ok\n", true);
}
