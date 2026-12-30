#![cfg(feature = "prolog")]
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

#[test]
fn clause_scans_rollback_partial_matches_and_keep_the_entry_view() {
    check(":- dynamic pair/2. pair(a,b). pair(c,c). pair(c,c). main :- findall(X,clause(pair(X,X),true),[c,c]),findall(Y,retract(pair(Y,Y)),[c,c]),pair(a,b),write(ok),nl.","ok\n",true);
    check(":- dynamic p/1. p(a). p(b). main :- clause(p(X),true),(X=a -> retract(p(b)),assertz(p(c)) ; true),write(X),nl,fail.","a\nb\nfalse.\n",false);
    check(":- dynamic p/1. p(a). p(b). main :- once(retract(p(_))),findall(X,p(X),[b]),write(ok),nl.","ok\n",true);
    check(":- dynamic p/1. p(a). p(b). main :- (retract(p(z));clause(p(b),true)),write(ok),nl.","ok\n",true);
}

#[test]
fn database_retries_restore_scopes_and_discard_inner_choices() {
    check(":- dynamic p/1. p(a). p(b). p(c). main :- findall(X,(retract(p(X)),(X=a->assertz(p(d));true)),[a,b,c]),findall(Y,p(Y),[d]),write(ok),nl.","ok\n",true);
    check(":- dynamic p/1. p(a). p(b). main :- catch((retract(p(X)),throw(X)),a,true),var(X),findall(Y,p(Y),[b]),write(ok),nl.","ok\n",true);
    check(":- dynamic p/1. p(a). p(b). main :- findall(X,(clause(p(X),true);X=c),[a,b,c]),write(ok),nl.","ok\n",true);
}

#[test]
fn nested_collectors_restore_program_state_on_all_exits() {
    check(
        ":- dynamic event/1. step(a). step(b).
        main :- findall(L,(step(X),findall(Y,(assertz(event(X)),Y=X),L)),[[a],[b]]),
                var(X),var(Y),findall(Z,(assertz(event(failed)),fail),[]),var(Z),
                catch(findall(T,(T=done;assertz(event(thrown)),throw(stop)),_),stop,true),
                var(T),findall(E,event(E),[a,b,failed,thrown]),write(ok),nl.",
        "ok\n",true);
}

#[test]
fn collected_changes_invalidate_cached_calls_and_keep_outer_alternatives(){
    check(
        ":- dynamic item/1. item(before). fetch_item(X) :- item(X).
         select(left). select(right).
         main :- fetch_item(before),select(K),
                 (K=left -> findall(X,(retract(item(X)),assertz(item(after))),[before]), fail
                          ; fetch_item(after),write(ok),nl).",
        "ok\n",true);
}
