% One cancellation scope spans retries, tools and the final model request.
% Always restore the terminal before returning control to the command loop.
run_turn(Profile, Limit, Context, Reply) :-
    setup_call_cleanup(terminal_begin_turn,
        once(complete(run(Profile, Limit), Context, batch([], []), [], Reply)),
        terminal_end_turn).

% One state transition per completed batch. Only run/2 can reach dispatch.
% Only the dispatcher adds events. Neither a summary nor a model reply
% can supply a receipt. A retry here only resends an inference request.
complete(Run, Context, batch(Pending, Batch), Events, Reply) :-
    catch(request_completion(Context, Pending, Batch, Sent, Fields), Error,
          (format(atom(Reason), '~w', [Error]), Fields = request_error(Reason))),
    ( terminal_interrupted ->
        Context = ctx(Size,_,_,_,Memory), remember(Batch, Memory, Saved),
        end_turn([cancelled|Events], Saved, Size, Reply)
    ; Fields = request_error(Why) ->
        Context = ctx(Size,_,_,_,Memory), remember(Batch, Memory, Saved),
        end_turn([request_error(Why)|Events], Saved, Size, Reply)
    ; accept_response(Fields, Run, Sent, Events, Reply) ).

% Entry for standalone response decoding.
handle_response(Fields, Mode, Context, Events, Reply) :-
    step_limit(Mode, Limit), accept_response(Fields, run(Mode, Limit), Context, Events, Reply).

% Even if a provider ignores the absence of tools, the final state cannot
% dispatch. The preceding batch has already been remembered by context.pl.
accept_response(Fields, final, ctx(Size,_,_,_,Memory), Events, Reply) :-
    field(tool_calls, Fields, [_|_]), !, end_turn(Events, Memory, Size, Reply).

% Model text can answer the user. Only executed tools populate the report.
accept_response(Fields, Run, Context, Events, Reply) :-
    field(tool_calls, Fields, Calls), Calls = [_|_], !,
    ( valid_batch(Calls) -> dispatch_batch(Run, Context, Calls, Events, Reply)
    ; Context = ctx(Size,_,_,_,Memory),
      end_turn([invalid_batch|Events], Memory, Size, Reply) ).
accept_response(Fields, _, ctx(Size,_,_,_,Memory), Events, result(Answer, Events, Size, Memory)) :-
    option(tool_calls, Fields, [], Calls), ( Calls == [] ; Calls == @(null) ),
    text_field(content, Fields, Text), Text \== '', !,
    ( Fields = [displayed|_] -> Answer = displayed(Text) ; Answer = Text ).
accept_response(_, _, ctx(Size,_,_,_,Memory), Events, Reply) :-
    end_turn([invalid_response|Events], Memory, Size, Reply).

dispatch_batch(run(Mode, Limit), Context, Calls, Events, Reply) :-
    Assistant = json([role=assistant, content='', tool_calls=Calls]),
    run_calls(Mode, Calls, [Assistant], Pending, [], Batch),
    join(Batch, Events, All),
    report_events(All, Next),
    Context = ctx(Size,_,_,_,Memory),
    ( terminal_interrupted ->
        remember(Batch, Memory, Saved), end_turn([cancelled|Next], Saved, Size, Reply)
    ; Next = [record(_,declined)|_] -> remember(Batch, Memory, Saved), end_turn(Next, Saved, Size, Reply)
    ; stalled(Next) -> remember(Batch, Memory, Saved), end_turn([stalled|Next], Saved, Size, Reply)
    ; continue_turn(run(Mode, Limit), Context, batch(Pending, Batch), Next, Reply) ).

end_turn(Events, Memory, Size, result('', Events, Size, Memory)).

% Charge once per executed batch, independent of inference retries. Keep
% declined and stalled turns terminal, even at the budget boundary.
next_phase(unlimited, more(unlimited)).
next_phase(1, final).
next_phase(N, more(Left)) :- integer(N), N > 1, Left is N - 1.

continue_turn(run(Mode, Limit), Context, Batch, Events, Reply) :-
    next_phase(Limit, Phase),
    ( Phase = more(Left) -> complete(run(Mode, Left), Context, Batch, Events, Reply)
    ; Context = ctx(Size, prompt(User, json([role=system,content=Base]), _, Output, Pins), Past, Used, Memory),
      atom_concat(Base, ' Tool budget exhausted. No tools are available. Report verified progress and remaining work.', Text),
      Final = prompt(User, json([role=system,content=Text]), [], Output, Pins),
      complete(final, ctx(Size, Final, Past, Used, Memory), Batch, [budget|Events], Reply) ).

% Only compare consecutive, non-mutating calls with identical inputs and
% results. A changed file, a different page or a new action breaks the run.
stalled([record(_,A),record(_,B),record(_,C)|_]) :-
    ( A = inspected(_,_,_,_) ; A = failed(_,_) ),
    A == B, B == C.
