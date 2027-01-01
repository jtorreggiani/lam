% Explicitly load trusted providers. Each contributes a schema and a handler.
:- ensure_loaded('extensions/brave_search.pl').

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
    unique_extensions(Names).

unique_extensions([]).
unique_extensions([Name|Rest]) :-
    ( ( registry_member(Name, Rest) ; alias(Name, _) ; builtin(Name, _, _, _, _) )
    -> throw(duplicate_tool(Name))
    ; unique_extensions(Rest) ).

% Only registered clauses can construct the goal. Never call model text.
run_extension(Provider, Name, Args, Result, Effect) :-
    extension_request(Name, Args, Preview, Goal),
    quoted(Preview, Safe),
    format('[~a] ~a~n', [Name, Safe]),
    format(atom(Prompt), 'Send to ~a? Type yes to approve: ', [Provider]),
    ( approve(Prompt, "yes") ->
        once(call(Goal, Result)), Effect = inspected(Name, Provider, Args, Result)
    ; declined(Result), Effect = declined ).
