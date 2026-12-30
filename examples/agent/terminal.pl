% Terminal output, change previews and explicit user consent.

show_tools(Mode) :-
    writeln('Automatic tools: ls, find, grep, read'),
    ( Mode == readonly -> writeln('Read-only mode. Use /code to enable changes.')
    ; writeln('Preview and approve: write, edit, move'),
      ( shell_enabled -> writeln('Bash (including Git) requires run. Commands have your full user permissions.')
      ; writeln('Bash disabled. Build with --features agent to enable it.') )
    ).

display_reply(reply(Text, Report)) :-
    ( Text == '' -> true
    ; terminal_markdown(Text, Rendered) -> format('Qwen>~n~a~n', [Rendered])
    ; terminal_text(Text, Display), format('Qwen> ~a~n', [Display]) ),
    terminal_text(Report, Safe), format('LAM> ~a~n', [Safe]).

quoted(Text, Safe) :- json_encode(string(Text), Json), terminal_text(Json, Safe).

previews(_, []).
previews(Path, [replace(Old,New)|Rest]) :-
    preview('Edit', Path, Old, New), previews(Path, Rest).

preview(Action, Path, Old, New) :-
    quoted(Old, Minus), quoted(New, Plus),
    format('~a ~a~n- ~a~n+ ~a~n', [Action, Path, Minus, Plus]).

approve(Prompt, Required) :-
    write(Prompt), flush_output, read_line_to_codes(user_input, Answer),
    ( Answer == end_of_file -> nl, halt ; Answer == Required ).

declined('User declined. Do not retry this action.') :- writeln('[declined]').
