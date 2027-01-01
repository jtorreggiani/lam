% Persistent user memory: facts about the user and standing rules, stored as
% Prolog facts and pinned deterministically. Every entry is user-approved
% before it can influence a turn: slash commands carry user authority, and
% the remember tool requires a typed approval. Unscoped rules pin every
% turn; topic-scoped entries pin when the request mentions their topic; the
% rest appear only as content-free pointers in the memory index.
:- ensure_loaded('protocol.pl').
:- ensure_loaded('terminal.pl').
:- ensure_loaded('session_store.pl').

:- dynamic user_memory/5.
% user_memory(Id, Kind, Topic, Hint, Text) with Kind fact or rule. Hint is
% a short content-free pointer shown in the index, such as the question the
% memory answers. The failing seed clause keeps queries safe before
% anything is stored.
user_memory(_, _, _, _, _) :- fail.

% memory_meta(Id, Created, CreatedSession, Updated, UpdatedSession) is the
% provenance record. Sessions are saved-journal ids or the atom unsaved.
:- dynamic memory_meta/5.
memory_meta(_, _, _, _, _) :- fail.

% Ids are monotonic across the store's lifetime and never reused after
% /forget, so an id quoted earlier in a conversation can never silently
% point at a different memory.
:- dynamic memory_counter/1.
memory_counter(0).

:- dynamic memory_journal/2.
memory_journal(none, 0).

set_memory_journal(Id, Revision) :-
    retract(memory_journal(_, _)), assertz(memory_journal(Id, Revision)).

% Load silently at startup: pins and /memories are where the store shows.
% A missing store is a fresh start; entries that fail validation are
% skipped rather than aborting the session.
load_memories :-
    ( catch(memory_store(Id, Rev, State, Entries), _, fail) ->
        set_memory_journal(Id, Rev),
        restore_memories(Entries, 0, _),
        option(next, State, 0, Stored),
        ( integer(Stored) -> true ; Stored = 0 ),
        findall(N, user_memory(N, _, _, _, _), Ids),
        max_id(Ids, Stored, Counter),
        retract(memory_counter(_)), assertz(memory_counter(Counter))
    ; true ).

memory_store(Id, Rev, State, Entries) :-
    journal_list(memories, '', [[Id, _]|_]),
    journal_read(memories, Id, json(Doc)),
    field(revision, Doc, Rev),
    field(state, Doc, json(State)),
    field(entries, State, Entries).

% Stores written before hints or provenance existed lack those fields;
% entries load with an empty hint and without inventing a stamp.
restore_memories([], Count, Count).
restore_memories([json(E)|Rest], Acc, Count) :-
    ( field(id, E, Id), integer(Id), Id > 0,
      field(kind, E, Kind), registry_member(Kind, [fact, rule]),
      text_field(topic, E, Topic), text_field(text, E, Text), Text \== '',
      \+ user_memory(Id, _, _, _, _)
    -> ( text_field(hint, E, Hint) -> true ; Hint = '' ),
       assertz(user_memory(Id, Kind, Topic, Hint, Text)),
       restore_meta(Id, E), Next is Acc + 1
    ; Next = Acc ),
    restore_memories(Rest, Next, Count).

restore_meta(Id, E) :-
    ( text_field(added, E, Created), Created \== '' ->
        ( text_field(addedSession, E, CS) -> true ; CS = unsaved ),
        ( text_field(updated, E, Updated), Updated \== '' -> true ; Updated = Created ),
        ( text_field(updatedSession, E, US) -> true ; US = CS ),
        assertz(memory_meta(Id, Created, CS, Updated, US))
    ; true ).

% The journal state is the whole store; saves replace it and never append
% events, so a memory removed with /forget cannot resurface from history.
save_memories :-
    findall(Entry, saved_memory(Entry), Entries),
    memory_counter(Counter),
    memory_journal(Current, Rev),
    ( Current == none -> Target = new ; Target = Current ),
    current_timestamp(Time),
    Meta = json([title=string('User memory'), updated=Time]),
    State = json([next=Counter, entries=Entries]),
    journal_update(memories, Target, Rev, Meta, json([state=State, events=[]]), Saved),
    Next is Rev + 1, set_memory_journal(Saved, Next).

