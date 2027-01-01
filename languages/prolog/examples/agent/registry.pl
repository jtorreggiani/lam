% Canonical names, effect classes and argument contracts in wire order.
% Only these facts and explicitly loaded extensions can select a handler.
:- ensure_loaded('profiles.pl').
:- ensure_loaded('extensions.pl').
:- ensure_loaded('protocol.pl').

builtin(ls, read,
    'List a directory. Default path is . and limit is 500.',
    [path,limit], []).
builtin(find, read,
    'Find files recursively by glob such as **/*.rs. Returns workspace paths. Default limit 1000.',
    [pattern,path,limit], [pattern]).
builtin(grep, read,
    'Search file or directory contents by regex or literal. Returns path and line numbers. Optional glob, context (0-20) and match limit (default 100).',
    [pattern,path,glob,ignoreCase,literal,context,limit], [pattern]).
builtin(read, read,
    'Read UTF-8 text. Optional 1-based line offset and line limit (max 2000).',
    [path,offset,limit], [path]).
builtin(write, write,
    'Create or overwrite a UTF-8 file up to 64 KiB, including missing parents. Requires approval.',
    [path,content], [path,content]).
builtin(edit, write,
    'Apply exact replacements to one file in a single save. Each oldText must match uniquely in the original. Matches cannot overlap.',
    [path,edits], [path,edits]).
builtin(move, write,
    'Move or rename a text file. path is the existing file. destination is the full new filename inside an existing directory. Requires approval and never overwrites.',
    [path,destination], [path,destination]).
builtin(recall, read,
    'Read stored user memories the prompt index points to. id returns one entry. topic returns entries mentioning it. With no arguments, lists everything.',
    [id,topic], []).
builtin(remember, memory,
    'Propose a persistent user memory. kind is fact for information about the user or rule for a standing instruction to follow. topic optionally scopes the entry to requests mentioning that word. hint is a short content-free pointer shown in the memory index, such as the question the memory answers; never restate the content in it. With id, updates that stored entry in place instead: supply any of text, topic and hint to change only those, keeping the id, kind and history; an empty topic unscopes the entry. The user must approve before anything is stored.',
    [id,kind,topic,text,hint], []).
builtin(forget, memory,
    'Propose deleting one stored user memory by id. The user must approve before it is removed. Ids are never reused.',
    [id], [id]).
builtin(bash, shell,
    'Execute a noninteractive command in the workspace, including Git operations such as git status, git diff, git add and git commit -m. The terminal prompts for approval. Returns exit status and combined output. Timeout in seconds (default 30, max 300).',
    [command,timeout], [command]).

tool(Name, Description, Keys, Required, json([type=function, function=Function])) :-
    schema(Keys, Required, Schema),
    Function = json([name=Name, description=Description, parameters=Schema]).

schema(Keys, Required, json([type=object, properties=json(Props), required=Required, additionalProperties= @(false)])) :-
    properties(Keys, Props).
properties([], []).
properties([K=Spec|Ks], [K=Spec|Ps]) :- !, properties(Ks, Ps).
properties([K|Ks], [K=Prop|Ps]) :- property_schema(K, Prop), properties(Ks, Ps).

% Nested edits share the same closed object schema as top-level calls.
property_schema(edits, json([type=array,items=Item,minItems=1,maxItems=64])) :- !,
    schema([oldText,newText], [oldText,newText], Item).
property_schema(ignoreCase, json([type=boolean])) :- !.
property_schema(literal, json([type=boolean])) :- !.
property_schema(context, json([type=integer,minimum=0,maximum=20])) :- !.
property_schema(limit, json([type=integer,minimum=1,maximum=2000])) :- !.
property_schema(offset, json([type=integer,minimum=1])) :- !.
property_schema(id, json([type=integer,minimum=1])) :- !.
property_schema(timeout, json([type=integer,minimum=1,maximum=300])) :- !.
property_schema(_, json([type=string])).

