% Takeuchi recursion with the classic return-Z base case.
tak(X,Y,Z,Z) :- X =< Y, !.
tak(X,Y,Z,R) :-
    A is X-1, B is Y-1, C is Z-1,
    tak(A,Y,Z,U), tak(B,Z,X,V), tak(C,X,Y,W),
    tak(U,V,W,R).

bench_case(R) :- tak(18,12,6,R).
bench_check :- bench_case(R), !, R=7.

?- bench_check.
