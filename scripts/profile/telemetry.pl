% Decode an interleaved stream of sensor readings, then compare counts.
samples(0, []).
samples(N, [temp(N),rpm(N),volts(N)|More]) :-
    N > 0, M is N-1, samples(M,More).
channels([], [], [], []).
channels([rpm(V)|Xs], T, [V|R], B) :- channels(Xs,T,R,B).
channels([volts(V)|Xs], T, R, [V|B]) :- channels(Xs,T,R,B).
channels([temp(V)|Xs], [V|T], R, B) :- channels(Xs,T,R,B).
paired([],[],[]).
paired([N|Ts],[N|Rs],[N|Bs]) :- paired(Ts,Rs,Bs).
check(0, _).
check(K, Data) :- K > 0, channels(Data,T,R,B), paired(T,R,B),
                   M is K-1, check(M,Data).
main :- samples(128, Data), check(700, Data), write(ok), nl.
