% cargo run --features agent -- languages/prolog/examples/agent/main.pl --execute
% Use --features network instead to compile without Bash.

:- ensure_loaded('agent.pl').
:- ensure_loaded('sessions.pl').
:- ensure_loaded('model.pl').
:- ensure_loaded('terminal.pl').

main :-
    check_extensions, load_presets, load_history_settings, load_memories,
    model(Model),
    format('LAM · ~a · /help~n', [Model]),
    context_window(Window),
    new_session(Window, Empty), chat(code, Empty).

% Only a single input line can be a command. Pasted blocks are always model input.
chat(Mode, Session) :-
    read_message(Input),
    ( Input == end_of_file -> nl
    ; Input == interrupted -> chat(Mode, Session)
    ; Input = block(Text) -> send_message(Text, Mode, Session)
    ; Input = line(Line), command(Line, Mode, Session)
    ).

command('/quit', _, _) :- !.
command(Line, Mode, H) :-
    session_command(Line, Action, Arg), !,
    ( catch(session_action(Action,Arg,H,New),_,fail) -> Next = New
    ; writeln('Session command failed. Check the ID, arguments and saved files.'), Next = H ),
    chat(Mode,Next).
command(Line, Mode, H) :-
    ( Line == '/ask' -> Args = '' ; atom_concat('/ask ', Args, Line) ), !,
    ask_task(Args, H), chat(Mode, H).
command('/usage', Mode, H) :- !, show_usage, chat(Mode, H).
command('/agent', Mode, H) :- !, show_profile(Mode), chat(Mode, H).
command(Line, Mode, H) :-
    atom_concat('/agent ', Name, Line), !,
    ( agent_profile(Name, _, _, _) -> Next = Name, set_steps(default)
    ; writeln('Unknown agent. Use code, readonly, build, plan or review.'), Next = Mode ),
    show_profile(Next), show_tools(Next), chat(Next, H).
command(Line, Mode, H) :-
    ( Line == '/steps' ; atom_concat('/steps ', _, Line) ), !,
    steps_command(Line), show_profile(Mode), chat(Mode, H).
command(Line, Mode, H) :-
    ( Line == '/instructions' ; atom_concat('/instructions ', _, Line) ), !,
    project_command(Line), chat(Mode, H).
command('/providers', Mode, H) :- !, show_providers, chat(Mode, H).
command('/model', Mode, H) :- !, pick_model(H, Next), chat(Mode, Next).
command(Line, Mode, H) :-
    atom_concat('/model ', Args, Line), !, switch_model(Args, H, Next), chat(Mode, Next).
command('/help', Mode, H) :- !, show_help(Mode), chat(Mode, H).
command('/reset', Mode, session(Window, _, _)) :- !,
    fresh_journal, new_session(Window, Empty), writeln('History cleared.'), chat(Mode, Empty).
command('/history', Mode, Session) :- !,
    Session = session(_, _, memory(_, Log)), show_history(Log), chat(Mode, Session).
command('/context', Mode, Session) :- !,
    Session = session(Window, Prefs, memory(History, Log)),
    Prefs = prefs(Goal, Focus, Output, Style), Output = output(Thinking, Stream, Limit),
    prompt_parts(Mode, '', Prefs, Log, System, Tools, Pins),
    estimate_prompt(System, Tools, Pins, History, Used),
    prompt_budget(Window, Limit, Tokens, _, Threshold),
    ( Used < Threshold -> Free is Threshold - Used ; Free = 0 ),
    terminal_text(Goal, Safe), terminal_text(Focus, Path),
    show_model,
    format('Estimated prompt ~d tokens, window ~d, reply limit ~d~n~d tokens until compaction~n', [Used, Window, Tokens, Free]),
    format('Thinking ~a, streaming ~a, reports ~a~nGoal: ~a~nFocus: ~a~n', [Thinking, Stream, Style, Safe, Path]),
    chat(Mode, Session).
command(Line, Mode, Session) :-
    ( Line == '/tokens' ; atom_concat('/tokens ', _, Line) ), !,
    Session = session(W, prefs(G,F,output(T,S,Old),Style), Memory),
    Max is W // 2,
    ( Line == '/tokens' -> Limit = Old
    ; Line == '/tokens auto' -> Limit = auto
    ; atom_concat('/tokens ', Arg, Line), atom_codes(Arg, Codes),
      catch(number_codes(N, Codes), _, fail), integer(N), N > 0, N =< Max -> Limit = N
    ; format('Use /tokens auto or /tokens N (1 to ~d).~n', [Max]), Limit = Old ),
    response_budget(W, Limit, Tokens), format('Reply limit: ~d tokens~n', [Tokens]),
    changed_preferences(Mode, session(W, prefs(G,F,output(T,S,Limit),Style), Memory)).
command(Line, Mode, session(W, prefs(G,F,T,Old), Memory)) :-
    report_mode(Line, Old, New), !,
    format('Tool reports: ~a~n', [New]),
    changed_preferences(Mode, session(W, prefs(G,F,T,New), Memory)).
command(Line, Mode, session(W, Prefs, Memory)) :-
    preference(Line, Prefs, Next), !,
    writeln('Updated. Use /context to review.'),
    changed_preferences(Mode, session(W, Next, Memory)).
command('/clear', _, _) :- !,
    forget_project, set_steps(default), fresh_journal, context_window(Window), new_session(Window, Empty),
    ( terminal_clear -> true ; writeln('Context cleared.') ),
    chat(code, Empty).
command(Line, Mode, H) :-
    memory_line(Line), !, memory_command(Line), chat(Mode, H).
command('/extensions', Mode, H) :- !, show_extensions, chat(Mode, H).
command('/tools', Mode, H) :- !, show_tools(Mode), chat(Mode, H).
command('/readonly', _, H) :- !, set_steps(default), show_tools(readonly), chat(readonly, H).
command('/code', _, H) :- !, set_steps(default), show_tools(code), chat(code, H).
command('', Mode, H) :- !, chat(Mode, H).
command(Line, Mode, Session) :- send_message(Line, Mode, Session).

changed_preferences(Mode, Session) :- autosave(Session), chat(Mode,Session).

send_message(Line, Mode, Session) :-
    record_input(Line, Session),
    ( catch(chat_turn(Mode, Line, Session, Reply, Next, Text), Error,
            (format(atom(Msg), 'Chat error: ~w', [Error]), terminal_text(Msg, Safe), writeln(user_error, Safe), fail))
    -> record_answer(Text, Next), display_reply(Reply), chat(Mode, Next)
    ;  record_answer('', Session), chat(Mode, Session)
    ).

preference('/goal', prefs(_, F, T, S), prefs('', F, T, S)).
preference('/focus', prefs(G, _, T, S), prefs(G, '', T, S)).
preference('/thinking on', prefs(G,F,output(_,A,L),S), prefs(G,F,output(on,A,L),S)).
preference('/thinking off', prefs(G,F,output(_,A,L),S), prefs(G,F,output(off,A,L),S)).
preference('/stream on', prefs(G,F,output(T,_,L),S), prefs(G,F,output(T,on,L),S)).
preference('/stream off', prefs(G,F,output(T,_,L),S), prefs(G,F,output(T,off,L),S)).
preference(Line, prefs(_, F, T, S), prefs(Goal, F, T, S)) :- atom_concat('/goal ', Goal, Line).
preference(Line, prefs(G, _, T, S), prefs(G, Path, T, S)) :- atom_concat('/focus ', Path, Line).

report_mode('/verbose', compact, verbose).
report_mode('/verbose', verbose, compact).
report_mode('/verbose on', _, verbose).
report_mode('/verbose off', _, compact).
