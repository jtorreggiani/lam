#![cfg(feature = "prolog")]
mod support;
use support::check;
#[test]
fn once_keeps_first_answer_and_preserves_outer_choices() {
    check("p(a). p(b). main :- findall(X,once(p(X)),[a]),findall(X,(once(p(_)),(X=1;X=2)),[1,2]),write(ok),nl.","ok\n",true);
}
#[test]
fn once_is_opaque_to_cut_and_failed_bindings() {
    check("main :- findall(X,((X=a;X=b),once(!)),[a,b]),(once((X=bad,fail));true),var(X),write(ok),nl.","ok\n",true);
}
#[test]
fn once_metacalls_errors_and_exceptions() {
    check("main :- call(once,true),G=once((X=1;X=2)),call(G),X==1,catch(once(_),error(instantiation_error,_),true),catch(once(42),error(type_error(callable,42),_),true),catch(once(throw(ball)),ball,true),write(ok),nl.","ok\n",true);
}
