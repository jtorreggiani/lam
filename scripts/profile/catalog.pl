% Grouped queries require the general host and an isolated search.
category(a). category(b). category(c).
product(a,apple). product(b,pear). product(c,plum). product(b,fig).
query(0).
query(N) :- N>0, findall(K-V,(category(K),product(K,V)),L),
    L=[a-apple,b-pear,b-fig,c-plum], M is N-1, query(M).
main :- query(200), write(ok), nl.
