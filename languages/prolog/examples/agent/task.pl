% Single-shot API for trusted callers and /ask. The child gets only the
% supplied question, the current model and workspace, and its own receipts.
% No CLI input, parent history, project pins, journal writes or tools that
% require approval. Run synchronously between turns in this single CLI.
agent_query(Profile, Question, Window, Result) :-
    recording(off), \+ in_task(yes), policy(Profile, write, deny),
    agent_profile(Profile, readonly, Limit, _), integer(Limit),
    atom(Question), Question \== '', integer(Window), Window > 0,
    system_message(Profile, Tools, System),
    User = json([role=user, content=string(Question)]),
    estimate_prompt(System, Tools, [], [User], Used),
    Prompt = prompt(User, System, Tools, output(off, off, auto), []),
    Context = ctx(Window, Prompt, [User], Used, memory([User], [])),
    setup_call_cleanup(
        begin_task,
        once(query_result(Profile, Limit, Context, Result)),
        end_task).

begin_task :- assertz(in_task(yes)), reset_usage.
end_task :- retract(in_task(yes)).

query_result(Profile, Limit, Context, json([answer=string(Text), report=string(Report),
                                          steps=S, prompt_tokens=T, attempts=C])) :-
    emit_event(turn_started(Profile)),
    run_turn(Profile, Limit, Context, result(Text, Events, _, _)),
    finish_turn(compact, Events, Text, reply(_, Report)),
    turn_usage(S, T, C), emit_event(turn_completed(Profile)).

ask_task(Args, session(Window, _, _)) :-
    % Match the bounded set of profile prefixes. Enumerating every split of
    % a long question would allocate all of its prefixes and suffixes.
    ( agent_profile(Profile, readonly, Limit, _), integer(Limit),
      atom_concat(Profile, ' ', Prefix), atom_concat(Prefix, Question, Args),
      agent_query(Profile, Question, Window, json(Fields)) ->
        text_field(answer, Fields, Text), text_field(report, Fields, Report),
        display_reply(reply(Text, Report))
    ; writeln('Use /ask plan QUESTION or /ask review QUESTION.') ).
