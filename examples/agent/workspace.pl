% Workspace inspections, file changes and stale-preview checks.

:- ensure_loaded('protocol.pl').
:- ensure_loaded('terminal.pl').

read_tool(ls).
read_tool(find).
read_tool(grep).
read_tool(read).
read_tool(list_directory).
read_tool(read_file).

inspect(ls, Path, Args, Result) :-
    option(limit, Args, 500, Limit),
    workspace_search(Path, ls, Limit, Result), format('[ls] ~a~n', [Path]).
inspect(find, Path, Args, Result) :-
    text_field(pattern, Args, Pattern), option(limit, Args, 1000, Limit),
    workspace_search(Path, find(Pattern), Limit, Result), format('[find] ~a~n', [Path]).
inspect(grep, Path, Args, Result) :-
    text_field(pattern, Args, Pattern), option(glob, Args, '*', Glob),
    option(ignoreCase, Args, @(false), @(Ignore)), option(literal, Args, @(false), @(Literal)),
    option(context, Args, 0, Context), option(limit, Args, 100, Limit),
    workspace_search(Path, grep(Pattern,Glob,Ignore,Literal,Context), Limit, Result),
    format('[grep] ~a~n', [Path]).
inspect(read, Path, Args, Result) :-
    option(offset, Args, 1, Offset), option(limit, Args, 2000, Limit),
    workspace_read(Path, Offset, Limit, Result), format('[read] ~a~n', [Path]).
inspect(list_directory, Path, _, Result) :-
    workspace_list(Path, Names), format('[list] ~a~n', [Path]), json_encode(Names, Result).
inspect(read_file, Path, Args, Result) :- inspect(read, Path, Args, Result).

perform(Name, Path, Args, Result) :- dispatch(Name, Path, Args, Result, _).
dispatch(Name, Path, Args, Result, inspected(Name, Path, Args, Result)) :-
    read_tool(Name), inspect(Name, Path, Args, Result).
dispatch(move, Path, Args, Result, Effect) :-
    text_field(destination, Args, Dest),
    ( workspace_file(Path, text(Before), 4194304) -> true ; throw(file_not_found) ),
    ( workspace_file(Dest, missing) -> true ; throw(destination_exists) ),
    format('Move ~a -> ~a~n', [Path, Dest]),
    ( approve('Move this file? Type yes to approve: ', "yes") ->
        workspace_move(Path, Dest, Before),
        format(atom(Result), 'Verified move: ~a -> ~a', [Path, Dest]),
        format('[moved] ~a -> ~a~n', [Path, Dest]), Effect = moved(Path, Dest)
    ; declined(Result), Effect = declined ).
dispatch(write, Path, Args, Result, Effect) :-
    text_field(content, Args, New),
    workspace_file(Path, State),
    ( State = text(Old) -> preview('Replace', Path, Old, New)
    ; preview('Create', Path, '', New) ),
    confirm(Path, State, New, 65536, Result, Effect).
dispatch(edit, Path, Args, Result, Effect) :-
    field(edits, Args, Items), replacements(Items, Edits),
    ( workspace_file(Path, text(Before), 4194304) -> true ; throw(file_not_found) ),
    atom_replace_many(Before, Edits, After),
    previews(Path, Edits),
    confirm(Path, text(Before), After, 4194304, Result, Effect).
% Accept calls from the original four-tool protocol.
dispatch(write_file, Path, Args, Result, Effect) :- dispatch(write, Path, Args, Result, Effect).
dispatch(edit_file, Path, Args, Result, Effect) :-
    text_field(old_text, Args, Old), text_field(new_text, Args, New),
    dispatch(edit, Path, [edits=[json([oldText=string(Old),newText=string(New)])]], Result, Effect).

replacements([], []).
replacements([json(Fields)|Rest], [replace(Old,New)|Edits]) :-
    text_field(oldText, Fields, Old), text_field(newText, Fields, New),
    replacements(Rest, Edits).

confirm(Path, State, New, MaxBytes, Result, Effect) :-
    ( approve('Apply this change? Type yes to approve: ', "yes") ->
        workspace_write(Path, State, New, MaxBytes),
        format('[saved] ~a~n', [Path]), Result = 'Saved successfully', Effect = saved(Path)
    ; declined(Result), Effect = declined ).
