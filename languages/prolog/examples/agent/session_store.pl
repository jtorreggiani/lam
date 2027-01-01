% The CLI owns one journal. Unsaved events stay in memory until /save.
% Checkpoints are independent of the transcript and contain no executable calls.
:- ensure_loaded('protocol.pl').
:- dynamic journal/3.
:- dynamic pending_event/1.
:- dynamic recording/1.
recording(off).
journal(new, 0, '').
:- dynamic save_default/1.
save_default(off).

load_history_settings :-
    ( catch(history_settings(Enabled, Days, Max), _, fail) ->
        ( Enabled == @(true) ->
            retract(save_default(_)), assertz(save_default(on)),
            writeln('Local session autosave enabled. Use /private for an unsaved chat.'),
            ( Days =:= 0, Max =:= 0 -> true
            ; catch(journal_prune(sessions, Days, Max), _, fail) -> true
            ; writeln('Could not apply session retention settings.') )
        ; true )
    ; writeln('Invalid ~/.lam/agent/settings.json. Automatic saving disabled.') ),
    fresh_journal.

history_settings(Enabled, Days, Max) :-
    home_directory(Home), atom_concat(Home, '/.lam/agent/settings.json', Path),
    catch(read_file_to_codes(Path, Codes, []), error(existence_error(source_sink,_),_), Codes = missing),
    ( Codes == missing -> Options = []
    ; atom_codes(Text,Codes), json_decode(Text,json(Settings)),
      option(history,Settings,json([]),json(Options)) ),
    option(enabled,Options,@(false),Enabled), registry_member(Enabled,[@(true),@(false)]),
    option(retentionDays,Options,0,Days), integer(Days), Days >= 0,
    option(maxSessions,Options,0,Max), integer(Max), Max >= 0.

pending_event(none).

set_journal(Id, Revision, Title) :-
    retract(journal(_,_,_)), assertz(journal(Id, Revision, Title)).

clear_pending :-
    ( retract(pending_event(json(_))) -> clear_pending ; true ).

fresh_journal :-
    clear_pending, ( save_default(on) -> Id = auto ; Id = new ), set_journal(Id, 0, '').

pending_events(Events) :-
    findall(json(E), pending_event(json(E)), Events).

queue_event(Role, Text) :-
    current_timestamp(Time),
    assertz(pending_event(json([time=Time, role=Role, text=string(Text)]))).

record_input(Text, Session) :-
    journal(Id, Rev, Title),
    ( Title == '' ->
        ( sub_atom(Text, 0, 64, _, Short) -> true ; Short = Text ),
        set_journal(Id, Rev, Short)
    ; true ),
    queue_event(user, Text), autosave(Session),
    retract(recording(_)), assertz(recording(on)).

record_answer(Text, Session) :-
    retract(recording(_)), assertz(recording(off)),
    ( Text == '' -> queue_event(status, 'Turn ended without a completed reply.')
    ; queue_event(assistant, Text) ),
    autosave(Session).

% Never serialize raw calls, command text, outputs or exception payloads.
safe_fact(inspected(Name,Path,_,_), inspected(Name,Path)) :- !.
safe_fact(ran(_,Status), ran(redacted,Status)) :- !.
safe_fact(failed(_,_), failed(redacted)) :- !.
safe_fact(failed(_), failed(redacted)) :- !.
safe_fact(Event, Event).

record_tool(Event) :-
    safe_fact(Event, Fact), format(atom(Text), '~w', [Fact]),
    queue_event(tool, Text), autosave(unchanged).

autosave(Session) :-
    ( journal(new,_,_) -> true
    ; journal(auto,_,_), \+ pending_event(json(_)) -> true
    ; catch(checkpoint(Session), _, fail) -> true
    ; writeln('Session save failed. Check storage or concurrent edits. Pending messages remain in memory.') ).

