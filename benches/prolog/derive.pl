% Symbolically differentiate the product of (x+i) for i from 1 to 32.
product_expr(0,c(1)).
product_expr(N,mul(add(x,c(N)),R)) :-
    N > 0, M is N-1, product_expr(M,R).

diff_expr(x,c(1)).
diff_expr(c(_),c(0)).
diff_expr(add(A,B),add(X,Y)) :- diff_expr(A,X), diff_expr(B,Y).
diff_expr(mul(A,B),add(mul(X,B),mul(A,Y))) :- diff_expr(A,X), diff_expr(B,Y).

bench_case(D) :- product_expr(32,P), diff_expr(P,D).

% Evaluate modulo a prime to keep intermediate values bounded.
eval_d(x,X,X).
eval_d(c(K),_,K).
eval_d(add(A,B),X,V) :- eval_d(A,X,L), eval_d(B,X,R), V is (L+R) mod 1009.
eval_d(mul(A,B),X,V) :- eval_d(A,X,L), eval_d(B,X,R), V is (L*R) mod 1009.

% At each root only the product with that factor omitted survives.
omit(0,_,1).
omit(I,I,V) :- I > 0, !, J is I-1, omit(J,I,V).
omit(N,I,V) :- N > 0, M is N-1, omit(M,I,U), V is ((1009+N-I)*U) mod 1009.
roots(0,_).
roots(I,D) :- I > 0, X is 1009-I, omit(32,I,V), eval_d(D,X,V), J is I-1, roots(J,D).
bench_check :- bench_case(D), !, roots(32,D).

?- bench_check.
