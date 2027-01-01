% Only local commands can select a journal. Restore history as data and keep current permissions.
:- ensure_loaded('session_store.pl').

% Reserve command names even on invalid input. Never send them to a model.
session_command(Line, Action, Arg) :-
    atom_concat('/', _, Line),
    ( atom_concat(Name, Tail, Line), atom_concat(' ', Arg, Tail) -> true
    ; Name = Line, Arg = '' ),
    registry_member(Name, ['/save','/new','/private','/sessions','/view','/resume',
                           '/transcript','/rename','/delete','/export']), Action = Name.

session_action('/save', '', H, H) :-
    checkpoint(H), journal(Id,_,_), format('Saved ~a. Autosave on for this conversation.~n',[Id]).
session_action('/new', '', session(W,_,_), Next) :-
    fresh_journal, new_session(W,Next),
    ( save_default(on) -> writeln('New conversation. Autosave on.')
    ; writeln('New conversation. Use /save to enable autosave.') ).
session_action('/private', '', session(W,_,_), Next) :-
    clear_pending, set_journal(new,0,''), new_session(W,Next), writeln('New conversation. Saving off.').
session_action('/rename', Title, H, H) :-
    Title \== '', journal(Id,R,_), set_journal(Id,R,Title), autosave(H).
session_action('/transcript', '', H, H) :-
    journal(Id,_,_),
    ( registry_member(Id,[new,auto]) -> Saved = [] ; read_session(Id,_,_,_,Saved) ),
    pending_events(Pending), join(Saved,Pending,All), show_events(All).
session_action('/sessions', Query, H, Next) :-
    journal_list(sessions, Query, Rows), session_labels(Rows, Labels),
    ( Labels == [] -> writeln('No saved sessions found.'), Next = H
    ; terminal_select('View session (type to filter, Esc to cancel)', Labels, Pick) ->
        ( Pick == [] -> true ; sub_atom(Pick,0,16,_,Id), view_session(Id) ), Next = H
    ; list_models(Labels), Next = H ).
session_action('/view', Key, H, H) :-
    Key \== '', session_id(Key,Id), view_session(Id).
session_action('/resume', Key, H, Next) :-
    session_id(Key,Id), read_session(Id,Rev,Meta,State,Events),
    H = session(W,_,_), restore_state(State,W,Restored),
    text_field(title,Meta,Title),
    ( resume_allowed(Meta) ->
        clear_pending, set_journal(Id,Rev,Title), Next = Restored,
        format('Resumed ~a. Autosave on.~n',[Id]), check_interruption(Events)
    ; writeln('Resume cancelled.'), Next = H ).
session_action('/delete', Key, H, H) :-
    Key \== '', session_id(Key,Id), read_session(Id,Rev,_,_,_),
    format('Delete ~a?~n',[Id]),
    ( approve('Type yes to delete permanently: ', "yes") ->
        journal_delete(sessions,Id,Rev),
        ( journal(Id,_,_) -> clear_pending, set_journal(new,0,'') ; true ), writeln('Deleted saved session.')
    ; writeln('Deletion cancelled.') ).
session_action('/export', Key, H, H) :-
    Key \== '', session_id(Key,Id), read_session(Id,_,_,_,Events),
    markdown_events(Events,Text), journal_export(sessions,Id,Text,Path),
    terminal_text(Path,Safe), format('Exported ~a~n',[Safe]).

session_id('',Id) :- !, journal_list(sessions,'',[[Id,_]|_]).
session_id(Key,Id) :-
    journal_list(sessions,'',Rows),
    findall(X,(registry_member([X,_],Rows),atom_concat(Key,_,X)),[Id]).

read_session(Id,Rev,Meta,State,Events) :-
    journal_read(sessions,Id,json(Doc)), field(revision,Doc,Rev),
    field(metadata,Doc,json(Meta)), field(state,Doc,State), field(events,Doc,Events).

session_labels([], []).
session_labels([[Id,json(M)]|Rest], Labels) :-
    ( text_field(title,M,Title), text_field(updated,M,Time), text_field(model,M,Model) ->
        format(atom(Row),'~a  ~a  ~a  ~a',[Id,Time,Model,Title]),
        quoted(Row,Quoted), atom_length(Quoted,N), Len is N - 2,
        sub_atom(Quoted,1,Len,1,Label), Labels = [Label|More]
    ; Labels = More ), session_labels(Rest,More).

resume_allowed(Meta) :-
    current_directory(Dir), text_field(workspace,Meta,Old),
    selected(Choice), format(atom(Target),'~q',[Choice]), text_field(target,Meta,Previous),
    ( Old == Dir -> true
    ; quoted(Old,Safe), format('Saved workspace: ~a~n',[Safe]),
      approve('Different workspace. Type yes to continue: ', "yes") ),
    ( Choice == local -> true ; Previous == Target -> true
    ; show_model, approve('Send saved context to this provider on the next turn? Type yes: ', "yes") ).

view_session(Id) :-
    read_session(Id,_,Meta,_,Events),
    text_field(title,Meta,Title), text_field(workspace,Meta,Dir),
    text_field(model,Meta,Model), text_field(updated,Meta,Updated),
    format(atom(Header),'~a · ~a · ~a~nWorkspace: ~a',[Title,Model,Updated,Dir]),
    terminal_text(Header,Safe), writeln(Safe), show_events(Events), check_interruption(Events),
    format('Continue with /resume ~a~n',[Id]).

check_interruption(Events) :-
    ( chronological(Events,[],[json(E)|_]), field(role,E,R), registry_member(R,[user,tool])
    -> writeln('Interrupted turn. Resume uses the last checkpoint. Recheck any tool effects.')
    ; true ).

event_text(json(E),Role,Text) :-
    field(role,E,Role), registry_member(Role,[user,assistant,tool,status]), text_field(text,E,Text).

show_events([]).
show_events([E|Rest]) :-
    event_text(E,Role,Text), terminal_text(Text,Safe),
    format('~a> ~a~n',[Role,Safe]), show_events(Rest).

markdown_events([], '').
markdown_events([E|Rest],Text) :-
    event_text(E,Role,Body), markdown_events(Rest,Tail),
    format(atom(Text),'## ~a~n~n~a~n~n~a',[Role,Body,Tail]).
