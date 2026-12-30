% cargo run --features agent -- examples/agent/main.pl --execute
% Use --features network instead to compile without Bash.

:- ensure_loaded('agent.pl').
:- ensure_loaded('model.pl').
:- ensure_loaded('terminal.pl').

main :-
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
    Session = session(Window, prefs(Goal, Focus, Thinking), memory(History, _)),
    estimate(History, Used), terminal_text(Goal, Safe), terminal_text(Focus, Path),
    format('History ~d estimated tokens, window ~d, thinking ~a~nGoal: ~a~nFocus: ~a~n', [Used, Window, Thinking, Safe, Path]),
    chat(Mode, Session).
command(Line, Mode, session(W, Prefs, Memory)) :-
    preference(Line, Prefs, Next), !,
    writeln('Updated. Use /context to review.'),
    chat(Mode, session(W, Next, Memory)).
command('/clear', _, _) :- !, writeln('Context cleared.'), context_window(Window), new_session(Window, Empty), chat(code, Empty).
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

preference('/goal', prefs(_, F, T), prefs('', F, T)).
preference('/focus', prefs(G, _, T), prefs(G, '', T)).
preference('/thinking on', prefs(G, F, _), prefs(G, F, on)).
preference('/thinking off', prefs(G, F, _), prefs(G, F, off)).
preference(Line, prefs(_, F, T), prefs(Goal, F, T)) :- atom_concat('/goal ', Goal, Line).
preference(Line, prefs(G, _, T), prefs(G, Path, T)) :- atom_concat('/focus ', Path, Line).
