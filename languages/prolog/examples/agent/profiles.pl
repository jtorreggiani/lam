% A profile selects instructions, an access policy and a default number of
% tool batches. The CLI keeps the profile separate from saved conversations.
agent_profile(code, code, unlimited, '').
agent_profile(readonly, readonly, unlimited, '').
agent_profile(build, code, 40, 'Implement the requested change and verify it.').
agent_profile(plan, readonly, 15, 'Inspect the workspace and propose a plan with verification steps.').
agent_profile(review, readonly, 20, 'Review for correctness, regressions and missing tests. Cite paths and lines.').

permission(readonly, read, allow).
permission(readonly, write, deny).
permission(readonly, shell, deny).
permission(readonly, external, deny).
permission(readonly, memory, deny).
permission(code, read, allow).
permission(code, write, ask).
permission(code, shell, ask).
permission(code, external, ask).
permission(code, memory, ask).

% Unknown profiles and operations have no authorization.
policy(Profile, Effect, Decision) :-
    agent_profile(Profile, Access, _, _), permission(Access, Effect, Decision).

% Overrides apply to the active profile only. Profile switches reset them.
:- dynamic step_override/1.
step_override(default).

set_steps(Value) :- retract(step_override(_)), assertz(step_override(Value)).
step_limit(Profile, Limit) :-
    agent_profile(Profile, _, Default, _), step_override(Value),
    ( Value == default -> Limit = Default ; Limit = Value ).

steps_command('/steps') :- !.
steps_command('/steps default') :- !, set_steps(default).
steps_command('/steps unlimited') :- !, set_steps(unlimited).
steps_command(Line) :-
    ( atom_concat('/steps ', Arg, Line), atom_codes(Arg, Codes),
      catch(number_codes(N, Codes), _, fail), integer(N), N > 0 -> set_steps(N)
    ; writeln('Use /steps N, /steps default or /steps unlimited.') ).

show_profile(Profile) :-
    step_limit(Profile, Limit), format('Agent ~a, tool batches per turn: ~w~n', [Profile, Limit]).