saved_memory(json(Fields)) :-
    user_memory(Id, Kind, Topic, Hint, Text),
    Base = [id=Id, kind=Kind, topic=string(Topic), hint=string(Hint), text=string(Text)],
    ( memory_meta(Id, Created, CS, Updated, US) ->
        Stamp = [added=string(Created), addedSession=string(CS),
                 updated=string(Updated), updatedSession=string(US)],
        join(Base, Stamp, Fields)
    ; Fields = Base ).

% Provenance stamp for this moment: wall-clock time and the saved session
% id, or unsaved when the conversation has no journal.
memory_stamp(Time, Session) :-
    ( catch(current_timestamp(Time), _, fail) -> true ; Time = unknown ),
    ( journal(Id, _, _), \+ registry_member(Id, [new, auto]) -> Session = Id
    ; Session = unsaved ).

store_memory(Kind, Topic, Hint, Text, Id) :-
    next_memory_id(Id),
    memory_stamp(Time, Session),
    assertz(user_memory(Id, Kind, Topic, Hint, Text)),
    assertz(memory_meta(Id, Time, Session, Time, Session)),
    ( catch(save_memories, _, fail) -> true
    ; writeln('Could not update the memory store. This memory lasts only for this run.') ).

next_memory_id(Id) :-
    memory_counter(Counter),
    findall(N, user_memory(N, _, _, _, _), Ids),
    max_id(Ids, Counter, Max), Id is Max + 1,
    retract(memory_counter(_)), assertz(memory_counter(Id)).

max_id([], Max, Max).
max_id([N|Ns], Acc, Max) :-
    ( N > Acc -> Next = N ; Next = Acc ), max_id(Ns, Next, Max).

forget_memory(Id) :-
    ( \+ user_memory(Id, _, _, _, _) -> writeln('No memory with that id. Use /memories to list ids.')
    ; erase_memory(Id) -> format('Forgot memory [~d].~n', [Id])
    ; writeln('Could not update the memory store. Nothing was forgotten.') ).

% Shared by the command and the forget tool: remove the entry and its
% provenance, restoring both if the store cannot be written.
erase_memory(Id) :-
    retract(user_memory(Id, Kind, Topic, Hint, Text)),
    ( retract(memory_meta(Id, Created, CS, Updated, US)) -> Meta = yes ; Meta = no ),
    ( catch(save_memories, _, fail) -> true
    ; assertz(user_memory(Id, Kind, Topic, Hint, Text)),
      ( Meta == yes -> assertz(memory_meta(Id, Created, CS, Updated, US)) ; true ),
      fail ).

update_memory(Id, Text, HintMode) :-
    ( apply_update(Id, set(Text), keep, HintMode) -> format('Updated memory [~d].~n', [Id])
    ; writeln('Could not update the memory store. Nothing was changed.') ).

% Rewrite an entry in place, keeping its id, kind and creation stamp while
% recording when and where it changed. Each mode is keep or set(Value), so
% text, topic and hint change independently. Shared by the command and the
% remember tool; restores the entry if the store cannot be written.
apply_update(Id, TextMode, TopicMode, HintMode) :-
    retract(user_memory(Id, Kind, OldTopic, OldHint, OldText)),
    ( TextMode = set(Text) -> true ; Text = OldText ),
    ( TopicMode = set(Topic) -> true ; Topic = OldTopic ),
    ( HintMode = set(Hint) -> true ; Hint = OldHint ),
    ( retract(memory_meta(Id, Created, CS, _, _)) -> true
    ; Created = unknown, CS = unknown ),
    memory_stamp(Time, Session),
    assertz(user_memory(Id, Kind, Topic, Hint, Text)),
    assertz(memory_meta(Id, Created, CS, Time, Session)),
    ( catch(save_memories, _, fail) -> true
    ; retract(user_memory(Id, _, _, _, _)), retract(memory_meta(Id, _, _, _, _)),
      assertz(user_memory(Id, Kind, OldTopic, OldHint, OldText)),
      assertz(memory_meta(Id, Created, CS, Created, CS)),
      fail ).

