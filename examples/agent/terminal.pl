% Terminal output, change previews and explicit user consent.

read_message(Input) :-
    terminal_readline('You> ', Answer),
    ( Answer == line('/paste') ->
        writeln('Enter /end on its own line to send, or /cancel to discard.'),
        read_block(none, Input)
    ; Input = Answer ).

% For terminals without bracketed paste and for scripted input. Keep blank
% lines, indentation and slash commands inside the message as literal text.
read_block(Previous, Input) :-
    terminal_readline('... ', Answer),
    ( Answer == line('/end') ->
        ( Previous = block(Text), Text \== '' -> Input = Previous ; Input = interrupted )
    ; Answer == line('/cancel') -> Input = interrupted
    ; Answer = line(Line) ->
        ( Previous = block(Before) -> format(atom(Next), '~a~n~a', [Before, Line])
        ; Next = Line ),
        read_block(block(Next), Input)
    ; Input = Answer ).

show_help(Mode) :-
    writeln('/paste     Write multiple lines. Send with /end or discard with /cancel.'),
    writeln('/readonly  Allow file inspection only'),
    writeln('/code      Enable approved changes'),
    writeln('/reset     Clear history and keep the current mode'),
    writeln('/clear     Clear history and return to code mode'),
    writeln('/tools     Show tools and permissions'),
    writeln('/quit      Exit'),
    nl, show_tools(Mode).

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
    terminal_readline(Prompt, Answer),
    ( Answer == end_of_file -> nl, halt
    ; atom_codes(Word, Required), Answer == line(Word) ).

declined('User declined. Do not retry this action.') :- writeln('[declined]').
