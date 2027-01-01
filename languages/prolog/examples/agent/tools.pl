% Decode model calls, enforce the current mode and record results.

:- ensure_loaded('protocol.pl').
:- ensure_loaded('session_store.pl').
:- ensure_loaded('terminal.pl').
:- ensure_loaded('workspace.pl').
:- ensure_loaded('memories.pl').

% Validate the whole envelope before the first effect. A malformed later
% call must not make the dispatcher fail after an earlier write.
valid_batch(Calls) :- valid_batch(Calls, []).
valid_batch([], _).
valid_batch([json(Call)|Rest], Seen) :-
    text_field(id, Call, Id), Id \== '',
    fresh_key(Id, Seen),
    field(function, Call, json(Fn)),
    text_field(name, Fn, Name), Name \== '',
    field(arguments, Fn, _),
    valid_batch(Rest, [Id|Seen]).

% Only fixed clauses dispatch tool calls. Enforce mode even for unadvertised
% calls. Each result retains its original ID, including denials and errors.
run_calls(_, [], History, History, Events, Events).
% A partial batch is terminal. Only its completed calls reach remember/3.
run_calls(_, [_|_], History, History, Events, Events) :- terminal_interrupted, !.
run_calls(Mode, [json(Call)|Rest], History, Updated, Previous, Events) :-
    text_field(id, Call, Id), field(function, Call, json(Fn)),
    text_field(name, Fn, Name), emit_event(tool_requested(Id, Name)),
    ( catch(invoke(Mode, Fn, Result, Event), E, call_error(E, Fn, Result, Event))
    -> true ; Result = 'Error: invalid tool or arguments', Event = failed(Fn,Result) ),
    ( Event == interrupted ->
        emit_event(tool_interrupted(Id)), Updated = History, Events = Previous
    ; finish_call(Mode, Call, Id, Result, Event, Rest, History, Updated, Previous, Events) ).

% Interrupting an approval has no effect to record. A command that actually
% started returns ran(Command, cancelled) and follows the normal receipt path.
call_error(turn_cancelled, _, _, interrupted) :- !.
call_error(Error, Fn, Result, failed(Fn, Result)) :- tool_error(Fn, Error, Result).

finish_call(Mode, Call, Id, Result, Event, Rest, History, Updated, Previous, Events) :-
    ( Event = failed(_,_), \+ terminal_interrupted -> terminal_text(Result, Safe), progress('[tool failed] ~a~n', [Safe]) ; true ),
    Tool = json([role=tool, tool_call_id=Id, content=string(Result)]),
    tool_event(Id, Event),
    Recorded = [record(Call, Event)|Previous],
    ( Event == declined -> Updated = [Tool|History], Events = Recorded
    ; run_calls(Mode, Rest, [Tool|History], Updated, Recorded, Events) ).

% Keep the failed operation visible even if a later call succeeds.
tool_error(_, edit_error(Hint), Result) :- !, atom_concat('Error: ', Hint, Result).
tool_error(Fn, error(workspace_error(Reason), _), Result) :-
    arguments(Fn, Name, Args), !,
    ( text_field(path, Args, Path) -> true ; Path = '.' ), quoted(Path, From),
    ( Name == move, text_field(destination, Args, Dest) ->
        quoted(Dest, To), format(atom(Target), '~a -> ~a', [From, To])
    ; Target = From ),
    format(atom(Result), 'Error: ~a ~a (~a)', [Name, Target, Reason]).
tool_error(_, Error, Result) :- format(atom(Result), 'Error: ~w', [Error]).

invoke(Mode, Fn, Result) :- invoke(Mode, Fn, Result, _).
% Providers may return an argument object or its JSON encoding. Both take the same dispatch path.
arguments(Fn, Name, Args) :-
    text_field(name, Fn, Name), field(arguments, Fn, Raw),
    ( atom(Raw) -> json_decode(Raw, json(Args)) ; Raw = json(Args) ).

invoke(Mode, Fn, Result, Effect) :-
    arguments(Fn, Name, Args),
    ( alias(Name, Canonical) -> true ; Canonical = Name ),
    resolve_tool(Mode, Canonical, Class, Handler, Spec, Decision),
    ( Decision == deny -> throw(read_only_mode) ; true ),
    enabled_class(Class), validate_call(Name, Spec, Args),
    execute_handler(Handler, Name, Args, Result, Effect).

% The original edit protocol uses two flat fields instead of an array.
validate_call(edit_file, _, Args) :- !,
    schema([path,old_text,new_text], [path,old_text,new_text], Schema),
    valid_value(Schema, json(Args)).
validate_call(_, spec(_, Keys, Required), Args) :-
    schema(Keys, Required, Schema), valid_value(Schema, json(Args)).
validate_call(_, definition(Definition), Args) :- validate_arguments(Definition, Args).

execute_handler(extension(Provider), Name, Args, Result, Effect) :-
    run_extension(Provider, Name, Args, Result, Effect).
execute_handler(builtin(bash), _, Args, Result, Effect) :- !, run_shell(Args, Result, Effect).
execute_handler(builtin(remember), _, Args, Result, Effect) :- !, remember_tool(Args, Result, Effect).
execute_handler(builtin(recall), _, Args, Result, Effect) :- !, recall_tool(Args, Result, Effect).
execute_handler(builtin(forget), _, Args, Result, Effect) :- !, forget_tool(Args, Result, Effect).
execute_handler(builtin(_), Name, Args, Result, Effect) :-
    ( text_field(path, Args, Path) -> true ; Path = '.' ),
    dispatch(Name, Path, Args, Result, Effect).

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
