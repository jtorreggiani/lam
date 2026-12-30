transform(add,K,X,Y) :- Y is K+X.
transform(add,K,X,Y) :- Y is K-X.
apply_all(0,_,0) :- !.
apply_all(N,F,S) :-
    findall(Y,call(F,N,Y),[A,B]),
    K is N-1, apply_all(K,F,T), S is A+B+T.
bench_check :- apply_all(500,transform(add,7),7000).
