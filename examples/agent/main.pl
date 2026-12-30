% cargo run --features agent -- examples/agent/main.pl --execute
% Use --features network instead to compile without Bash.

:- ensure_loaded('agent.pl').
:- ensure_loaded('model.pl').
:- ensure_loaded('terminal.pl').

main :-
    model(Model),
    format('Chat with ~a. /tools, /readonly, /code, /reset, /quit~n', [Model]),
    writeln('Files in this directory can be read automatically. Writes require yes.'),
    show_tools(code), context_window(Window),
    format('Model context: ~d tokens.~n', [Window]),
    chat(code, session(Window, [])).

chat(Mode, Session) :-
    write('You> '), flush_output,
    read_line_to_codes(user_input, Codes),
    ( Codes == end_of_file -> nl
    ; atom_codes(Line, Codes), command(Line, Mode, Session)
    ).

command('/quit', _, _) :- !.
command('/reset', Mode, session(Window, _)) :- !, writeln('History cleared.'), chat(Mode, session(Window, [])).
command('/tools', Mode, H) :- !, show_tools(Mode), chat(Mode, H).
command('/readonly', _, H) :- !, show_tools(readonly), chat(readonly, H).
command('/code', _, H) :- !, show_tools(code), chat(code, H).
command('', Mode, H) :- !, chat(Mode, H).
command(Line, Mode, Session) :-
    ( catch(turn(Mode, Line, Session, Reply, Next), Error,
            (format(atom(Msg), 'Chat error: ~w', [Error]), terminal_text(Msg, Safe), writeln(user_error, Safe), fail))
    -> display_reply(Reply), chat(Mode, Next)
    ;  chat(Mode, Session)
    ).