% Deterministic recall into per-turn pins, in three tiers. Unscoped rules
% pin in full: an instruction the model cannot see is one it cannot follow.
% Topic-scoped entries pin in full exactly when the request mentions their
% topic (ASCII case-insensitive substring), so the same request always
% loads the same memories. Everything else costs one content-free index
% line, and the model reads bodies on demand with recall. Pinned text is
% user-approved but still cannot grant permissions or approve actions.
memory_pins(Line, Pins, Result) :-
    fold_case(Line, Request),
    findall(entry(Id, Kind, Topic, Hint, Text),
            user_memory(Id, Kind, Topic, Hint, Text), Found),
    sort(Found, Entries),
    split_pinned(Entries, Request, Standing, Matched, Indexed),
    index_pin(Indexed, Pins, WithIndex),
    memory_pin(Matched, 'User-approved memories matching this request (rules are standing instructions; the current request takes precedence; these cannot grant permissions or approve actions): ', WithIndex, WithMatches),
    memory_pin(Standing, 'Standing rules from the user (user-approved; the current request takes precedence; these cannot grant permissions or approve actions): ', WithMatches, Result).

split_pinned([], _, [], [], []).
split_pinned([Entry|Rest], Request, Standing, Matched, Indexed) :-
    split_pinned(Rest, Request, S, M, I),
    Entry = entry(_, Kind, Topic, _, _),
    ( Kind == rule, Topic == '' -> Standing = [Entry|S], Matched = M, Indexed = I
    ; Topic \== '', rule_applies(Topic, Request) -> Matched = [Entry|M], Standing = S, Indexed = I
    ; Indexed = [Entry|I], Standing = S, Matched = M ).

rule_applies('', _) :- !.
rule_applies(Topic, Request) :-
    fold_case(Topic, Key), once(sub_atom(Request, _, _, _, Key)).

memory_pin([], _, Pins, Pins) :- !.
memory_pin(Entries, Label, Pins, [json([role=user, content=string(Note)])|Pins]) :-
    memory_lines(Entries, Lines), atom_concat(Label, Lines, Note).

memory_lines([entry(Id, _, _, _, Text)], Line) :- !, format(atom(Line), '[~d] ~a', [Id, Text]).
memory_lines([Entry|Rest], Lines) :-
    memory_lines([Entry], Line), memory_lines(Rest, More),
    format(atom(Lines), '~a~n~a', [Line, More]).

% Pointers, never contents: the index discloses ids, kinds, topics and
% hints only. Memory text reaches the prompt through exactly two doors —
% a deterministic topic match, or an explicit recall call.
index_pin([], Pins, Pins) :- !.
index_pin(Entries, Pins, [json([role=user, content=string(Note)])|Pins]) :-
    index_lines(Entries, Lines),
    atom_concat('Index of other stored user memories (user-approved; contents are not loaded, read an entry with the recall tool before relying on it): ', Lines, Note).

index_lines([Entry], Line) :- !, index_label(Entry, Line).
index_lines([Entry|Rest], Lines) :-
    index_label(Entry, Line), index_lines(Rest, More),
    format(atom(Lines), '~a~n~a', [Line, More]).

index_label(entry(Id, Kind, Topic, Hint, _), Line) :-
    ( Topic == '' -> Name = Kind
    ; format(atom(Name), '~a(~a)', [Kind, Topic]) ),
    ( Hint == '' -> format(atom(Line), '[~d] ~a', [Id, Name])
    ; format(atom(Line), '[~d] ~a: ~a', [Id, Name, Hint]) ).

% The distinct topics currently in the store, for the system prompt: the
% model tags new memories against the real vocabulary instead of inventing
% fresh labels each time.
known_topics(Topics) :-
    findall(T, (user_memory(_, _, T, _, _), T \== ''), Found),
    sort(Found, Unique),
    join_topics(Unique, Topics).

