% Describe the current permissions and tool schemas to the model.

:- ensure_loaded('extensions.pl').
:- ensure_loaded('protocol.pl').

capabilities(readonly, 'Read-only mode. You can inspect files with ls, find, grep and read. For edits or shell commands the user must switch to /code.').
capabilities(code, Access) :-
    shell_access(Shell),
    atom_concat('File inspections are automatic. Prefer read and edit for file changes, including .gitignore. Never use Bash to bypass a restricted path. File changes require approval with yes. For file moves and renames use the move tool with both complete relative paths. Inspect directories with ls if needed. ', Shell, Access).

shell_access(Access) :-
    ( shell_enabled ->
        Access = 'Use bash for requested commands, including git add and git commit. For commits, inspect the diff, stage the requested changes, infer a concise message and verify success. Bash requires approval with run. Never push unless explicitly requested.'
    ; Access = 'You can write and edit files. Bash is disabled in this build. Shell and Git commands require restarting with --features agent.' ).

tools(Mode, Tools) :-
    inspection_tools(Tools, More),
    change_tools(Mode, Changes), extension_tools(Mode, Extra), join(Changes, Extra, More).

inspection_tools([List, Find, Grep, Read|More], More) :-
    tool(ls, 'List a directory. Default path is . and limit is 500.', [path,limit], [], List),
    tool(find, 'Find files recursively by glob such as **/*.rs. Returns workspace paths. Default limit 1000.', [pattern,path,limit], [pattern], Find),
    tool(grep, 'Search file or directory contents by regex or literal. Returns path and line numbers. Optional glob, context (0-20) and match limit (default 100).',
        [pattern,path,glob,ignoreCase,literal,context,limit], [pattern], Grep),
    tool(read, 'Read UTF-8 text. Optional 1-based line offset and line limit (max 2000).', [path,offset,limit], [path], Read).

change_tools(readonly, []).
change_tools(code, Tools) :-
    file_tools(Tools, Extra),
    shell_tools(Extra).

file_tools([Write, Edit, Move|Extra], Extra) :-
    tool(write, 'Create or overwrite a UTF-8 file up to 64 KiB, including missing parents. Requires approval.', [path,content], [path,content], Write),
    tool(edit, 'Apply exact replacements to one file in a single save. Each oldText must match uniquely in the original. Matches cannot overlap.',
        [path,edits], [path,edits], Edit),
    tool(move, 'Move or rename a text file. path is the existing file. destination is the full new filename inside an existing directory. Requires approval and never overwrites.',
        [path,destination], [path,destination], Move).

shell_tools(Extra) :-
    ( shell_enabled ->
        tool(bash, 'Execute a noninteractive command in the workspace, including Git operations such as git status, git diff, git add and git commit -m. The terminal prompts for approval. Returns exit status and combined output. Timeout in seconds (default 30, max 300).',
             [command,timeout], [command], Bash), Extra = [Bash]
    ; Extra = [] ).

tool(Name, Description, Keys, Required, json([type=function, function=Function])) :-
    schema(Keys, Required, Schema),
    Function = json([name=Name, description=Description, parameters=Schema]).

schema(Keys, Required, json([type=object, properties=json(Props), required=Required, additionalProperties= @(false)])) :-
    properties(Keys, Props).
properties([], []).
properties([K=Spec|Ks], [K=Spec|Ps]) :- !, properties(Ks, Ps).
properties([K|Ks], [K=Prop|Ps]) :- property_schema(K, Prop), properties(Ks, Ps).

property_schema(edits, json([type=array,items=Item,minItems=1,maxItems=64])) :- !,
    schema([oldText,newText], [oldText,newText], Item).
property_schema(ignoreCase, json([type=boolean])) :- !.
property_schema(literal, json([type=boolean])) :- !.
property_schema(context, json([type=integer,minimum=0,maximum=20])) :- !.
property_schema(limit, json([type=integer,minimum=1,maximum=2000])) :- !.
property_schema(offset, json([type=integer,minimum=1])) :- !.
property_schema(timeout, json([type=integer,minimum=1,maximum=300])) :- !.
property_schema(_, json([type=string])).
