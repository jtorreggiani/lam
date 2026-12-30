% Boyer-style rewriting to conditional form followed by case splitting.
normal(conj(A,B), R) :- normal(A,X), normal(B,Y), branch(X,Y,no,R).
normal(imp(A,B), R) :- normal(A,X), normal(B,Y), branch(X,Y,yes,R).
normal(eq(A,A), yes).
normal(eq(plus(A,zero),B), R) :- normal(eq(A,B),R).
normal(eq(A,B), pred(A,B)) :- atom(A), atom(B).

% Push a conditional test into its two branches.
branch(yes,A,_,A).
branch(no,_,B,B).
branch(pred(X,Y),A,B,ite(pred(X,Y),A,B)).
branch(ite(P,L,R),A,B,ite(P,X,Y)) :- branch(L,A,B,X), branch(R,A,B,Y).

known(P,[P|_]).
known(P,[_|Ps]) :- known(P,Ps).

valid(yes,_,_).
valid(pred(A,B),T,_) :- known(pred(A,B),T).
valid(ite(P,A,_),T,F) :- known(P,T), !, valid(A,T,F).
valid(ite(P,_,B),T,F) :- known(P,F), !, valid(B,T,F).
valid(ite(P,A,B),T,F) :- valid(A,[P|T],F), valid(B,T,[P|F]).

premises([X,Y],imp(X,Y)).
premises([X,Y,Z|Rest],conj(imp(X,Y),Tail)) :- premises([Y,Z|Rest],Tail).

bench_case(R) :-
    A=eq(plus(a,zero),b), Z=eq(h,i),
    premises([A,eq(b,c),eq(c,d),eq(d,e),eq(e,f),eq(f,g),eq(g,h),Z],P),
    normal(imp(P,imp(eq(a,b),Z)),R), valid(R,[],[]).

counterexample :- normal(imp(eq(a,b),eq(a,c)),R), valid(R,[],[]).
bench_check :- bench_case(R), !, R=ite(pred(a,b),_,_), reject_invalid.
reject_invalid :- counterexample, !, fail.
reject_invalid.

?- bench_check.
