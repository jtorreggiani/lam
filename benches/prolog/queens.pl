% N-Queens via incremental placement with backtracking.
%
% Written in the pure Prolog subset shared by LAM and SWI-Prolog, so the
% identical file runs on both engines (the benchmark harness only swaps the
% ?- driver line for different board sizes / search modes).

queens(N, Qs) :-
  upto(1, N, Ns),
  place(Ns, [], Qs).

place([], Qs, Qs).
place(Unplaced, Placed, Qs) :-
  sel(Q, Unplaced, Rest),
  no_attack(Placed, Q, 1),
  place(Rest, [Q|Placed], Qs).

no_attack([], _, _).
no_attack([Y|Ys], Q, D) :-
  Q =\= Y + D,
  Q =\= Y - D,
  D1 is D + 1,
  no_attack(Ys, Q, D1).

sel(X, [X|T], T).
sel(X, [H|T], [H|R]) :- sel(X, T, R).

upto(L, L, [L]).
upto(L, U, [L|Ns]) :- L < U, L1 is L + 1, upto(L1, U, Ns).

?- queens(8, Qs), write(Qs), nl.
