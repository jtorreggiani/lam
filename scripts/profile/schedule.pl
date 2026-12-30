% Enumerate schedules with a limited resource budget and adjacent shift restrictions.
slot(am,2). slot(pm,3). slot(night,4).
compatible(am,pm). compatible(pm,am). compatible(pm,night).
compatible(night,pm). compatible(night,am). compatible(am,night).
plan(0,_,_,[]).
plan(Day,Last,Budget,[shift(Day,T)|Rest]) :-
    Day > 0, slot(T,Cost), compatible(Last,T), B is Budget-Cost, B >= 0,
    D is Day-1, plan(D,T,B,Rest).
main :- plan(15,pm,46,_), fail.
main :- plan(2,am,7,[shift(2,pm),shift(1,night)]), write(ok), nl.
