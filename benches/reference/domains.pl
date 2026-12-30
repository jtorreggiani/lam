:- include('../../lib/prolog/domains.pl').
before(X,Y) :- X < Y.
bench_check :-
    Vs = [1,2,3,4,5,6,7,8],
    Ds = [dom(a,Vs),dom(b,Vs),dom(c,Vs)],
    Cs = [arc(a,before,b),arc(b,before,c)],
    fd_reduce(Ds,Cs,[dom(a,[1,2,3,4,5,6]),dom(b,[2,3,4,5,6,7]),dom(c,[3,4,5,6,7,8])]),
    findall(S,fd_label(Ds,Cs,S),Solutions),
    count_solutions(Solutions,0,56).
count_solutions([],N,N).
count_solutions([_|Xs],N,M) :- K is N+1, count_solutions(Xs,K,M).
