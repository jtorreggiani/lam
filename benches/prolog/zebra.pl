% Five houses in street order. Each category has five distinct clues.
house_at(X,[X|_]).
house_at(X,[_|Xs]) :- house_at(X,Xs).
right_of(R,L,[L,R|_]).
right_of(R,L,[_|Xs]) :- right_of(R,L,Xs).
adjacent(A,B,H) :- right_of(A,B,H).
adjacent(A,B,H) :- right_of(B,A,H).

bench_case(H) :-
    H=[h(norwegian,_,_,_,_),h(_,blue,_,_,_),h(_,_,milk,_,_),_,_],
    house_at(h(english,red,_,_,_),H),
    right_of(h(_,green,_,_,_),h(_,ivory,_,_,_),H),
    house_at(h(_,green,coffee,_,_),H),
    house_at(h(spanish,_,_,dog,_),H),
    house_at(h(ukrainian,_,tea,_,_),H),
    house_at(h(_,yellow,_,_,kools),H),
    adjacent(h(_,_,_,_,kools),h(_,_,_,horse,_),H),
    house_at(h(_,_,_,snails,old_gold),H),
    house_at(h(_,_,juice,_,lucky_strike),H),
    house_at(h(japanese,_,_,_,parliaments),H),
    adjacent(h(_,_,_,_,chesterfields),h(_,_,_,fox,_),H),
    house_at(h(_,_,water,_,_),H),
    house_at(h(_,_,_,zebra,_),H).

bench_check :- bench_case(H), !,
    H=[h(norwegian,yellow,water,fox,kools),
       h(ukrainian,blue,tea,horse,chesterfields),
       h(english,red,milk,snails,old_gold),
       h(spanish,ivory,juice,dog,lucky_strike),
       h(japanese,green,coffee,zebra,parliaments)].

?- bench_check.
