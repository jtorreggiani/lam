mod support;
use support::check;
#[test]
fn assertion_order_retraction_and_abolition() {
    check(":- dynamic p/1. p(2). main :- asserta(p(1)),assertz(p(3)),findall(X,p(X),L),write(L),nl,retract(p(2)),findall(X,p(X),M),write(M),nl,abolish(p/1),\\+current_predicate(p/1).","[1, 2, 3]\n[1, 3]\n",true);
    check(
        "main :- assertz(q(a)),retract(q(a)),\\+q(_),current_predicate(q/1),write(ok),nl.",
        "ok\n",
        true,
    );
}
#[test]
fn asserted_rules_are_renamed_apart_and_visible_through_clause() {
    check(":- dynamic p/1. main :- assertz((p(X):-X=ok)),p(A),p(B),A==B,clause(p(Y),Body),call(Body),write(Y),nl.","ok\n",true);
}
#[test]
fn active_calls_keep_their_logical_update_view() {
    check(":- dynamic p/1. p(1).p(2). main :- p(X),(X=1->retract(p(2)),assertz(p(3));true),write(X),nl,fail.","1\n2\nfalse.\n",false);
    check(
        ":- dynamic p/1. p(1).p(2). main :- retract(p(X)),write(X),nl,fail.",
        "1\n2\nfalse.\n",
        false,
    );
}
#[test]
fn database_effects_survive_failure_collection_and_exceptions() {
    check(":- dynamic p/1. main :- (assertz(p(1)),fail;true),findall(X,(assertz(p(2)),X=ok),[ok]),catch((assertz(p(3)),throw(done)),done,true),findall(X,p(X),L),write(L),nl.","[1, 2, 3]\n",true);
}
#[test]
fn static_procedures_are_protected() {
    check("p(a). main :- catch(assertz(p(b)),error(permission_error(modify,static_procedure,p/1),_),true),catch(abolish(write/1),error(permission_error(modify,static_procedure,write/1),_),true),write(ok),nl.","ok\n",true);
}