% Legacy names remain callable but are never advertised.
alias(list_directory, ls).
alias(read_file, read).
alias(write_file, write).
alias(edit_file, edit).

% Resolve access before constructing schemas. Disabled shell support still
% reserves its name, so read-only requests cannot fall through to an alias.
tool_entry(Name, Effect, builtin(Name), spec(Description, Keys, Required)) :-
    builtin(Name, Effect, Description, Keys, Required).
tool_entry(Name, external, extension(Provider), definition(Tool)) :-
    extension(Provider, Name, ready, Tool).

enabled_class(shell) :- !, shell_enabled.
enabled_class(_).

tool_definition(Name, spec(Description, Keys, Required), Tool) :-
    tool(Name, Description, Keys, Required, Tool).
tool_definition(_, definition(Tool), Tool).

resolve_tool(Profile, Name, Effect, Handler, Spec, Decision) :-
    tool_entry(Name, Effect, Handler, Spec),
    policy(Profile, Effect, Decision).

available_tool(Profile, Name, Effect, Handler, Tool) :-
    resolve_tool(Profile, Name, Effect, Handler, Spec, Decision),
    Decision \== deny, enabled_class(Effect), tool_definition(Name, Spec, Tool).

% Builtins depend only on the static access table and compiled features.
% Cache only those schemas. Provider credentials are checked each turn.
:- dynamic builtin_schemas/2.
builtin_schemas(none, []).

tools(Profile, Tools) :-
    agent_profile(Profile, Access, _, _),
    ( builtin_schemas(Access, Builtins) -> true
    ; findall(Tool, available_tool(Profile, _, _, builtin(_), Tool), Builtins),
      assertz(builtin_schemas(Access, Builtins)) ),
    ( policy(Profile, external, deny) -> Tools = Builtins
    ; extension_tools(Profile, Extra), join(Builtins, Extra, Tools) ).

tool_group(Profile, Effect, Tools) :-
    findall(Tool, available_tool(Profile, _, Effect, _, Tool), Tools).

extension_tools(Profile, Tools) :- tool_group(Profile, external, Tools).

% Validate exactly the subset of JSON Schema used by our registry. Reject
% duplicate keys, including nested edits, before any preview or approval.
validate_arguments(json(Definition), Args) :-
    field(function, Definition, json(Function)),
    field(parameters, Function, Schema), valid_value(Schema, json(Args)).

valid_value(json(Spec), Value) :-
    field(type, Spec, Type), valid_type(Type, Spec, Value).

valid_type(object, Spec, json(Fields)) :-
    field(required, Spec, Required), field(properties, Spec, json(Props)),
    required_fields(Required, Fields), valid_fields(Fields, Props, []).
valid_type(integer, Spec, N) :-
    integer(N), in_range(Spec, minimum, maximum, N).
valid_type(boolean, _, @(true)).
valid_type(boolean, _, @(false)).
valid_type(string, Spec, Value) :-
    text_field(value, [value=Value], Text),
    ( Spec = [type=string] -> true
    ; atom_length(Text, N), in_range(Spec, minLength, maxLength, N) ).
valid_type(array, Spec, Items) :-
    field(items, Spec, Item), field(maxItems, Spec, Max),
    valid_items(Items, Item, Max, 0, N), in_range(Spec, minItems, maxItems, N).

in_range(Spec, Lower, Upper, N) :-
    option(Lower, Spec, N, Min), option(Upper, Spec, N, Max), N >= Min, N =< Max.

required_fields([], _).
required_fields([K|Ks], Fields) :- field(K, Fields, _), required_fields(Ks, Fields).

valid_fields([], _, _).
valid_fields([K=V|Rest], Props, Seen) :-
    fresh_key(K, Seen), field(K, Props, Schema), valid_value(Schema, V),
    valid_fields(Rest, Props, [K|Seen]).

valid_items([], _, _, N, N).
valid_items([Value|Rest], Schema, Max, I, N) :-
    I < Max, valid_value(Schema, Value), J is I + 1,
    valid_items(Rest, Schema, Max, J, N).
