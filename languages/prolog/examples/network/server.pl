% Run with cargo run --features network -- languages/prolog/examples/network/server.pl --execute
route(get, '/hello', greeting).
route(post, '/echo', echo).

greeting(_, json([message='Hello from LAM!'])).
echo(request(post, '/echo', _, Value), response(201, json_value(Value))).

% Stop after the two requests made by client.pl.
main :- http_server([port(8080), announce(true), max_requests(2)]).
