% Only the CLI changes this session's selection. Never store key values here.
:- dynamic selected/1.
selected(local).

model('Qwen4-35B-A3B-Q4_K_M').
endpoint('http://127.0.0.1:9931/v1/chat/completions').
request_limits(240, 8192).

% Match hosted limits by provider, deployment and served model. A private
% worker can have a smaller window even if it uses the same model name.
model_limits(runpod, 'b1dd8hy2hqo1nb', 'glm-5.3', 262144, 16384).
model_limits(fireworks, shared, 'accounts/fireworks/models/glm-5p3', 1040000, 16384).
model_limits(fireworks, shared, 'accounts/fireworks/models/glm-5p3-flash', 1040000, 16384).

deployment_id(fixed(URL), URL, shared).
deployment_id(deployment(Base, Suffix), URL, Id) :-
    atom_concat(Base, Tail, URL), atom_concat(Id, Suffix, Tail).

hosted_limits(Window, Reply) :-
    selected(remote(Id, URL, Model)),
    hosted(Id, _, _, Style, _, Default),
    deployment_id(Style, URL, Deployment),
    ( model_limits(Id, Deployment, Model, Size, Tokens) -> Window = Size, Reply = Tokens
    ; Window = Default, Reply = 2048 ).

% Leave room for the prompt, file contents and receipts, even on small servers.
response_budget(Window, auto, Tokens) :- !,
    ( selected(local) -> request_limits(_, Max) ; hosted_limits(_, Max) ),
    Quarter is Window // 4,
    ( Quarter < Max -> Tokens = Quarter ; Tokens = Max ).
response_budget(Window, Requested, Tokens) :-
    Half is Window // 2,
    ( Requested > Half -> Tokens = Half ; Tokens = Requested ).

% Provider, display name, credential, endpoint style, timeout, context budget.
hosted(fireworks, 'Fireworks', 'FIREWORKS', fixed('https://api.fireworks.ai/inference/v1/chat/completions'), 90, 32768).
hosted(runpod, 'RunPod', 'RUNPOD', deployment('https://api.runpod.ai/v2/', '/openai/v1/chat/completions'), 180, 32768).

active_model(Label, Model) :-
    selected(Choice),
    ( Choice == local -> Label = 'Qwen', model(Model)
    ; Choice = remote(Id, _, Model), hosted(Id, Label, _, _, _, _) ).

show_model :-
    active_model(Label, Model), format('~a · ~a~n', [Label, Model]).

show_providers :-
    writeln('/model local  (llama.cpp)'),
    ( hosted(Id, _, Key, Style, _, _),
      ( http_credential(Key) -> Status = configured
      ; atom_concat(Key, '_API_KEY missing', Status) ),
      ( Style = fixed(_) -> Args = 'MODEL' ; Args = 'ENDPOINT_ID MODEL' ),
      format('/model ~a ~a  (~a)~n', [Id, Args, Status]), fail
    ; true ).

model_choice(local, local).
model_choice(Args, remote(Id, URL, Model)) :-
    atom_length(Args, N), N =< 512,
    hosted(Id, _, _, Style, _, _),
    atom_concat(Id, ' ', Prefix), atom_concat(Prefix, Rest, Args),
    provider_target(Style, Rest, URL, Model),
    Model \== '', terminal_text(Model, Model), \+ sub_atom(Model, _, _, _, '\n'),
    \+ sub_atom(Model, _, _, _, ' '), \+ sub_atom(Model, _, _, _, '\t').

provider_target(fixed(URL), Model, URL, Model).
provider_target(deployment(Base, Suffix), Args, URL, Model) :-
    atom_concat(Endpoint, Tail, Args), atom_concat(' ', Model, Tail), !,
    atom_codes(Endpoint, [C|Cs]), endpoint_chars([C|Cs]),
    format(atom(URL), '~a~a~a', [Base, Endpoint, Suffix]).

endpoint_chars([]).
endpoint_chars([C|Cs]) :-
    ( C >= 48, C =< 57 ; C >= 65, C =< 90 ; C >= 97, C =< 122 ; C == 45 ; C == 95 ),
    endpoint_chars(Cs).

switch_model(Args, Session, Next) :-
    ( model_choice(Args, Choice) ->
        ( selected(Choice) -> show_model, Next = Session
        ; confirm_model(Choice) ->
            retract(selected(_)), assertz(selected(Choice)),
            context_window(Window), new_session(Window, Next), show_model
        ; writeln('Model unchanged.'), Next = Session )
    ; show_providers, Next = Session ).

confirm_model(local) :- approve('Clear this session and return to local Qwen? Type yes: ', "yes").
confirm_model(remote(Id, _, Model)) :-
    hosted(Id, Label, Key, _, _, _),
    ( http_credential(Key) ->
        format('~a · ~a will receive new messages and tool results, including automatic file reads. Charges may apply.~n', [Label, Model]),
        approve('Clear this session and switch? Type yes: ', "yes")
    ; format('Set ~a_API_KEY before starting just agent.~n', [Key]), fail ).
