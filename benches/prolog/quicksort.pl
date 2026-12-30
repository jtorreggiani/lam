% First-pivot quicksort with a difference-list output.
partition_q([], _, [], []).
partition_q([X|Xs], P, [X|Ls], Rs) :- X < P, !, partition_q(Xs,P,Ls,Rs).
partition_q([X|Xs], P, Ls, [X|Rs]) :- partition_q(Xs,P,Ls,Rs).

qsort_dl([], T, T).
qsort_dl([P|Xs], A, B) :-
    partition_q(Xs,P,L,R), qsort_dl(L,A,[P|T]), qsort_dl(R,T,B).

sample_q(0, _, []).
sample_q(N, K, [K|Xs]) :-
    N > 0, M is N-1, J is (K+37) mod 128, sample_q(M,J,Xs).

bench_case(R) :- sample_q(256,53,Xs), qsort_dl(Xs,R,[]).

% The stride is coprime to 128. Every value must occur exactly twice.
check_q(128, []).
check_q(K, [K,K|Xs]) :- J is K+1, check_q(J,Xs).
bench_check :- bench_case(R), !, check_q(0,R).

?- bench_check.
