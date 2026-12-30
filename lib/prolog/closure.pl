% closure(+Step, +Seeds, -SortedAnswers). Step(X,Y) enumerates finitely
% many ground successors. Expand each distinct answer once, including on
% cyclic inputs. The answer table belongs to this invocation.
closure(Step, Seeds, Answers) :-
    ground(Seeds),
    closure_work(Seeds, Step, [], Seen),
    sort(Seen, Answers).

closure_seen(X, [X|_]).
closure_seen(X, [_|Xs]) :- closure_seen(X, Xs).

closure_push([], Rest, Rest).
closure_push([X|Xs], Rest, [X|More]) :- closure_push(Xs, Rest, More).

closure_work([], _, Seen, Seen).
closure_work([X|Xs], Step, Seen, Answers) :-
    ( closure_seen(X, Seen) ->
        closure_work(Xs, Step, Seen, Answers)
    ; findall(Y, call(Step,X,Y), Children),
      ground(Children),
      closure_push(Children, Xs, Pending),
      closure_work(Pending, Step, [X|Seen], Answers) ).
