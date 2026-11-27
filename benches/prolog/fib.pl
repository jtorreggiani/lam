% Naive Fibonacci — call/arithmetic heavy, fully deterministic.
fib(0, 0).
fib(1, 1).
fib(N, F) :- N > 1, A is N - 1, B is N - 2, fib(A, F1), fib(B, F2), F is F1 + F2.

?- fib(24, F), write(F), nl.
