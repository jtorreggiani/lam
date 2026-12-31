% Decode model calls, enforce the current mode and record results.

:- ensure_loaded('protocol.pl').
:- ensure_loaded('session_store.pl').
:- ensure_loaded('terminal.pl').
:- ensure_loaded('workspace.pl').

% Validate the whole envelope before the first effect. A malformed later
% call must not make the dispatcher fail after an earlier write.
valid_batch(Calls) :- valid_batch(Calls, []).
valid_batch([], _).
valid_batch([json(Call)|Rest], Seen) :-
    text_field(id, Call, Id), Id \== '',
    fresh_id(Id, Seen),
    field(function, Call, json(Fn)),
    text_field(name, Fn, Name), Name \== '',
    field(arguments, Fn, _),
    valid_batch(Rest, [Id|Seen]).

fresh_id(_, []).
fresh_id(Id, [Previous|Rest]) :- Id \== Previous, fresh_id(Id, Rest).

% Only fixed clauses dispatch tool calls. Enforce mode even for unadvertised
% calls. Each result retains its original ID, including denials and errors.
run_calls(_, [], History, History, Events, Events).
run_calls(Mode, [json(Call)|Rest], History, Updated, Previous, Events) :-
    text_field(id, Call, Id), field(function, Call, json(Fn)),
    ( catch(invoke(Mode, Fn, Result, Event), E, (tool_error(Fn, E, Result), Event = failed(Fn,Result)))
    -> true ; Result = 'Error: invalid tool or arguments', Event = failed(Fn,Result) ),
    ( Event = failed(_,_) -> terminal_text(Result, Safe), format('[tool failed] ~a~n', [Safe]), flush_output ; true ),
    Tool = json([role=tool, tool_call_id=Id, content=string(Result)]),
    ( recording(off) -> true
    ; catch(record_tool(Event),_,fail) -> true
    ; writeln('Could not record tool receipt.') ),
    Recorded = [record(Call, Event)|Previous],
    ( Event == declined -> Updated = [Tool|History], Events = Recorded
    ; run_calls(Mode, Rest, [Tool|History], Updated, Recorded, Events) ).

% Keep the failed operation visible even if a later call succeeds.
tool_error(Fn, error(workspace_error(Reason), _), Result) :-
    arguments(Fn, Name, Args), !,
    ( text_field(path, Args, Path) -> true ; Path = '.' ), quoted(Path, From),
    ( Name == move, text_field(destination, Args, Dest) ->
        quoted(Dest, To), format(atom(Target), '~a -> ~a', [From, To])
    ; Target = From ),
    format(atom(Result), 'Error: ~a ~a (~a)', [Name, Target, Reason]).
tool_error(_, Error, Result) :- format(atom(Result), 'Error: ~w', [Error]).

invoke(Mode, Fn, Result) :- invoke(Mode, Fn, Result, _).
arguments(Fn, Name, Args) :-
    text_field(name, Fn, Name), field(arguments, Fn, Raw),
    ( atom(Raw) -> json_decode(Raw, json(Args)) ; Raw = json(Args) ).

invoke(Mode, Fn, Result, Effect) :-
    arguments(Fn, Name, Args),
    ( read_tool(Name) -> true ; Mode == code -> true ; throw(read_only_mode) ),
    ( Name == bash -> shell_enabled, run_shell(Args, Result, Effect)
    ; extension(Provider, Name, ready, _) -> run_extension(Provider, Name, Args, Result, Effect)
    ; ( field(path, Args, _) -> text_field(path, Args, Path) ; Path = '.' ),
      dispatch(Name, Path, Args, Result, Effect)
    ).

run_shell(Args, Result, Effect) :-
    text_field(command, Args, Command), Command \== '',
    option(timeout, Args, 30, Timeout), integer(Timeout), Timeout >= 1, Timeout =< 300,
    quoted(Command, Display),
    format('Bash (~d seconds, unrestricted user permissions)~n~a~n', [Timeout, Display]),
    ( approve('Run this command and send output to the model? Type run: ', "run") ->
        shell_capture(Command, Timeout, Status, Output),
        format('[bash] ~w~n', [Status]),
        format(atom(Result), 'Exit status: ~w~n~a', [Status, Output]), Effect = ran(Command, Status)
    ; declined(Result), Effect = declined ).
