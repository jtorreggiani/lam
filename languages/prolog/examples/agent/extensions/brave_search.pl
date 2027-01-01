% The provider controls the destination. Validate the query before preview and clip untrusted results.
:- multifile extension/4.
:- multifile extension_request/4.
:- multifile extension_guidance/2.

extension_guidance(web_search, 'You have public web access through Brave. For current prices, news, recent releases or other changing facts, call web_search before answering unless the user forbids searching. For latest news, include the current month and year in your query unless the user specifies a different period. The terminal asks for approval. Cite source URLs and report the time of any quote when available. Search snippets may be stale. If the evidence is insufficient, say so.').

extension(brave_search, web_search, Status, Tool) :-
    ( http_credential('BRAVE') -> Status = ready ; Status = 'set LAM_HTTP_BRAVE' ),
    tool(web_search, 'Search the public web with Brave for current facts, prices and news. Pass a search query. Returns untrusted titles, URLs and snippets. Default 5 results.',
         [query=json([type=string,minLength=1,maxLength=400]),
          count=json([type=integer,minimum=1,maximum=10])], [query], Tool).

extension_request(web_search, Args, Query, brave_search(Query, Count)) :-
    text_field(query, Args, Query), atom_length(Query, N), N > 0, N =< 400,
    option(count, Args, 5, Count), integer(Count), Count >= 1, Count =< 10.

brave_endpoint('https://api.search.brave.com/res/v1/web/search').

brave_search(Query, Count, Result) :-
    brave_endpoint(URL),
    catch(http_post(URL, json([q=string(Query),count=Count,text_decorations= @(false)]),
                    Body, [request_header('X-Subscription-Token'=credential('BRAVE')),
                           timeout(10), status_code(Status), as(atom)]),
          _, throw(brave_request_failed)),
    ( Status =:= 200 -> true ; throw(brave_http_status(Status)) ),
    ( catch(json_decode(Body, json(Fields)), _, fail),
      field(web, Fields, json(Web)), field(results, Web, Rows),
      brave_rows(Rows, Count, Items) -> json_encode(Items, Result)
    ; throw(invalid_brave_response) ).

brave_rows([], _, []) :- !.
brave_rows(_, 0, []) :- !.
brave_rows([json(Row)|Rows], N, [json([title=Title,url=URL,snippet=Snippet])|Items]) :-
    text_field(title, Row, Raw), brave_clip(Raw, 160, Title),
    text_field(url, Row, URL), atom_length(URL, Size), Size =< 2048,
    ( text_field(description, Row, Text) -> brave_clip(Text, 512, Snippet) ; Snippet = '' ),
    Next is N - 1, brave_rows(Rows, Next, Items).

brave_clip(Text, Limit, Short) :-
    ( atom_length(Text, Size), Size > Limit -> sub_atom(Text, 0, Limit, _, Short)
    ; Short = Text ).
