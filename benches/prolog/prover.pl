% Propositional refutation by semantic tableaux. Every branch must close.
present_p(X,[X|_]).
present_p(X,[_|Xs]) :- present_p(X,Xs).

close_p([both(A,B)|Gs],T,F,R) :- close_p([A,B|Gs],T,F,R).
close_p([either(A,B)|Gs],T,F,split(L,R)) :-
    close_p([A|Gs],T,F,L), close_p([B|Gs],T,F,R).
close_p([pos(X)|_],_,F,clash(X)) :- present_p(X,F), !.
close_p([pos(X)|Gs],T,F,R) :- close_p(Gs,[X|T],F,R).
close_p([neg(X)|_],T,_,clash(X)) :- present_p(X,T), !.
close_p([neg(X)|Gs],T,F,R) :- close_p(Gs,T,[X|F],R).

% Prove De Morgan's law in one direction. Assume every pair has a
% true alternative and some pair has both alternatives false.
choices_p(1,[either(pos(a(1)),pos(b(1)))|Tail],Tail,both(neg(a(1)),neg(b(1)))).
choices_p(N,[either(pos(a(N)),pos(b(N)))|Rest],Tail,either(both(neg(a(N)),neg(b(N))),D)) :-
    N > 1, M is N-1, choices_p(M,Rest,Tail,D).

bench_case(R) :- choices_p(7,Gs,[D],D), close_p(Gs,[],[],R).

% Each complete assignment must refute all seven possible denials.
proof_p(0,R,Chosen) :- reverse_p(Chosen,[],Order), clashes_p(Order,R).
proof_p(N,split(L,R),Chosen) :-
    N > 0, M is N-1, proof_p(M,L,[a(N)|Chosen]), proof_p(M,R,[b(N)|Chosen]).
reverse_p([],A,A).
reverse_p([X|Xs],A,R) :- reverse_p(Xs,[X|A],R).
clashes_p([X],clash(X)).
clashes_p([X,Y|Xs],split(clash(X),R)) :- clashes_p([Y|Xs],R).

open_p :- close_p([either(pos(x),pos(y)),neg(x)],[],[],_), !, fail.
open_p.
bench_check :- bench_case(R), !, proof_p(7,R,[]), open_p.

?- bench_check.
