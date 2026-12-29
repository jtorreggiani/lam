% Construct a labelled tree, then check that reflection is an involution.
tree(0, K, leaf(K)).
tree(D, K, branch(L,R)) :-
    D > 0, E is D-1, A is 2*K, B is A+1,
    tree(E,A,L), tree(E,B,R).

reflect(leaf(K),leaf(K)).
reflect(branch(L,R),branch(B,A)) :- reflect(L,A), reflect(R,B).

roundtrip(D) :- tree(D,1,T), reflect(T,U), reflect(U,T).

?- roundtrip(11).
