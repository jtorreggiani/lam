% Each node shares its right endpoint with the next node.
chain_u(0,X,end(X)).
chain_u(N,X,link(pair(X,Y),R)) :- N > 0, M is N-1, chain_u(M,Y,R).

labels_u(0,End,end(End)).
labels_u(N,End,link(pair(N,M),R)) :-
    N > 0, M is N-1, labels_u(M,End,R).

% The final endpoint disagrees on the first attempt. All bindings must unwind.
match_u(X,Bad,_,bad) :- X=Bad.
match_u(X,_,Good,ok) :- X=Good.
bench_case(result(Tag,X)) :-
    chain_u(160,_,X), labels_u(160,wrong,Bad), labels_u(160,0,Good),
    match_u(X,Bad,Good,Tag).

verify_u(0,end(0)).
verify_u(N,link(pair(N,M),T)) :- M is N-1, verify_u(M,T).
bench_check :- bench_case(R), !, R=result(ok,X), verify_u(160,X).

?- bench_check.
