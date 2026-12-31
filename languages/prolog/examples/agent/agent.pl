% Drive a single turn from the user message through tool batches to a reply.

:- ensure_loaded('context.pl').
:- ensure_loaded('protocol.pl').
:- ensure_loaded('reports.pl').
:- ensure_loaded('tools.pl').

turn(Mode, Line, Session, Reply, Next) :-
    chat_turn(Mode, Line, Session, Reply, Next, _).

chat_turn(Mode, Line, session(Window, Prefs, Memory), Reply, session(Size, Prefs, Next), Text) :-
    User = json([role=user, content=string(Line)]),
    start_context(Mode, Window, Prefs, User, Memory, Context),
    complete(Mode, Context, batch([], []), [], result(Answer, Events, Size, Candidate)),
    ( Answer = displayed(Text) -> Visible = '' ; Text = Answer, Visible = Text ),
    Prefs = prefs(_, _, _, Style),
    finish_turn(Style, Events, Visible, Reply),
    Candidate = memory(History, Log),
    Memory = memory(_, Previous),
    ( Text \== '' -> Next = memory([json([role=assistant, content=string(Text)])|History], Log)
    ; Log \== Previous -> Next = Candidate
    ; Next = Memory ).

% Only the dispatcher adds events. Neither a summary nor a model reply
% can supply a receipt. A retry here only resends an inference request.
complete(Mode, Context, batch(Pending, Batch), Events, Reply) :-
    catch(request_completion(Context, Pending, Batch, Sent, Fields), Error,
          (format(atom(Reason), '~w', [Error]), Fields = request_error(Reason))),
    ( Fields = request_error(Why) ->
        Context = ctx(Size,_,_,_,Memory), remember(Batch, Memory, Saved),
        end_turn([request_error(Why)|Events], Saved, Size, Reply)
    ; handle_response(Fields, Mode, Sent, Events, Reply) ).

% Model text can answer the user. Only executed tools populate the report.
handle_response(Fields, Mode, Context, Events, Reply) :-
    field(tool_calls, Fields, Calls), Calls = [_|_], !,
    ( valid_batch(Calls) -> dispatch_batch(Mode, Context, Calls, Events, Reply)
    ; Context = ctx(Size,_,_,_,Memory),
      end_turn([invalid_batch|Events], Memory, Size, Reply) ).
handle_response(Fields, _, ctx(Size,_,_,_,Memory), Events, result(Answer, Events, Size, Memory)) :-
    option(tool_calls, Fields, [], Calls), ( Calls == [] ; Calls == @(null) ),
    text_field(content, Fields, Text), Text \== '', !,
    ( Fields = [displayed|_] -> Answer = displayed(Text) ; Answer = Text ).
handle_response(_, _, ctx(Size,_,_,_,Memory), Events, Reply) :-
    end_turn([invalid_response|Events], Memory, Size, Reply).

dispatch_batch(Mode, Context, Calls, Events, Reply) :-
    Assistant = json([role=assistant, content='', tool_calls=Calls]),
    run_calls(Mode, Calls, [Assistant], Pending, [], Batch),
    join(Batch, Events, All),
    report_events(All, Next),
    Context = ctx(Size,_,_,_,Memory),
    ( Next = [record(_,declined)|_] -> remember(Batch, Memory, Saved), end_turn(Next, Saved, Size, Reply)
    ; stalled(Next) -> remember(Batch, Memory, Saved), end_turn([stalled|Next], Saved, Size, Reply)
    ; complete(Mode, Context, batch(Pending, Batch), Next, Reply) ).

end_turn(Events, Memory, Size, result('', Events, Size, Memory)).

% Only compare consecutive, non-mutating calls with identical inputs and
% results. A changed file, a different page or a new action breaks the run.
stalled([record(_,A),record(_,B),record(_,C)|_]) :-
    ( A = inspected(_,_,_,_) ; A = failed(_,_) ),
    A == B, B == C.
