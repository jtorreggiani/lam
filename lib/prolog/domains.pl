% Finite binary constraints over explicit domains. Keys are unique atoms,
% values are nonempty sets of ground integers. Use distinct endpoints and
% pure, terminating binary relations on ground arguments.
fd_value([X|_], X).
fd_value([_|Xs], X) :- fd_value(Xs, X).

fd_lookup([dom(K,Vs)|_], K, Vs) :- !.
fd_lookup([_|Ds], K, Vs) :- fd_lookup(Ds, K, Vs).

fd_support([], _, _, _).
fd_support([arc(A,R,B)|Cs], Ds, K, X) :-
    ( K == A -> fd_lookup(Ds,B,Ys), once((fd_value(Ys,Y),call(R,X,Y)))
    ; K == B -> fd_lookup(Ds,A,Ys), once((fd_value(Ys,Y),call(R,Y,X)))
    ; true ),
    fd_support(Cs, Ds, K, X).

fd_pass([], _, _, []).
fd_pass([dom(K,Vs)|Ds], All, Cs, [dom(K,Us)|Rest]) :-
    findall(X, (fd_value(Vs,X),fd_support(Cs,All,K,X)), Us),
    Us = [_|_],
    fd_pass(Ds, All, Cs, Rest).

% Each changing pass strictly reduces the sum of domain sizes.
fd_reduce(Ds, Cs, Out) :-
    fd_pass(Ds, Ds, Cs, Next),
    ( Ds == Next -> Out = Next ; fd_reduce(Next, Cs, Out) ).

fd_split([dom(K,[X])|Ds], [dom(K,[X])|Rest]) :- fd_split(Ds, Rest).
fd_split([dom(K,[X,Y|Vs])|Ds], [dom(K,[V])|Ds]) :- fd_value([X,Y|Vs],V).

fd_label(Ds, Cs, Solution) :-
    fd_reduce(Ds, Cs, Pruned),
    ( fd_split(Pruned, _) ->
        fd_split(Pruned, Branch), fd_label(Branch, Cs, Solution)
    ; Solution = Pruned ).
