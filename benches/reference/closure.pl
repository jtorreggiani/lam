:- include('../../lib/prolog/closure.pl').
step(X,Y) :- Y is (X+1) mod 128.
step(X,Y) :- Y is (X+3) mod 128.
check_sequence([],128).
check_sequence([N|Ns],N) :- K is N+1, check_sequence(Ns,K).
bench_check :- closure(step,[0,0],Answers), check_sequence(Answers,0).
