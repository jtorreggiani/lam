% Describe the current permissions and tool schemas to the model.

:- ensure_loaded('registry.pl').
:- ensure_loaded('protocol.pl').

access_description(readonly, 'Read-only mode. You can inspect files with ls, find, grep and read. For edits or shell commands the user must switch to /code.').
access_description(code, Access) :-
    shell_access(Shell),
    atom_concat('File inspections are automatic. Prefer read and edit for file changes, including .gitignore. Never use Bash to bypass a restricted path. File changes require approval with yes. For file moves and renames use the move tool with both complete relative paths. Inspect directories with ls if needed. ', Shell, Access).

shell_access(Access) :-
    ( shell_enabled ->
        Access = 'Use bash for requested commands, including git add and git commit. For commits, inspect the diff, stage the requested changes, infer a concise message and verify success. Bash requires approval with run. Never push unless explicitly requested.'
    ; Access = 'You can write and edit files. Bash is disabled in this build. Shell and Git commands require restarting with --features agent.' ).

capabilities(Profile, Text) :-
    agent_profile(Profile, Access, _, Guidance),
    access_description(Access, Base),
    ( Guidance == '' -> Text = Base ; format(atom(Text), '~a ~a', [Base, Guidance]) ).
