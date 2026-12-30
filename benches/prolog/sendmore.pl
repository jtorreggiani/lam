% SEND + MORE = MONEY by column arithmetic and selection without replacement.
take_digit(D,[D|Ds],Ds).
take_digit(D,[X|Xs],[X|Ys]) :- take_digit(D,Xs,Ys).
column(A,B,C,D,K) :- V is A+B+C, D is V mod 10, K is V // 10.

bench_case([S,E,N,D,M,O,R,Y]) :-
    take_digit(D,[0,1,2,3,4,5,6,7,8,9],A),
    take_digit(E,A,B), column(D,E,0,Y,C1), take_digit(Y,B,C),
    take_digit(N,C,F), take_digit(R,F,G), column(N,R,C1,E,C2),
    take_digit(O,G,H), column(E,O,C2,N,C3),
    take_digit(S,H,I), S > 0, take_digit(M,I,_), M > 0,
    column(S,M,C3,O,M).

bench_check :- bench_case(L), !, L=[9,5,6,7,1,0,8,2].

?- bench_check.
