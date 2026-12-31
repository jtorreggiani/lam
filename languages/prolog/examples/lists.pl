% Classic list predicates.
append([], L, L).
append([H|T], L, [H|R]) :- append(T, L, R).

member(X, [X|_]).
member(X, [_|T]) :- member(X, T).

?- append([1, 2], [3, 4], X).
?- member(b, [a, b, c]).
