:- dynamic item/1.
fill_items(0) :- !.
fill_items(N) :- assertz(item(N)), K is N-1, fill_items(K).
drain_items(0) :- !.
drain_items(N) :- retract(item(X)), X == N, K is N-1, drain_items(K).
bench_check :- fill_items(500), drain_items(500), \+ item(_).
