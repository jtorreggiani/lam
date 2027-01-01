% Build the execution report from dispatcher events.

:- ensure_loaded('protocol.pl').
:- ensure_loaded('terminal.pl').

% Collapse older records once, keeping the newest three for stalled/1.
report_events([A,B,C|Rest], [A,B,C|Earlier]) :- !, archive(Rest, Earlier).
report_events(Events, Events).

archive([record(_,Event)|Rest], [Fact|Earlier]) :- !,
    receipt_event(Event, Fact), archive(Rest, Earlier).
archive(Events, Events).

receipt_event(inspected(Name, Path, _, _), inspected(Name, Path)) :- !.
receipt_event(failed(_, Reason), failed(Reason)) :- !.
receipt_event(Event, Event).

finish_turn(compact, Events, Text, reply(Text, Report)) :-
    summarize_events(Events, counts(0,0,0,0,0), Counts, [], Details),
    summary_line(Counts, Line),
    ( Details == [] -> Report = Line
    ; report_actions(Details, More),
      ( Line == '' -> Report = More ; format(atom(Report), '~a~n~a', [Line, More]) ) ).
finish_turn(verbose, Events, Text, reply(Text, Report)) :-
    chronological(Events, [], Actions),
    ( Actions == [] -> Report = 'No tools executed this turn.'
    ; report_actions(Actions, Report) ).

report_actions([Event|Rest], Report) :-
    report_action(Event, Line),
    ( Rest == [] -> Report = Line
    ; report_actions(Rest, More), format(atom(Report), '~a~n~a', [Line, More]) ).

report_action(record(_, Event), Line) :- report_action(Event, Line).
report_action(inspected(Name, Path), Line) :- report_action(inspected(Name, Path, _, _), Line).
report_action(inspected(Name, Path, _, _), Line) :- format(atom(Line), '~a ~a', [Name, Path]).
report_action(moved(From, To), Line) :- format(atom(Line), 'Verified move: ~a -> ~a', [From, To]).
report_action(saved(Path), Line) :- format(atom(Line), 'Saved ~a', [Path]).
report_action(remembered(Id), Line) :- format(atom(Line), 'Stored memory [~d]', [Id]).
report_action(forgotten(Id), Line) :- format(atom(Line), 'Deleted memory [~d]', [Id]).
report_action(memory_updated(Id), Line) :- format(atom(Line), 'Updated memory [~d]', [Id]).
report_action(shell_status(Status), Line) :- format(atom(Line), 'Bash exit status: ~w', [Status]).
report_action(ran(Command, Status), Line) :-
    quoted(Command, Display), format(atom(Line), 'Bash exit status: ~w for ~a', [Status, Display]).
report_action(declined, 'Action declined. Stopped this turn.').
report_action(failed(Reason), Line) :- report_action(failed(_, Reason), Line).
report_action(failed(_, Reason), Line) :- format(atom(Line), 'Tool failed. ~a', [Reason]).
report_action(cancelled, 'Turn interrupted. Completed actions were kept.').
report_action(request_error(incomplete_stream), 'Stream ended before completion. Discarded the unfinished response.') :- !.
report_action(request_error(context_window_exceeded), 'The request and tool results could not fit in the model context. Try a smaller message or narrower read.') :- !.
report_action(request_error(response_token_limit), 'Model reached the response limit. Completed changes are saved. No partial calls ran. Use /tokens to check the limit, then increase it with /tokens N or ask for smaller edits.') :- !.
report_action(request_error(Reason), Line) :- active_model(Label, _), format(atom(Line), '~a request stopped. ~a', [Label, Reason]).
report_action(budget, 'Tool budget exhausted. No further tools allowed this turn.').
report_action(stalled, 'Stopped after three identical tool results.').
report_action(invalid_batch, 'Malformed tool batch. No calls in this batch were executed.').
report_action(invalid_response, 'Model returned neither a message nor a tool call.').

% Events arrive newest first. Keep changes and exceptions in execution
% order. Count dispatch attempts separately from turn-level diagnostics.
summarize_events([], Counts, Counts, Details, Details).
summarize_events([Entry|Rest], Before, Counts, Tail, Details) :-
    ( Entry = record(_, Raw) -> receipt_event(Raw, Event) ; Event = Entry ),
    Before = counts(I, W, B, F, D),
    ( Event = inspected(_,_) ->
        N is I + 1, Next = counts(N,W,B,F,D), Lines = Tail
    ; ( Event = saved(_) ; Event = moved(_,_) ) ->
        N is W + 1, Next = counts(I,N,B,F,D), Lines = [Event|Tail]
    ; Event = ran(_,0) ->
        N is B + 1, Next = counts(I,W,N,F,D), Lines = Tail
    ; Event = ran(_,Status) ->
        N is F + 1, Next = counts(I,W,B,N,D), Lines = [shell_status(Status)|Tail]
    ; Event = failed(_) ->
        N is F + 1, Next = counts(I,W,B,N,D), Lines = [Event|Tail]
    ; Event == declined ->
        N is D + 1, Next = counts(I,W,B,F,N), Lines = [Event|Tail]
    ; Next = Before, Lines = [Event|Tail] ),
    summarize_events(Rest, Next, Counts, Lines, Details).

summary_line(counts(0,0,0,0,0), '') :- !.
summary_line(counts(I,W,B,F,D), Line) :-
    Total is I + W + B + F + D,
    count_label(Total, tool, tools, Start),
    add_count(I, inspection, inspections, Start, A),
    add_count(W, change, changes, A, C),
    add_count(B, 'shell command', 'shell commands', C, E),
    add_count(F, failed, failed, E, G),
    add_count(D, declined, declined, G, Line).

add_count(0, _, _, Line, Line) :- !.
add_count(N, One, Many, Before, Line) :-
    count_label(N, One, Many, Label),
    format(atom(Line), '~a · ~a', [Before, Label]).

count_label(N, One, Many, Label) :-
    ( N =:= 1 -> Word = One ; Word = Many ),
    format(atom(Label), '~d ~a', [N, Word]).
