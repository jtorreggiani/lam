% Terminal output, change previews and explicit user consent.

:- ensure_loaded('providers.pl').
:- ensure_loaded('capabilities.pl').
:- ensure_loaded('protocol.pl').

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
    writeln('/ask       Run a separate read-only task with /ask plan QUESTION or /ask review QUESTION'),
    writeln('/agent     Select code, readonly, build, plan or review'),
    writeln('/steps     Set a tool batch limit with N, default or unlimited'),
    writeln('/usage     Show last turn usage'),
    writeln('/instructions  Preview and opt in to AGENTS.md, or disable with off'),
    writeln('/providers List model providers and configuration'),
    writeln('/model     Search presets or switch with /model ALIAS'),
    writeln('/paste     Write multiple lines. Send with /end or discard with /cancel.'),
    writeln('/readonly  Allow file inspection only'),
    writeln('/code      Enable approved changes'),
    writeln('/remember TEXT  Store a persistent fact or rule. TOPIC scopes loading: /remember fact TOPIC: TEXT or /remember rule [TOPIC]: TEXT'),
    writeln('/memories  List stored memories with ids'),
    writeln('/forget ID Delete a stored memory'),
    writeln('/goal TEXT Pin a goal for future requests. Use /goal alone to remove it.'),
    writeln('/focus PATH Include prior file evidence. Use /focus alone to remove it.'),
    writeln('Press Esc to interrupt the current turn.'),
    writeln('/stream on or /stream off  Stream text as it arrives (default on)'),
    writeln('/thinking on or /thinking off  Enable and show model thinking (default off)'),
    writeln('/tokens    Show reply limit, set /tokens N or restore /tokens auto'),
    writeln('/context   Show the goal, thinking mode and history estimate'),
    writeln('/verbose   Toggle full tool reports or set /verbose on or /verbose off'),
    writeln('/save      Save locally and autosave this conversation, including messages'),
    writeln('/new       Start fresh with the default history setting'),
    writeln('/private   Start fresh with saving off'),
    writeln('/sessions [query]  Browse saved sessions and search messages'),
    writeln('/transcript  Show this conversation, including compacted turns'),
    writeln('/view ID   Read a saved conversation locally'),
    writeln('/resume [ID]  Resume a session (default latest) and autosave'),
    writeln('/rename TITLE  Rename this conversation'),
    writeln('/export ID  Save a Markdown copy in the sessions directory'),
    writeln('/delete ID  Delete a saved conversation after confirmation'),
    writeln('/history   Show local tool receipts, including compacted turns'),
    writeln('/reset     Clear memory and preferences, keeping the access mode'),
    writeln('/clear     Clear screen and history, return to code mode'),
    writeln('/extensions Show installed extensions and configuration status'),
    writeln('/tools     Show tools and permissions'),
    writeln('/quit      Exit'),
    nl, show_tools(Mode).

show_tools(Mode) :-
    tool_group(Mode, read, Automatic),
    write('Automatic tools: '), show_names(Automatic),
    ( policy(Mode, write, deny) -> writeln('Read-only mode. Use /code to enable changes.')
    ; extension_tools(Mode, Extra),
      ( Extra == [] -> true ; write('External tools (approval required): '), show_names(Extra) ),
      tool_group(Mode, write, Files),
      write('Preview and approve: '), show_names(Files),
      ( shell_enabled -> writeln('Bash (including Git) requires run. Commands have your full user permissions.')
      ; writeln('Bash disabled. Build with --features agent to enable it.') )
    ).

show_names([json(Tool)|Rest]) :-
    field(function, Tool, json(Function)), field(name, Function, Name),
    write(Name),
    ( Rest == [] -> nl ; write(', '), show_names(Rest) ).

% Display server-provided reasoning once, before tools or the final reply.
% Keep this separate from assistant content, approvals and tool receipts.
display_thinking(on, Fields) :-
    ( text_field(reasoning_content, Fields, Text) ; text_field(reasoning, Fields, Text) ),
    Text \== '', !,
    terminal_text(Text, Safe),
    active_model(Label, _), format('~a thinking> ~a~n', [Label, Safe]), flush_output.
display_thinking(_, _).

display_reply(reply(Text, Report)) :-
    active_model(Label, _),
    ( Text == '' -> true
    ; terminal_markdown(Text, Rendered) -> format('~a>~n~a~n', [Label, Rendered])
    ; terminal_text(Text, Display), format('~a> ~a~n', [Label, Display]) ),
    ( Report == '' -> true
    ; terminal_text(Report, Safe), format('LAM> ~a~n', [Safe]) ).

quoted(Text, Safe) :- json_encode(string(Text), Json), terminal_text(Json, Safe).

previews(_, []).
previews(Path, [replace(Old,New)|Rest]) :-
    preview('Edit', Path, Old, New), previews(Path, Rest).

preview(Action, Path, Old, New) :-
    quoted(Old, Minus), quoted(New, Plus),
    format('~a ~a~n- ~a~n+ ~a~n', [Action, Path, Minus, Plus]).

check_interrupt :- ( terminal_interrupted -> throw(turn_cancelled) ; true ).

approve(Prompt, Required) :-
    check_interrupt, terminal_readline(Prompt, Answer), check_interrupt,
    ( Answer == end_of_file -> nl, halt
    ; atom_codes(Word, Required), Answer == line(Word) ).

declined('User declined. Do not retry this action.') :- writeln('[declined]').

% Append every fragment once. Only interactive terminals add Markdown styles.
stream_thought(Previous, Text) :-
    ( Previous == thinking -> true ; finish_display(Previous), active_model(Label, _), format('~a thinking> ', [Label]) ),
    plain_delta(Text).

stream_answer(markdown(Pending), Text, markdown(Rest)) :- !,
    markdown_delta(Pending, Text, Rest).
stream_answer(plain, Text, plain) :- !, plain_delta(Text).
stream_answer(Previous, Text, Phase) :-
    finish_display(Previous), active_model(Label, _),
    ( terminal_markdown_chunk('', Text, Rest, Display) ->
        Phase = markdown(Rest), format('~a>~n~a', [Label, Display]), flush_output
    ; Phase = plain, format('~a> ', [Label]), plain_delta(Text) ).

plain_delta(Text) :-
    terminal_text(Text, Safe), format('~a', [Safe]), flush_output.

markdown_delta(Pending, Text, Rest) :-
    terminal_markdown_chunk(Pending, Text, Rest, Display),
    format('~a', [Display]), flush_output.

finish_display(none) :- !.
finish_display(markdown(Pending)) :- !, markdown_delta(Pending, '', _), nl.
finish_display(_) :- nl.
