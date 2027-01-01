% JSON fields and newest-first message and event lists shared by the agent.

% Objects are ordered key-value lists. Lookups commit to the first match.
field(Key, [Key=Value|_], Value) :- !.
field(Key, [_|Rest], Value) :- field(Key, Rest, Value).

text_field(Key, Fields, Text) :-
    field(Key, Fields, Value),
    ( Value = string(Text) -> true ; atom(Value), Value \== [], Text = Value ).

option(Key, Fields, Default, Value) :-
    ( field(Key, Fields, Found) -> Value = Found ; Value = Default ).

join([], Tail, Tail).
join([X|Xs], Tail, [X|Rest]) :- join(Xs, Tail, Rest).

chronological([], Messages, Messages).
chronological([X|Xs], Acc, Messages) :- chronological(Xs, [X|Acc], Messages).

registry_member(X, [X|_]).
registry_member(X, [_|Xs]) :- registry_member(X, Xs).

% Batch IDs and object keys must be unique within their enclosing list.
fresh_key(_, []).
fresh_key(Id, [Previous|Rest]) :- Id \== Previous, fresh_key(Id, Rest).
