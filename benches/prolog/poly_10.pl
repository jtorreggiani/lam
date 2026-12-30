% Sparse expansion of (1+x+y+z)^10. Key 10000*A+100*B+C represents
% x^A y^B z^C. All exponents are at most ten, so shifts preserve order.
shift_p([],_,[]).
shift_p([m(K,V)|Xs],D,[m(J,V)|Ys]) :- J is K+D, shift_p(Xs,D,Ys).

merge_p([],B,B) :- !.
merge_p(A,[],A) :- !.
merge_p([m(K,A)|Xs],[m(K,B)|Ys],[m(K,C)|Zs]) :-
    !, C is A+B, merge_p(Xs,Ys,Zs).
merge_p([m(I,A)|Xs],[m(J,B)|Ys],[m(I,A)|Zs]) :-
    I < J, !, merge_p(Xs,[m(J,B)|Ys],Zs).
merge_p(Xs,[Y|Ys],[Y|Zs]) :- merge_p(Xs,Ys,Zs).

expand_p(0,P,P).
expand_p(N,P,R) :-
    N > 0, M is N-1,
    shift_p(P,10000,X), shift_p(P,100,Y), shift_p(P,1,Z),
    merge_p(P,X,A), merge_p(Y,Z,B), merge_p(A,B,Q), expand_p(M,Q,R).

bench_case(R) :- expand_p(10,[m(0,1)],R).

fact_p(0,1).
fact_p(N,V) :- N > 0, M is N-1, fact_p(M,U), V is N*U.
% Strict ordering and 286 legal monomials establish completeness.
check_p([],_,286).
check_p([m(K,V)|Xs],Prev,N) :-
    K > Prev, A is K // 10000, B is (K // 100) mod 100, C is K mod 100,
    D is 10-A-B-C, D >= 0,
    fact_p(A,F), fact_p(B,G), fact_p(C,H), fact_p(D,I),
    V*F*G*H*I =:= 3628800, M is N+1, check_p(Xs,K,M).
bench_check :- bench_case(R), !, check_p(R,-1,0).

?- bench_check.
