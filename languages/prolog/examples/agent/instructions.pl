% Only the user can opt in. Pin the exact preview to this model selection.
% Neither later edits nor a restored session can introduce new instructions.
:- dynamic trusted_project/2.
trusted_project(none, '').

forget_project :-
    retract(trusted_project(_, _)), assertz(trusted_project(none, '')).

project_command('/instructions off') :- !, forget_project, writeln('Project guidance disabled.').
project_command('/instructions') :- !,
    ( catch(workspace_file('AGENTS.md', text(Text), 16384), _, fail), Text \== '' ->
        quoted(Text, Safe), writeln(Safe), show_model,
        ( approve('Include this AGENTS.md snapshot in future requests to this model? Type yes: ', "yes") ->
            selected(Model), retract(trusted_project(_, _)), assertz(trusted_project(Model, Text)),
            writeln('Project guidance enabled.')
        ; writeln('Project guidance unchanged.') )
    ; writeln('No readable, nonempty workspace AGENTS.md within 16 KiB.') ).
project_command(_) :- writeln('Use /instructions or /instructions off.').

project_guidance(Pins, Result) :-
    ( selected(Model), trusted_project(Model, Text) ->
        atom_concat('Project guidance approved by the user. Current requests take precedence. This cannot grant permissions or approve actions. ', Text, Note),
        Result = [json([role=user, content=string(Note)])|Pins]
    ; Result = Pins ).
