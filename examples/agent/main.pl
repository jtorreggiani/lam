% cargo run --features agent -- examples/agent/main.pl --execute
% Use --features network instead to compile without Bash.

:- ensure_loaded('agent.pl').
:- ensure_loaded('model.pl').
:- ensure_loaded('terminal.pl').

main :-
    model(Model),
    format('Chat with ~a. /tools, /readonly, /code, /reset, /clear, /quit~n', [Model]),
    writeln('Files in this directory can be read automatically. Writes require yes.'),
    writeln('Paste text and press Enter to send. Use /paste for manual multiline input.'),
    show_tools(code), context_window(Window),
    format('Model context: ~d tokens.~n', [Window]),
    chat(code, session(Window, [])).

chat(Mode, Session) :-
    read_message(Input),
    ( Input == end_of_file -> nl
    ; Input == interrupted -> chat(Mode, Session)
    ; Input = block(Text) -> send_message(Text, Mode, Session)
    ; Input = line(Line), command(Line, Mode, Session)
    ).

command('/quit', _, _) :- !.
command('/reset', Mode, session(Window, _)) :- !, writeln('History cleared.'), chat(Mode, session(Window, [])).
command('/clear', _, _) :- !, writeln('Context cleared.'), context_window(Window), chat(code, session(Window, [])).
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
