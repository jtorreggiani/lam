% Enumerate the actual policy relation including duplicate or extra answers.
:- ensure_loaded('../main.pl').

print_phases(65) :- !.
print_phases(N) :-
    findall(Phase, next_phase(N, Phase), [Only]), writeln(Only),
    M is N + 1, print_phases(M).

probe :-
    ( policy(Profile, Operation, Decision),
      format('~a ~a ~a~n', [Profile, Operation, Decision]), fail
    ; true ),
    print_phases(1),
    findall(Phase, next_phase(unlimited, Phase), [Last]), writeln(Last).
?- probe,halt.