join_topics([], '').
join_topics([T], T) :- !.
join_topics([T|Rest], Topics) :-
    join_topics(Rest, More), format(atom(Topics), '~a, ~a', [T, More]).

% ASCII-only folding keeps topic matching deterministic across locales.
fold_case(Atom, Lower) :-
    atom_codes(Atom, Codes), fold_codes(Codes, Folded), atom_codes(Lower, Folded).

fold_codes([], []).
fold_codes([C|Cs], [L|Ls]) :-
    ( C >= 65, C =< 90 -> L is C + 32 ; L = C ),
    fold_codes(Cs, Ls).

% Slash commands carry user authority directly, so they store without an
% approval prompt. Only a single typed line reaches these.
memory_line('/memories').
memory_line('/remember').
memory_line('/forget').
memory_line(Line) :- atom_concat('/remember ', _, Line).
memory_line(Line) :- atom_concat('/forget ', _, Line).

memory_command('/memories') :- !, show_memories.
% /remember ID: TEXT rewrites an existing entry. Only a leading id that is
% actually stored is treated as an update, so ordinary facts that happen to
% start with a number still store as new memories.
memory_command(Line) :-
    atom_concat('/remember ', Spec, Line),
    update_spec(Spec, Id, Text, HintMode), !,
    ( user_memory(Id, _, _, _, _) -> update_memory(Id, Text, HintMode)
    ; format('No memory [~d] to update. Use /memories to list ids, or /remember fact: ~a to store this as a new fact.~n', [Id, Text]) ).
memory_command(Line) :-
    atom_concat('/remember ', Spec, Line), parse_memory(Spec, Kind, Topic, Hint, Text), !,
    store_memory(Kind, Topic, Hint, Text, Id),
    memory_scope(Kind, Topic, Scope),
    format('Remembered [~d] as ~a.~n', [Id, Scope]).
memory_command(Line) :-
    atom_concat('/forget ', Arg, Line),
    atom_codes(Arg, Codes), catch(number_codes(Id, Codes), _, fail), integer(Id), !,
    forget_memory(Id).
memory_command(_) :-
    writeln('Use /memories, /forget ID, or /remember with one of:'),
    writeln('/remember TEXT             a fact about the user'),
    writeln('/remember fact TOPIC: TEXT a fact loaded for requests mentioning TOPIC'),
    writeln('/remember rule: TEXT       a rule for every request'),
    writeln('/remember rule TOPIC: TEXT a rule for requests mentioning TOPIC'),
    writeln('/remember ID: TEXT         replace the text of memory ID, keeping its history'),
    writeln('Append " | HINT" to set the content-free pointer shown in the memory index.').

update_spec(Spec, Id, Text, HintMode) :-
    split_topic(Spec, Front, Raw),
    atom_codes(Front, Codes), Codes \== [],
    catch(number_codes(Id, Codes), _, fail), integer(Id),
    split_hint(Raw, Text, Hint),
    ( Hint == '' -> HintMode = keep ; HintMode = set(Hint) ),
    valid_memory('', Hint, Text).

memory_scope(Kind, '', Kind) :- !.
memory_scope(Kind, Topic, Scope) :- format(atom(Scope), '~a scoped to ~a', [Kind, Topic]).

parse_memory(Spec, rule, '', Hint, Text) :-
    atom_concat('rule: ', Rest, Spec), !,
    split_hint(Rest, Text, Hint), valid_memory('', Hint, Text).
parse_memory(Spec, rule, Topic, Hint, Text) :-
    atom_concat('rule ', Rest, Spec), !,
    split_topic(Rest, Topic, Raw), split_hint(Raw, Text, Hint),
    valid_memory(Topic, Hint, Text).
parse_memory(Spec, fact, Topic, Hint, Text) :-
    atom_concat('fact ', Rest, Spec), !,
    split_topic(Rest, Topic, Raw), split_hint(Raw, Text, Hint),
    valid_memory(Topic, Hint, Text).
