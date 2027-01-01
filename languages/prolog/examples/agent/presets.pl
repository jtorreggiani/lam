% Personal model aliases are data. Only the trusted provider registry supplies
% hosts and credentials. Validate the entire file before installing any entry.
:- ensure_loaded('protocol.pl').
:- dynamic presets/1.
presets([]).

load_presets :-
    ( catch(read_presets(Items), _, fail) ->
        retract(presets(_)), assertz(presets(Items))
    ; writeln('Cannot load ~/.lam/agent/models.json. Check the file and restart. Using built-in provider commands.') ).

read_presets(Items) :-
    home_directory(Home), atom_concat(Home, '/.lam/agent/models.json', Path),
    catch(read_file_to_codes(Path, Codes, []), error(existence_error(source_sink,_),_), Codes = missing),
    ( Codes == missing -> Items = []
    ; atom_codes(Text, Codes), json_decode(Text, json([models=json(Entries)])),
      parse_presets(Entries, [], Items) ).

parse_presets([], _, []).
% Leave the starter RunPod preset inactive until a deployment is configured.
parse_presets([_=json(Fields)|Rest], Seen, Items) :-
    text_field(provider, Fields, runpod), text_field(endpointId, Fields, 'YOUR_ENDPOINT_ID'), !,
    parse_presets(Rest, Seen, Items).
parse_presets([Alias=json(Fields)|Rest], Seen, [preset(Alias, Choice, Window, Tokens)|Items]) :-
    preset_fields(Fields), Alias \== local, atom_codes(Alias, [C|Cs]), endpoint_chars([C|Cs]),
    text_field(provider, Fields, Id), text_field(model, Fields, Model),
    hosted(Id, _, _, Style, _, _),
    ( Style = fixed(_) -> \+ field(endpointId, Fields, _), Args = Model
    ; text_field(endpointId, Fields, Endpoint), format(atom(Args), '~a ~a', [Endpoint, Model]) ),
    format(atom(Command), '~a ~a', [Id, Args]), model_choice(Command, Choice),
    \+ registry_member(Choice, Seen),
    default_limits(Choice, DefaultWindow, DefaultTokens),
    option(contextWindow, Fields, DefaultWindow, Window), integer(Window), Window >= 4096,
    option(maxTokens, Fields, DefaultTokens, Tokens), integer(Tokens), Tokens > 0,
    parse_presets(Rest, [Choice|Seen], Items).

preset_fields([]).
preset_fields([Key=_|Rest]) :-
    registry_member(Key, [provider,model,endpointId,contextWindow,maxTokens]),
    preset_fields(Rest).

preset(Alias, Choice, Window, Tokens) :-
    presets(Items), registry_member(preset(Alias, Choice, Window, Tokens), Items).
% Built-in aliases, available even without ~/.lam/agent/models.json. A
% personal preset with the same alias or the same target shadows the built-in.
preset(Alias, Choice, Window, Tokens) :-
    builtin_preset(Alias, Id, Model),
    hosted(Id, _, _, fixed(URL), _, _),
    Choice = remote(Id, URL, Model),
    \+ builtin_shadowed(Alias, Choice),
    default_limits(Choice, Window, Tokens).

builtin_preset(kimi, fireworks, 'accounts/fireworks/models/kimi-k3').

builtin_shadowed(Alias, _) :-
    presets(Items), registry_member(preset(Alias, _, _, _), Items).
builtin_shadowed(_, Choice) :-
    presets(Items), registry_member(preset(_, Choice, _, _), Items).

model_row(local, local, Label) :-
    model(Model), format(atom(Label), 'local · ~a', [Model]).
model_row(Alias, Choice, Label) :-
    preset(Alias, Choice, _, _), Choice = remote(Id, _, Model),
    hosted(Id, Provider, Key, _, _, _),
    ( http_credential(Key) -> Status = '' ; Status = ' · key missing' ),
    format(atom(Label), '~a · ~a · ~a~a', [Alias, Provider, Model, Status]).

picker_row(Label, Alias) :-
    model_row(Alias, Choice, Name),
    ( selected(Choice) -> atom_concat('* ', Name, Label)
    ; Label = Name ).

pick_model(Session, Next) :-
    show_model, findall(Label, picker_row(Label, _), Labels),
    ( terminal_select('Select model (type to filter, Esc to cancel)', Labels, Pick) ->
        ( Pick == [] -> Next = Session
        ; picker_row(Pick, Alias), switch_model(Alias, Session, Next) )
    ; list_models(Labels), Next = Session ).

list_models([]).
list_models([Label|Rest]) :- writeln(Label), list_models(Rest).
