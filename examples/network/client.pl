% Start server.pl first.
main :-
    http_get('http://127.0.0.1:8080/hello', json([message=Greeting]), []),
    writeln(Greeting),
    Data = json([language=prolog, values=[1,2,3], working= @(true)]),
    http_post('http://127.0.0.1:8080/echo', Data, Data, [status_code(201)]),
    json_encode(Data, Text),
    writeln(Text).
