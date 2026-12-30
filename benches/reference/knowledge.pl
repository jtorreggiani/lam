% The driver supplies record(I, (I*37) mod 997) and size(N).
probe(0,_) :- !.
probe(K,N) :-
    I is (K*7919) mod N,
    record(I,V), V =:= (I*37) mod 997,
    J is K-1, probe(J,N).
absent(I) :- record(I,_), !, fail.
absent(_).
bench_check :- size(N), probe(100,N), absent(N).
