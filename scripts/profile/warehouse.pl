% Build and check a shipment ledger with shared identifiers and nested fields.
pack(0, []).
pack(N, [parcel(id(N), qty(Q), zone(Z))|Rest]) :-
    N > 0, Q is N mod 9, Z is N mod 5, Next is N-1, pack(Next, Rest).
audit([], T, T).
audit([parcel(id(N),qty(Q),zone(Z))|Xs], T, Sum) :-
    N > 0, Z >= 0, Next is T+Q, audit(Xs,Next,Sum).
batch(0).
batch(N) :- N>0, pack(360,L), audit(L,0,1440), M is N-1, batch(M).
main :- batch(600), write(ok), nl.
