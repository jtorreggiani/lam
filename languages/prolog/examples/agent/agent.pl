% Drive a single turn from the user message through tool batches to a reply.

:- ensure_loaded('context.pl').
:- ensure_loaded('protocol.pl').
:- ensure_loaded('reports.pl').
:- ensure_loaded('tools.pl').
:- ensure_loaded('runner.pl').
:- ensure_loaded('task.pl').

turn(Mode, Line, Session, Reply, Next) :-
    chat_turn(Mode, Line, Session, Reply, Next, _).

% Keep streamed text in memory once. A failed turn with effects still commits its receipts.
chat_turn(Mode, Line, session(Window, Prefs, Memory), Reply, session(Size, Prefs, Next), Text) :-
    reset_usage, emit_event(turn_started(Mode)),
    User = json([role=user, content=string(Line)]),
    start_context(Mode, Window, Prefs, User, Memory, Context),
    step_limit(Mode, Limit),
    run_turn(Mode, Limit, Context, result(Answer, Events, Size, Candidate)),
    emit_event(turn_completed(Mode)),
    ( Answer = displayed(Text) -> Visible = '' ; Text = Answer, Visible = Text ),
    Prefs = prefs(_, _, _, Style),
    finish_turn(Style, Events, Visible, Reply),
    Candidate = memory(History, Log),
    Memory = memory(_, Previous),
    ( Text \== '' -> Next = memory([json([role=assistant, content=string(Text)])|History], Log)
    ; Log \== Previous -> Next = Candidate
    ; Next = Memory ).
