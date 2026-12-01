% Static control constructs; see docs/ISO_CONFORMANCE.md for remaining gaps.
color(red).
color(blue).

main :-
    (color(X), X = blue -> write(X); write(none)), nl,
    (fail; write(alternative)), nl,
    \+ (color(green)),
    repeat, !,
    write(done), nl.
