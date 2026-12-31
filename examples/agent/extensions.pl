% Explicitly load trusted providers. Each contributes a schema and a handler.
:- ensure_loaded('extensions/brave_search.pl').

extension_tools(readonly, []).
extension_tools(code, Tools) :-
    findall(Tool, extension(_, _, ready, Tool), Tools).

% Keep provider instructions in sync with the schemas sent on this turn.
extension_prompt([], Prompt, Prompt).
extension_prompt([json(T)|Rest], Base, Prompt) :-
    field(function, T, json(F)), field(name, F, Name),
    ( extension_guidance(Name, Hint) -> format(atom(Next), '~a ~a', [Base, Hint])
    ; Next = Base ),
    extension_prompt(Rest, Next, Prompt).

show_extensions :-
    ( extension(Provider, Name, Status, _),
      format('~a · ~a · ~a~n', [Provider, Name, Status]), fail
    ; true ).

% Include disabled tools and legacy aliases when checking for collisions.
check_extensions :-
    findall(Name, extension(_, Name, _, _), Names),
    inspection_tools(Builtins, Files), file_tools(Files, []),
    unique_extensions(Names, Builtins).

registry_member(X, [X|_]).
registry_member(X, [_|Xs]) :- registry_member(X, Xs).

unique_extensions([], _).
unique_extensions([Name|Rest], Builtins) :-
    ( ( registry_member(Name, Rest)
      ; registry_member(Name, [bash,list_directory,read_file,write_file,edit_file])
      ; registry_member(json(T), Builtins), field(function, T, json(F)), field(name, F, Name) )
    -> throw(duplicate_tool(Name))
    ; unique_extensions(Rest, Builtins) ).

% Only registered clauses can construct the goal. Never call model text.
run_extension(Provider, Name, Args, Result, Effect) :-
    extension_request(Name, Args, Preview, Goal),
    quoted(Preview, Safe),
    format('[~a] ~a~n', [Name, Safe]),
    format(atom(Prompt), 'Send to ~a? Type yes to approve: ', [Provider]),
    ( approve(Prompt, "yes") ->
        once(call(Goal, Result)), Effect = inspected(Name, Provider, Args, Result)
    ; declined(Result), Effect = declined ).
