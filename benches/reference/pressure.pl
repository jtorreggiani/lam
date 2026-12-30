% Retain an alternative and a term across repeated allocations.
pick(left).
pick(right).
chunk(0,[]) :- !.
chunk(N,[pair(N,N)|Xs]) :- K is N-1, chunk(K,Xs).
loop(0,_) :- !.
loop(N,Keep) :-
    chunk(64,[pair(64,64)|_]),
    K is N-1, loop(K,Keep).
bench_check :-
    pick(X), Keep = saved(X),
    loop(1500,Keep), Keep = saved(right).