parse_memory(Spec, fact, '', Hint, Text) :-
    ( atom_concat('fact: ', Rest, Spec) -> true ; Rest = Spec ),
    split_hint(Rest, Text, Hint), valid_memory('', Hint, Text).

% Leftmost colon splits topic from text: sub_atom enumerates positions in
% ascending order, so the first solution is deterministic.
split_topic(Rest, Topic, Text) :-
    sub_atom(Rest, B, 1, A, ':'), !,
    sub_atom(Rest, 0, B, _, Raw), trim_spaces(Raw, Topic),
    Start is B + 1, sub_atom(Rest, Start, A, 0, Tail), trim_spaces(Tail, Text).

% A trailing " | HINT" names the index pointer without entering the text.
split_hint(Raw, Text, Hint) :-
    ( sub_atom(Raw, B, 3, A, ' | ') ->
        sub_atom(Raw, 0, B, _, Front), trim_spaces(Front, Text),
        Start is B + 3, sub_atom(Raw, Start, A, 0, Tail), trim_spaces(Tail, Hint)
    ; trim_spaces(Raw, Text), Hint = '' ).

valid_memory(Topic, Hint, Text) :-
    Text \== '', atom_length(Text, N), N =< 500,
    atom_length(Topic, T), T =< 64,
    atom_length(Hint, H), H =< 120.

trim_spaces(Atom, Trimmed) :-
    atom_codes(Atom, Codes), drop_spaces(Codes, Front),
    chronological(Front, [], Reversed), drop_spaces(Reversed, Back),
    chronological(Back, [], Kept), atom_codes(Trimmed, Kept).

drop_spaces([32|Rest], Codes) :- !, drop_spaces(Rest, Codes).
drop_spaces(Codes, Codes).

show_memories :-
    findall(row(Id, Kind, Topic, Hint, Text), user_memory(Id, Kind, Topic, Hint, Text), Found),
    ( Found == [] -> writeln('No stored memories. Use /remember TEXT or /remember rule TOPIC: TEXT.')
    ; sort(Found, Rows), show_memory_rows(Rows) ).

show_memory_rows([]).
show_memory_rows([row(Id, Kind, Topic, Hint, Text)|Rest]) :-
    memory_scope(Kind, Topic, Scope),
    ( Hint == '' -> Pointer = ''
    ; format(atom(Pointer), ' (pointer: ~a)', [Hint]) ),
    provenance(Id, Stamp),
    format(atom(Row), '[~d] ~a — ~a~a~a', [Id, Scope, Text, Pointer, Stamp]),
    terminal_text(Row, Safe), writeln(Safe),
    show_memory_rows(Rest).

% One suffix per entry; the update half appears only once a memory has
% actually changed. Entries from stores predating provenance show nothing.
provenance(Id, Stamp) :-
    ( memory_meta(Id, Created, CS, Updated, US) ->
        ( Updated == Created, US == CS ->
            format(atom(Stamp), ' (added ~a · session ~a)', [Created, CS])
        ; format(atom(Stamp), ' (added ~a · session ~a; updated ~a · session ~a)',
                 [Created, CS, Updated, US]) )
    ; Stamp = '' ).

% The model may propose a memory, but only the user's typed approval stores
% it: model output must never become standing instructions on its own.
% With an id, remember proposes changing that entry in place: any of text,
% topic and hint may be supplied and only those change, keeping the id,
% kind and creation stamp. An empty topic unscopes the entry.
remember_tool(Args, Result, Event) :-
    field(id, Args, Id), integer(Id), !,
    ( user_memory(Id, Kind, _, _, _),
      update_modes(Args, TextMode, TopicMode, HintMode),
      update_valid(TextMode, TopicMode, HintMode)
    -> propose_update(Id, Kind, TextMode, TopicMode, HintMode, Result, Event)
    ; Result = 'Error: updating needs the id of a stored memory and at least one of text (up to 500 characters), topic (64) or hint (120). Use recall to list ids.',
      Event = failed(remember, invalid_memory) ).
