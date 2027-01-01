% Trusted observers receive ground, redacted data only. The observer list
% comes from loaded code, never the model. A failed observer cannot request
% a retry or discard an executed tool receipt.
:- multifile agent_observer/1.
agent_observer(_) :- fail.

emit_event(Event) :-
    ( agent_observer(Observer),
      ( catch(once(call(Observer, Event)), _, fail) -> true
      ; writeln(user_error, 'Agent observer failed.') ),
      fail
    ; true ).

% Metrics are per turn. Count measured/estimated prompt usage on completed
% steps, including the final response. Exclude internal summary requests.
:- dynamic turn_usage/3.
turn_usage(0, 0, 0).

reset_usage :- retract(turn_usage(_, _, _)), assertz(turn_usage(0, 0, 0)).

step_usage(Tokens) :-
    turn_usage(S, T, C), Steps is S + 1, Total is T + Tokens,
    retract(turn_usage(S, T, C)),
    assertz(turn_usage(Steps, Total, C)), emit_event(step_completed(Steps, Tokens)).

tool_event(Id, Event) :-
    retract(turn_usage(S, T, C)), Calls is C + 1, assertz(turn_usage(S, T, Calls)),
    safe_fact(Event, Fact), emit_event(tool_completed(Id, Fact)),
    ( recording(off) -> true
    ; catch(record_tool(Fact),_,fail) -> true
    ; writeln('Could not record tool receipt.') ).

show_usage :-
    turn_usage(S, T, C),
    format('Last turn: ~d model steps, ~d prompt tokens (estimated when unavailable), ~d tool attempts.~n', [S,T,C]).

% Suppress progress chatter for buffered, non-interactive child queries.
:- dynamic in_task/1.
in_task(no).
progress(Format, Args) :-
    ( in_task(yes) -> true ; format(Format, Args), flush_output ).
