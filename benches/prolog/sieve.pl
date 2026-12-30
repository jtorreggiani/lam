% Sieve of Eratosthenes for the integers 2 through 2000.
range_s(2001,[]).
range_s(I,[I|Xs]) :- I =< 2000, J is I+1, range_s(J,Xs).

strike([],_,[]).
strike([X|Xs],P,Ys) :- X mod P =:= 0, !, strike(Xs,P,Ys).
strike([X|Xs],P,[X|Ys]) :- strike(Xs,P,Ys).

sift_s([P|Xs],[P|Xs]) :- P*P > 2000, !.
sift_s([P|Xs],[P|Ps]) :- strike(Xs,P,Ys), sift_s(Ys,Ps).

bench_case(R) :- range_s(2,Xs), sift_s(Xs,R).

% Independent trial division checks inclusion and exclusion.
divisible(N,D) :- D*D =< N, N mod D =:= 0, !.
divisible(N,D) :- D*D =< N, E is D+1, divisible(N,E).
check_s(2001,[]) :- !.
check_s(I,L) :- divisible(I,2), !, J is I+1, check_s(J,L).
check_s(I,[I|Xs]) :- J is I+1, check_s(J,Xs).
bench_check :- bench_case(L), !, check_s(2,L).

?- bench_check.
