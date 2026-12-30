% Nested lists include empty sublists at each branch.
nest_f(0,X,X).
nest_f(D,X,[L,[],[R]]) :-
    D > 0, E is D-1, A is 2*X, B is A+1, nest_f(E,A,L), nest_f(E,B,R).

flat_dl([],T,T).
flat_dl([X|Xs],A,B) :- flat_dl(X,A,C), flat_dl(Xs,C,B).
flat_dl(X,[X|T],T) :- integer(X).

bench_case(L) :- nest_f(9,0,T), flat_dl(T,L,[]).
sequence_f(512,[]).
sequence_f(I,[I|Xs]) :- J is I+1, sequence_f(J,Xs).
bench_check :- bench_case(L), !, sequence_f(0,L).

?- bench_check.
