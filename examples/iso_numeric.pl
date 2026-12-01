% First ISO-core milestone: division and number types.
% Full conformance status: docs/ISO_CONFORMANCE.md.
% main/0 is LAM's host entry convention, not an ISO source directive.
main :-
    F is 7 / 2,
    float(F),
    write(F), nl,
    T is -7 // 3,
    D is -7 div 3,
    M is -7 mod 3,
    R is -7 rem 3,
    integer(T),
    write(T), nl,
    write(D), nl,
    write(M), nl,
    write(R), nl,
    1 =:= 1.0.
