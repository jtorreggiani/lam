% SSE over an ordinary HTTP input stream. Nothing in a partial response
% can reach the dispatcher. Only completed answer text enters history.
:- ensure_loaded('protocol.pl').
:- ensure_loaded('terminal.pl').

read_completion(Input, 200, 'text/event-stream', Thinking, Reply) :- !,
    catch(stream_events(Input, Thinking, state(none, [], [], pending, none), Reply),
          Error, (nl, throw(Error))).
% A server can ignore stream=true or return an ordinary JSON error.
read_completion(Input, Status, _, _, Reply) :-
    json_lines(Input, [], Parts),
    fragments(Parts, Text),
    ( catch(json_decode(Text, Reply), _, fail) -> true
    ; Status =:= 200 -> throw(invalid_chat_response)
    ; throw(http_error(Status)) ).

json_lines(Input, Acc, Parts) :-
    read_line_to_string(Input, Line),
    ( Line == end_of_file -> Parts = Acc
    ; ( Acc == [] -> Next = [Line] ; Next = [Line,'\n'|Acc] ),
      json_lines(Input, Next, Parts) ).

% Comments and metadata carry no model content. Multiple data fields in
% one event are joined with LF, independently of transport chunk boundaries.
event_data(Input, Acc, Data) :-
    read_line_to_string(Input, Line),
    ( Line == end_of_file -> throw(incomplete_stream)
    ; Line == '' ->
        ( Acc == [] -> event_data(Input, [], Data) ; fragments(Acc, Data) )
    ; atom_concat('data:', Rest, Line) ->
        ( atom_concat(' ', Text, Rest) -> true ; Text = Rest ),
        ( Acc == [] -> Next = [Text] ; Next = [Text,'\n'|Acc] ),
        event_data(Input, Next, Data)
    ; event_data(Input, Acc, Data) ).

stream_events(Input, Thinking, State, Reply) :-
    event_data(Input, [], Data),
    ( terminal_input_pending -> throw(stream_cancelled) ; true ),
    ( Data == '[DONE]' ->
        ( finish_stream(State, Reply) -> true ; throw(incomplete_stream) )
    ; ( json_decode(Data, json(Chunk)), stream_chunk(Chunk, Thinking, State, Next) ->
            stream_events(Input, Thinking, Next, Reply)
      ; throw(invalid_stream_event) ) ).

stream_chunk(Chunk, Thinking, state(Phase, Parts, Calls, Stop, Usage),
             state(NewPhase, NewParts, NewCalls, NewStop, NewUsage)) :-
    ( field(error, Chunk, _) -> throw(stream_server_error) ; true ),
    ( field(usage, Chunk, json(U)) -> NewUsage = json(U) ; NewUsage = Usage ),
    field(choices, Chunk, Choices),
    ( Choices == [] ->
        NewPhase = Phase, NewParts = Parts, NewCalls = Calls, NewStop = Stop
    ; Choices = [json(Choice)], Stop == pending, option(index, Choice, 0, 0),
      field(delta, Choice, json(Delta)),
      option(finish_reason, Choice, @(null), Reason),
      ( Reason == @(null) -> NewStop = pending
      ; Reason == length -> throw(response_token_limit)
      ; NewStop = Reason ),
      option(tool_calls, Delta, [], Updates),
      ( Updates == @(null) -> NewCalls = Calls ; merge_calls(Updates, Calls, NewCalls) ),
      ( Thinking == on, ( text_field(reasoning_content, Delta, Thought)
                        ; text_field(reasoning, Delta, Thought) ), Thought \== '' ->
          stream_thought(Phase, Thought), Mid = thinking
      ; Mid = Phase ),
      ( text_field(content, Delta, Text), Text \== '' ->
          stream_answer(Mid, Text, NewPhase), NewParts = [Text|Parts]
      ; NewPhase = Mid, NewParts = Parts ) ).

finish_stream(state(Phase, Parts, Calls, Stop, Usage), streamed(Fields, Usage)) :-
    ( Stop == stop, Calls == [] ->
        fragments(Parts, Text), Fields = [content=string(Text)]
    ; Stop == tool_calls, Calls = [_|_],
      completed_calls(Calls, 0, Completed), Fields = [tool_calls=Completed] ),
    finish_display(Phase).

% Keep a sorted list of partial calls. Fragments for different indices
% can arrive interleaved. Validate all argument objects before dispatch.
merge_calls([], Calls, Calls).
merge_calls([json(Update)|More], Before, Calls) :-
    field(index, Update, Index), integer(Index), Index >= 0,
    merge_call(Index, Update, Before, Next),
    merge_calls(More, Next, Calls).

merge_call(I, Update, [call(J,Id,Name,Args)|Rest], [call(J,Id,Name,Args)|Next]) :-
    I > J, !, merge_call(I, Update, Rest, Next).
merge_call(I, Update, Calls, [call(I,Id,Name,Args)|Rest]) :-
    ( Calls = [call(I,OldId,OldName,OldArgs)|Rest] -> true
    ; Rest = Calls, OldId = [], OldName = [], OldArgs = [] ),
    option(type, Update, function, function),
    option(function, Update, json([]), json(Fn)),
    add_fragment(id, Update, OldId, Id),
    add_fragment(name, Fn, OldName, Name),
    add_fragment(arguments, Fn, OldArgs, Args).

add_fragment(Key, Fields, Before, After) :-
    ( field(Key, Fields, Value), Value \== @(null) ->
        text_field(Key, Fields, Text),
        ( Text == '' -> After = Before ; After = [Text|Before] )
    ; After = Before ).

completed_calls([], _, []).
completed_calls([call(I,Ids,Names,Args)|Rest], I, [Call|More]) :-
    fragments(Ids, Id), Id \== '', fragments(Names, Name), Name \== '',
    fragments(Args, Arguments), json_decode(Arguments, json(_)),
    Call = json([id=Id, type=function, function=json([name=Name, arguments=Arguments])]),
    Next is I + 1, completed_calls(Rest, Next, More).

% Pairwise reduction avoids repeatedly copying the growing prefix.
fragments([], '') :- !.
fragments([Text], Text) :- !.
fragments(Parts, Text) :- combine_pairs(Parts, Next), fragments(Next, Text).

combine_pairs([], []).
combine_pairs([A], [A]).
combine_pairs([A,B|Rest], [C|More]) :-
    atom_concat(B, A, C), combine_pairs(Rest, More).
