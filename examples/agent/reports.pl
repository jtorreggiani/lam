% Build the execution report from dispatcher events.

:- ensure_loaded('protocol.pl').
:- ensure_loaded('terminal.pl').

% Collapse older records once, keeping the newest three for stalled/1.
report_events([A,B,C|Rest], [A,B,C|Earlier]) :- !, archive(Rest, Earlier).
report_events(Events, Events).

archive([record(_,Event)|Rest], [receipt(Line)|Earlier]) :- !,
    report_action(Event, Line), archive(Rest, Earlier).
archive(Events, Events).

finish_turn(Events, Text, reply(Text, Report)) :-
    chronological(Events, [], Actions),
    ( Actions == [] -> Report = 'No tools executed this turn.'
    ; report_actions(Actions, Report) ).

report_actions([Event|Rest], Report) :-
    report_action(Event, Line),
    ( Rest == [] -> Report = Line
    ; report_actions(Rest, More), format(atom(Report), '~a~n~a', [Line, More]) ).

report_action(record(_, Event), Line) :- report_action(Event, Line).
report_action(receipt(Line), Line).
report_action(inspected(Name, Path, _, _), Line) :- format(atom(Line), '~a ~a', [Name, Path]).
report_action(moved(From, To), Line) :- format(atom(Line), 'Verified move: ~a -> ~a', [From, To]).
report_action(saved(Path), Line) :- format(atom(Line), 'Saved ~a', [Path]).
report_action(ran(Command, Status), Line) :-
    quoted(Command, Display), format(atom(Line), 'Bash exit status: ~w for ~a', [Status, Display]).
report_action(declined, 'Action declined. Stopped this turn.').
report_action(failed(_, Reason), Line) :- format(atom(Line), 'Tool failed. ~a', [Reason]).
report_action(request_error(context_window_exceeded), 'The request and tool results could not fit in the model context. Try a smaller message or narrower read.') :- !.
report_action(request_error(response_token_limit), 'Qwen reached the response limit. Discarded the incomplete reply without executing any partial calls.') :- !.
report_action(request_error(Reason), Line) :- format(atom(Line), 'Qwen request stopped. ~a', [Reason]).
report_action(stalled, 'Stopped after three identical tool results.').
report_action(invalid_batch, 'Malformed tool batch. No calls in this batch were executed.').
report_action(invalid_response, 'Qwen returned neither a message nor a tool call.').
