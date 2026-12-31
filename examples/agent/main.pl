% cargo run --features agent -- examples/agent/main.pl --execute
% Use --features network instead to compile without Bash.

:- ensure_loaded('agent.pl').
:- ensure_loaded('model.pl').
:- ensure_loaded('terminal.pl').

main :-
    check_extensions,
    model(Model),
    format('LAM · ~a · /help~n', [Model]),
    context_window(Window),
    new_session(Window, Empty), chat(code, Empty).

chat(Mode, Session) :-
    read_message(Input),
    ( Input == end_of_file -> nl
    ; Input == interrupted -> chat(Mode, Session)
    ; Input = block(Text) -> send_message(Text, Mode, Session)
    ; Input = line(Line), command(Line, Mode, Session)
    ).

command('/quit', _, _) :- !.
command('/help', Mode, H) :- !, show_help(Mode), chat(Mode, H).
command('/reset', Mode, session(Window, _, _)) :- !,
    new_session(Window, Empty), writeln('History cleared.'), chat(Mode, Empty).
command('/history', Mode, Session) :- !,
    Session = session(_, _, memory(_, Log)), show_history(Log), chat(Mode, Session).
command('/context', Mode, Session) :- !,
    Session = session(Window, prefs(Goal, Focus, output(Thinking, Stream), Style), memory(History, _)),
    estimate(History, Used), terminal_text(Goal, Safe), terminal_text(Focus, Path),
    format('History ~d estimated tokens, window ~d, thinking ~a, streaming ~a, reports ~a~nGoal: ~a~nFocus: ~a~n', [Used, Window, Thinking, Stream, Style, Safe, Path]),
    chat(Mode, Session).
command(Line, Mode, session(W, prefs(G,F,T,Old), Memory)) :-
    report_mode(Line, Old, New), !,
    format('Tool reports: ~a~n', [New]),
    chat(Mode, session(W, prefs(G,F,T,New), Memory)).
command(Line, Mode, session(W, Prefs, Memory)) :-
    preference(Line, Prefs, Next), !,
    writeln('Updated. Use /context to review.'),
    chat(Mode, session(W, Next, Memory)).
command('/clear', _, _) :- !, writeln('Context cleared.'), context_window(Window), new_session(Window, Empty), chat(code, Empty).
command('/extensions', Mode, H) :- !, show_extensions, chat(Mode, H).
command('/tools', Mode, H) :- !, show_tools(Mode), chat(Mode, H).
command('/readonly', _, H) :- !, show_tools(readonly), chat(readonly, H).
command('/code', _, H) :- !, show_tools(code), chat(code, H).
command('', Mode, H) :- !, chat(Mode, H).
command(Line, Mode, Session) :- send_message(Line, Mode, Session).

send_message(Line, Mode, Session) :-
    ( catch(turn(Mode, Line, Session, Reply, Next), Error,
            (format(atom(Msg), 'Chat error: ~w', [Error]), terminal_text(Msg, Safe), writeln(user_error, Safe), fail))
    -> display_reply(Reply), chat(Mode, Next)
    ;  chat(Mode, Session)
    ).

preference('/goal', prefs(_, F, T, S), prefs('', F, T, S)).
preference('/focus', prefs(G, _, T, S), prefs(G, '', T, S)).
preference('/thinking on', prefs(G,F,output(_,A),S), prefs(G,F,output(on,A),S)).
preference('/thinking off', prefs(G,F,output(_,A),S), prefs(G,F,output(off,A),S)).
preference('/stream on', prefs(G,F,output(T,_),S), prefs(G,F,output(T,on),S)).
preference('/stream off', prefs(G,F,output(T,_),S), prefs(G,F,output(T,off),S)).
preference(Line, prefs(_, F, T, S), prefs(Goal, F, T, S)) :- atom_concat('/goal ', Goal, Line).
preference(Line, prefs(G, _, T, S), prefs(G, Path, T, S)) :- atom_concat('/focus ', Path, Line).

report_mode('/verbose', compact, verbose).
report_mode('/verbose', verbose, compact).
report_mode('/verbose on', _, verbose).
report_mode('/verbose off', _, compact).