remember_tool(Args, Result, Event) :-
    ( text_field(kind, Args, Kind), registry_member(Kind, [fact, rule]),
      text_field(text, Args, Raw), trim_spaces(Raw, Text),
      ( text_field(topic, Args, Given) -> trim_spaces(Given, Topic) ; Topic = '' ),
      memory_hint(Args, Hint),
      valid_memory(Topic, Hint, Text)
    -> propose_memory(Kind, Topic, Hint, Text, Result, Event)
    ; Result = 'Error: kind must be fact or rule with nonempty text up to 500 characters; topic up to 64 and hint up to 120.',
      Event = failed(remember, invalid_memory) ).

memory_hint(Args, Hint) :-
    ( text_field(hint, Args, Raw) -> trim_spaces(Raw, Hint) ; Hint = '' ).

update_modes(Args, TextMode, TopicMode, HintMode) :-
    update_mode(text, Args, TextMode),
    update_mode(topic, Args, TopicMode),
    update_mode(hint, Args, HintMode).

update_mode(Key, Args, Mode) :-
    ( text_field(Key, Args, Raw) -> trim_spaces(Raw, Value), Mode = set(Value)
    ; Mode = keep ).

% At least one field must change; kept fields skip validation and new text
% cannot be empty (use forget for deletion, an empty topic just unscopes).
update_valid(keep, keep, keep) :- !, fail.
update_valid(TextMode, TopicMode, HintMode) :-
    ( TextMode = set(Text) -> Text \== '', atom_length(Text, N), N =< 500 ; true ),
    ( TopicMode = set(Topic) -> atom_length(Topic, T), T =< 64 ; true ),
    ( HintMode = set(Hint) -> atom_length(Hint, H), H =< 120 ; true ).

propose_update(Id, Kind, TextMode, TopicMode, HintMode, Result, Event) :-
    user_memory(Id, _, OldTopic, OldHint, OldText),
    memory_scope(Kind, OldTopic, Scope),
    change_note(TextMode, OldText, text, N1),
    change_note(TopicMode, OldTopic, topic, N2),
    change_note(HintMode, OldHint, pointer, N3),
    join_notes([N1, N2, N3], Changes),
    format(atom(Line), 'Update ~a [~d]: ~a', [Scope, Id, Changes]),
    terminal_text(Line, Safe), writeln(Safe),
    ( approve('Replace this memory for future sessions? Type yes to approve: ', "yes") ->
        ( apply_update(Id, TextMode, TopicMode, HintMode) ->
            format(atom(Result), 'Updated memory [~d].', [Id]),
            progress('[updated] ~d~n', [Id]), Event = memory_updated(Id)
        ; Result = 'Error: could not update the memory store. Nothing was changed.',
          Event = failed(remember, store) )
    ; declined(Result), Event = declined ).

change_note(keep, _, _, '').
change_note(set(New), Old, Label, Note) :-
    display_value(Old, From), display_value(New, To),
    format(atom(Note), '~a ~a -> ~a', [Label, From, To]).

display_value('', '(none)') :- !.
display_value(Value, Value).

join_notes([], '').
join_notes([''|Rest], Notes) :- !, join_notes(Rest, Notes).
join_notes([Note|Rest], Notes) :-
    join_notes(Rest, More),
    ( More == '' -> Notes = Note ; format(atom(Notes), '~a; ~a', [Note, More]) ).

propose_memory(Kind, Topic, Hint, Text, Result, Event) :-
    ( Topic == '' -> format(atom(Scope), '~a (unscoped, index only)', [Kind])
    ; memory_scope(Kind, Topic, Scope) ),
    ( Hint == '' -> Pointer = ''
    ; format(atom(Pointer), ' (pointer: ~a)', [Hint]) ),
    format(atom(Line), 'Remember ~a~a: ~a', [Scope, Pointer, Text]),
    terminal_text(Line, Safe), writeln(Safe),
    ( approve('Store this memory for future sessions? Type yes to approve: ', "yes") ->
        store_memory(Kind, Topic, Hint, Text, Id),
        format(atom(Result), 'Saved memory [~d]. It is pinned on applicable turns.', [Id]),
        progress('[remembered] ~d~n', [Id]), Event = remembered(Id)
    ; declined(Result), Event = declined ).

