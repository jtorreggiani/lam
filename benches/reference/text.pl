read_sum(Stream,Sum,Total) :-
    get_code(Stream,C),
    ( C =:= -1 -> Total = Sum
    ; Next is Sum+C, read_sum(Stream,Next,Total) ).
bench_check :-
    open('input.txt',read,S),
    read_sum(S,0,Total), close(S),
    Total =:= 1024*(97+955+233+10).
