% Shared OpenAI-compatible chat requests and response decoding.

:- ensure_loaded('providers.pl').
:- ensure_loaded('protocol.pl').
:- ensure_loaded('streaming.pl').

context_window(Window) :-
    selected(remote(_, _, _)), !, hosted_limits(Window, _).
context_window(Window) :-
    ( catch(server_window(Size), _, fail) -> Window = Size
    ; Window = 32768, writeln('[model context unknown, estimating 32768 tokens]') ).

server_window(Window) :-
    endpoint(URL), atom_concat(Base, '/v1/chat/completions', URL),
    model(Model), format(atom(Props), '~a/props?model=~a', [Base, Model]),
    http_get(Props, json(Fields), [timeout(2)]),
    field(default_generation_settings, Fields, json(Settings)),
    field(n_ctx, Settings, Window), integer(Window), Window > 0.

% Keep llama.cpp options and usage extensions off hosted requests.
request_settings(Thinking, Stream, URL, Seconds, Headers, Extra) :-
    selected(Choice),
    ( Choice == local ->
        endpoint(URL), request_limits(Seconds, _), Headers = [],
        ( Thinking == on -> Enabled = @(true) ; Enabled = @(false) ),
        ( Stream == on -> Usage = [stream_options=json([include_usage= @(true)])] ; Usage = [] ),
        Extra = [chat_template_kwargs=json([enable_thinking=Enabled])|Usage]
    ; Choice = remote(Id, URL, _), hosted(Id, _, Key, _, Seconds, _),
      Headers = [request_header('Authorization'=bearer(Key))], Extra = [] ).

infer(System, Tools, Output, Pins, History, Response) :-
    chronological(History, [], Messages),
    join(Pins, Messages, Prompt),
    ( Tools == [] -> Options = [] ; Options = [tools=Tools, tool_choice=auto] ),
    post_chat([System|Prompt], Options, Output, Response).

% Stamp each request, including retries and summaries. Never save the clock in history.
timed_system(json([role=system, content=Base]), json([role=system, content=Text])) :-
    current_timestamp(Now),
    format(atom(Text), '~a The current local date and time is ~a. Use this clock for relative dates and times.', [Base, Now]).

post_chat([System|Rest], Options, output(Thinking, Stream, Tokens), Response) :-
    check_interrupt, timed_system(System, Current),
    active_model(Label, Model),
    request_settings(Thinking, Stream, URL, Seconds, Headers, Extra),
    ( Options == [] -> true ; progress('[waiting for ~a, ~ds timeout]~n', [Label, Seconds]) ),
    ( Stream == on -> Streaming = @(true) ; Streaming = @(false) ),
    join(Extra, Options, Fields),
    Body = json([model=Model, messages=[Current|Rest], temperature=0.2, max_tokens=Tokens,
                 stream=Streaming|Fields]),
    ( Stream == on ->
        setup_call_cleanup(
            http_post(URL, Body, Input, [timeout(Seconds), status_code(Status), media_type(Type), as(stream)|Headers]),
            once(read_completion(Input, Status, Type, Thinking, Raw)),
            close(Input))
    ; http_post(URL, Body, Raw, [timeout(Seconds), status_code(Status)|Headers]) ),
    ( Status =:= 200 -> Response = Raw
    ; context_error(Raw, Limit) -> Response = overflow(Limit)
    ; throw(http_error(Status)) ).

context_error(json(Fields), Limit) :-
    field(error, Fields, json(Error)),
    ( field(type, Error, exceed_context_size_error) ; field(type, Error, context_length_exceeded)
    ; field(code, Error, context_length_exceeded) ),
    option(n_ctx, Error, 0, N), ( integer(N) -> Limit = N ; Limit = 0 ).

message(streamed(Fields,_), [displayed|Fields]) :- !.
message(json(Fields), Message) :-
    field(choices, Fields, [json(Choice)|_]),
    ( field(finish_reason, Choice, length) -> throw(response_token_limit) ; true ),
    field(message, Choice, json(Message)).

prompt_usage(streamed(_,Usage), Estimate, Tokens) :- !,
    prompt_usage(json([usage=Usage]), Estimate, Tokens).
prompt_usage(json(Fields), Estimate, Tokens) :-
    ( field(usage, Fields, json(Usage)), field(prompt_tokens, Usage, N), integer(N), N > 0 ->
        Tokens = N
    ; Tokens = Estimate ).