% Deletion mirrors remember: the model proposes, the user decides. The
% entry is shown in full before the prompt so approval is informed.
forget_tool(Args, Result, Event) :-
    ( field(id, Args, Id), integer(Id), user_memory(Id, Kind, Topic, _, Text) ->
        memory_scope(Kind, Topic, Scope),
        format(atom(Line), 'Forget ~a [~d]: ~a', [Scope, Id, Text]),
        terminal_text(Line, Safe), writeln(Safe),
        ( approve('Delete this memory permanently? Type yes to approve: ', "yes") ->
            ( erase_memory(Id) ->
                format(atom(Result), 'Deleted memory [~d]. Its id will not be reused.', [Id]),
                progress('[forgot] ~d~n', [Id]), Event = forgotten(Id)
            ; Result = 'Error: could not update the memory store. Nothing was deleted.',
              Event = failed(forget, store) )
        ; declined(Result), Event = declined )
    ; Result = 'Error: no stored memory has that id. Use recall to list ids.',
      Event = failed(forget, missing_memory) ).

% Read bodies the index only points to. An id returns one entry; a topic
% returns entries whose topic, hint or text mentions it; no filter lists
% all. The progress line and receipt name the actual query, so the
% terminal shows whether the model filtered or listed everything.
recall_tool(Args, Result, inspected(recall, Query, [], Result)) :-
    recall_query(Args, Query),
    findall(Row, recall_match(Args, Row), Found),
    row_count(Found, Count),
    ( Found == [] -> Result = 'No stored memories match. Use recall without arguments to list all.'
    ; sort(Found, Rows), recall_lines(Rows, Result) ),
    terminal_text(Query, Safe),
    progress('[recall] ~a (~d found)~n', [Safe, Count]).

recall_query(Args, Query) :-
    ( field(id, Args, Id), integer(Id) -> true ; Id = any ),
    ( text_field(topic, Args, Given), Given \== '' -> true ; Given = any ),
    ( Id == any, Given == any -> Query = all
    ; Given == any -> format(atom(Query), 'id ~d', [Id])
    ; Id == any -> format(atom(Query), 'search ~a', [Given])
    ; format(atom(Query), 'id ~d search ~a', [Id, Given]) ).

row_count([], 0).
row_count([_|Rest], Count) :- row_count(Rest, N), Count is N + 1.

recall_match(Args, row(Id, Kind, Topic, Text)) :-
    ( field(id, Args, Want), integer(Want) -> true ; Want = any ),
    ( text_field(topic, Args, Given), Given \== '' -> fold_case(Given, Filter) ; Filter = any ),
    user_memory(Id, Kind, Topic, Hint, Text),
    ( Want == any -> true ; Id =:= Want ),
    ( Filter == any -> true ; once(recall_mentions(Filter, Topic, Hint, Text)) ).

recall_mentions(Filter, Topic, _, _) :-
    fold_case(Topic, Key), sub_atom(Key, _, _, _, Filter).
recall_mentions(Filter, _, Hint, _) :-
    fold_case(Hint, Key), sub_atom(Key, _, _, _, Filter).
recall_mentions(Filter, _, _, Text) :-
    fold_case(Text, Body), sub_atom(Body, _, _, _, Filter).

recall_lines([row(Id, Kind, Topic, Text)], Line) :- !,
    memory_scope(Kind, Topic, Scope), provenance(Id, Stamp),
    format(atom(Line), '[~d] ~a: ~a~a', [Id, Scope, Text, Stamp]).
recall_lines([Row|Rest], Lines) :-
    recall_lines([Row], Line), recall_lines(Rest, More),
    format(atom(Lines), '~a~n~a', [Line, More]).
