# Prolog networking and JSON

Build with `cargo build --features network` for sockets, HTTP and JSON.
Use `--features json` for JSON alone. Default builds enable neither feature.
The executable that runs a serialized program needs the same capabilities as
the one that compiled it. Network-enabled programs can open sockets and
make outbound requests. Only run trusted programs with this feature.

The [LAM Agent guide](../languages/prolog/examples/agent/README.md) covers the local Qwen CLI,
its tools and approval settings.

## Local demo

Run these commands in two terminals in the repository root. Wait for
`listening(8080).` before starting the second command.

```sh
cargo run --features network -- languages/prolog/examples/network/server.pl --execute
```

```sh
cargo run --features network -- languages/prolog/examples/network/client.pl --execute
```

The [server](../languages/prolog/examples/network/server.pl) takes two connections and exits.
The [client](../languages/prolog/examples/network/client.pl) checks the status and unifies the
echoed JSON with the original value. It prints

```text
Hello from LAM!
{"language":"prolog","values":[1,2,3],"working":true}
```

## JSON

Use `json_encode(Term, Atom)`, `json_decode(Atom, Term)` or
`atom_json_term(Atom, Term)`. The last predicate encodes when Atom is
unbound and decodes otherwise. JSON text is an atom, including when it
contains quotes or newlines.

| JSON | Prolog |
| --- | --- |
| Object | `json([name=ada,age=36])` |
| Empty object | `json([])` |
| Array | `[1,2,3]` |
| String | An atom, with `string('[]')` for the literal string `[]` |
| Boolean | `@(true)` or `@(false)` |
| Null | `@(null)` |
| Number | A LAM integer or finite float |

Object members keep their input order, so order matters for unification.
Encoding rejects duplicate keys. On decoding repeated keys, the final
value wins. Nesting is limited to 64 levels. Use strings for large
identifiers or decimals that must remain exact. Invalid JSON raises
`error(json_error(Reason), _)`.

## HTTP client

```prolog
fetch(URL, Data) :-
    http_get(URL, Data, [as(json), timeout(5), status_code(200)]).

publish(URL, Reply) :-
    http_post(URL, json([name=ada]), Reply, [status_code(201)]).
```

Both predicates accept HTTP and HTTPS URLs. The client uses ureq with
rustls and WebPKI roots. Redirects are returned to the caller. Environment
proxy settings are disabled. Both buffered and streaming reads have a
1 MiB body limit. With `as(stream)`, the caller owns a read-only UTF-8
stream and can start reading as soon as the headers arrive. Use
`setup_call_cleanup/3` to release it, including on exceptions or early exit.

```prolog
first_line(URL, Line) :-
    setup_call_cleanup(
        http_get(URL, Input, [as(stream), timeout(10)]),
        read_line_to_string(Input, Line),
        close(Input)).
```

| Option | Behavior |
| --- | --- |
| `as(auto)` | Default. Decode nonempty application/json and +json bodies. Return other bodies as UTF-8 atoms. |
| `as(json)` | Require a JSON value. |
| `as(atom)` | Return UTF-8 text. |
| `as(codes)` | Return raw response bytes. |
| `as(stream)` | Return a non-seekable text input stream. The timeout covers the request and body reads. |
| `media_type(Type)` | Unify with the lowercase response media type without parameters, or the empty atom when absent. |
| `timeout(Seconds)` | Positive integer. Defaults to 10 seconds. |
| `status_code(Code)` | Unify with the HTTP status. Without this option a non-2xx response raises `error(http_status(Code), _)`. |
| `request_header(Name=Value)` | Add an atom-valued header. The transport reserves framing and connection headers. |

Use `http_credential('NAME')` to test for a nonempty `LAM_HTTP_NAME`
environment variable. Names accept ASCII letters, digits and underscores.
`request_header('X-Token'=credential('NAME'))` sends its value without
binding it to a Prolog variable. Use
`request_header('Authorization'=bearer('NAME'))` to add the `Bearer `
prefix. A missing credential fails before I/O.
Only run trusted programs with credentials set. Code can send them to
any endpoint. `shell_capture/4` excludes `LAM_HTTP_*` from the child
environment.

POST bodies and server replies use the same encoding. An atom or
`text(Atom)` sends text. Objects and nonempty lists send JSON.
`json_value(Value)` explicitly sends any JSON value including the empty
array or a string. Transport errors raise `error(network_error(Reason), _)`.
I/O effects persist on failure and retry.

## HTTP server

```prolog
route(get, '/hello', hello).
route(post, '/echo', echo).

hello(_, json([message='Hello from LAM!'])).
echo(request(post, '/echo', _, Value), response(201, json_value(Value))).

main :- http_server([port(8080), announce(true)]).
```

The server binds IPv4 loopback only. It serves plain HTTP/1 sequentially,
one request per connection. It blocks until stopped. The optional
`max_requests(N)` counts accepted connections, including invalid and idle
connections. Use `port(0)` for an ephemeral port or `port(P)` with an
unbound variable to bind P to the chosen port. The default port is 8080.
`announce(true)` prints the chosen port to the current output stream.

The first solution of `route(Method, Path, Handler)` chooses an atom naming
a two-argument predicate. Its first argument is
`request(Method, Path, Query, Body)`. Method is lowercase, Path excludes
the query string and Query is the raw text without the question mark.
JSON bodies are decoded according to the content type. Other bodies are
UTF-8 atoms. The first solution supplies the reply. The default status
is 200. Use `response(Code, Body)` to override it.

Request bindings and choices are isolated. Host resources and dynamic
database edits persist. Missing routes return 404, invalid input returns
400, bodies over 1 MiB return 413 and handler errors return a generic 500.
The ten-second connection timeout bounds socket waits. It cannot interrupt
a running Prolog goal. This server is intended for local development.
It has no authentication, concurrent handler execution or inbound TLS.

## Raw sockets

- `tcp_listen(Port, Listener)` binds on IPv4 loopback. Use
  `tcp_accept(Listener, In, Out)` for a blocking accept.
- `tcp_connect(Host, Port, In, Out)` and
  `tcp_connect(address(Host, Port), In, Out)` open a pair of UTF-8
  streams. Use the normal I/O predicates and `close/1` on each half.
- `udp_open(Port, Socket)` binds an IPv4 loopback datagram socket.
  `udp_send(Socket, Atom, address(Host, Port))` sends one UTF-8 datagram.
  `udp_receive(Socket, Atom, address(Host, Port))` reads one datagram and
  unifies the sender address.
- An unbound listening or UDP port selects and returns an ephemeral port.
  Release listeners and datagram sockets with `socket_close/1`.
  Established socket reads and writes use ten-second timeouts.

```prolog
exchange(Host, Port, Line, Reply) :-
    setup_call_cleanup(
        tcp_connect(Host, Port, In, Out),
        (writeln(Out, Line), read_line_to_string(In, Reply)),
        (close(Out), close(In))).
```

## Verification

The tests use local loopback and ephemeral ports. They need no external
service. Run them with

```sh
cargo test --locked -p lam-net
cargo test --locked --features network --test test_json --test test_network
```