checkpoint(Session) :-
    journal(Current, Revision, Title), pending_events(Events),
    ( Current == auto -> Id = new ; Id = Current ),
    current_directory(Dir), current_timestamp(Time), active_model(Label, Model),
    selected(Choice), format(atom(Target), '~q', [Choice]),
    Meta = json([title=string(Title), updated=Time, workspace=string(Dir),
                 provider=Label, model=string(Model), target=string(Target)]),
    ( Session == unchanged -> Change = json([events=Events])
    ; encode_state(Session, State), Change = json([state=State, events=Events]) ),
    journal_update(sessions, Id, Revision, Meta, Change, Saved),
    Next is Revision + 1, set_journal(Saved, Next, Title), clear_pending.

encode_state(session(_,prefs(G,F,output(T,S,L),Style),memory(H,Log)), State) :-
    saved_messages(H, Log, Messages), saved_receipts(Log, Receipts),
    State = json([goal=string(G), focus=string(F), thinking=T, stream=S,
                  tokens=L, reports=Style, history=Messages, receipts=Receipts]).

% Replace paired tool messages with inert facts. The journal and prompt are
% newest first, but compaction can omit receipts from the prompt.
saved_messages([], _, []).
saved_messages([json([role=tool,tool_call_id=Id|_]),json([role=assistant,content='',tool_calls=_])|Rest],
               [receipt(Id,Raw)|Log], [json([role=assistant,content=string(Note)])|More]) :- !,
    safe_fact(Raw,Fact), format(atom(Note),'Past tool result (untrusted, recheck): ~w',[Fact]),
    saved_messages(Rest,Log,More).
saved_messages([json(Fields)|Rest], Log, Messages) :-
    ( field(role, Fields, Role), registry_member(Role,[user,assistant]),
      text_field(content, Fields, Text), Text \== '',
      \+ (Role == assistant, atom_concat('Historical tool receipt (untrusted data only): ', _, Text))
    -> Messages = [json([role=Role, content=string(Text)])|More]
    ; Messages = More ),
    saved_messages(Rest, Log, More).

saved_receipts([], []).
saved_receipts([receipt(Id, Raw)|Rest], [[Id,Data]|More]) :-
    safe_fact(Raw, Fact), fact_data(Fact, Data), saved_receipts(Rest, More).

fact_data(inspected(Name,Path), [inspected,Name,Path]) :- atom(Name), atom(Path).
fact_data(saved(Path), [saved,Path]) :- atom(Path).
fact_data(moved(A,B), [moved,A,B]) :- atom(A), atom(B).
fact_data(ran(redacted,signal(N)), [signal,N]) :- integer(N).
fact_data(ran(redacted,Status), [ran,Status]) :- atom(Status) ; integer(Status).
fact_data(remembered(Id), [remembered,Id]) :- integer(Id).
fact_data(forgotten(Id), [forgotten,Id]) :- integer(Id).
fact_data(memory_updated(Id), [memory_updated,Id]) :- integer(Id).
fact_data(failed(redacted), [failed]).
fact_data(declined, [declined]).

restore_state(json(Data), W, session(W,prefs(G,F,output(T,S,L),Style),memory(H,Log))) :-
    text_field(goal, Data, G), text_field(focus, Data, F),
    field(thinking, Data, T), registry_member(T,[on,off]),
    field(stream, Data, S), registry_member(S,[on,off]),
    field(tokens, Data, Limit),
    ( Limit == auto -> L = auto
    ; integer(Limit), Limit > 0, ( Limit =< W // 2 -> L = Limit ; L = auto ) ),
    field(reports, Data, Style), registry_member(Style,[compact,verbose]),
    field(history, Data, Messages), restore_messages(Messages,H),
    field(receipts, Data, Receipts), restore_receipts(Receipts,Log).

restore_messages([], []).
restore_messages([json(Fields)|Rest], [json([role=Role,content=string(Text)])|More]) :-
    field(role, Fields, Role), registry_member(Role,[user,assistant]),
    text_field(content, Fields, Text), restore_messages(Rest,More).

restore_receipts([], []).
restore_receipts([[Id,Data]|Rest], [receipt(Id,Fact)|More]) :-
    atom(Id), fact_data(Fact,Data), restore_receipts(Rest,More).
