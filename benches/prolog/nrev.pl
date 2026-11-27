% Naive reverse — the classic LIPS benchmark. List-construction heavy.
app([], L, L).
app([H|T], L, [H|R]) :- app(T, L, R).
nrev([], []).
nrev([H|T], R) :- nrev(T, RT), app(RT, [H], R).
mklist(0, []).
mklist(N, [N|T]) :- N > 0, N1 is N - 1, mklist(N1, T).
iter(0, _).
iter(K, L) :- K > 0, nrev(L, _), K1 is K - 1, iter(K1, L).

?- mklist(30, L), iter(2000, L), write(done), nl.
