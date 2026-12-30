#![cfg(feature = "prolog")]
mod support;
use support::check;
#[test]
fn identity_order_and_sorting() {
    check(
        "main :- X==X, X\\==Y, X@<a, 100.0@<1, 1@<a, a@<f(a), compare(C,f(1),f(2)), write(C),nl.",
        "<\n",
        true,
    );
    check(
        "main :- sort([b,1,a,b,2.0,1],S),write(S),nl,keysort([b-1,a-2,b-3],K),write(K),nl.",
        "[2.0, 1, a, b]\n[a-2, b-1, b-3]\n",
        true,
    );
}
#[test]
fn occurrence_checks_and_nonunifiability_do_not_leak_bindings() {
    check("main :- (unify_with_occurs_check(X,f(X))->fail;var(X)), (f(X,a)\\=f(b,c)),var(X),write(ok),nl.","ok\n",true);
    check("main :- subsumes_term(f(X,X),f(a,a)),var(X), \\+ subsumes_term(f(X,X),f(A,B)),var(A),var(B),write(ok),nl.","ok\n",true);
}
#[test]
fn construction_and_decomposition() {
    check(
        "main :- functor(T,f,2),arg(1,T,a),arg(2,T,b),T=..L,write(L),nl,U=..[g,a,b],write(U),nl.",
        "[f, a, b]\ng(a, b)\n",
        true,
    );
    check(
        "main :- functor(1.5,F,N),write(F),write(N),nl.",
        "1.50\n",
        true,
    );
}
#[test]
fn copying_sharing_and_cycles() {
    check("main :- copy_term(f(X,X),f(A,B)),A=ok,B==ok,var(X),term_variables(f(X,Y,X),V),V=[X,Y],write(ok),nl.","ok\n",true);
    check("main :- X=f(X),ground(X),\\+acyclic_term(X),copy_term(X,Y),Y=f(Z),Z==Y,term_variables(Y,[]),write(ok),nl.","ok\n",true);
}
#[test]
fn library_errors_are_catchable() {
    check("main :- catch(arg(-1,f(a),_),error(domain_error(not_less_than_zero,-1),_),true), catch(functor(_,f,_),error(instantiation_error,_),true), catch(sort([a|bad],_),error(type_error(list,_),_),true),write(ok),nl.","ok\n",true);
}
