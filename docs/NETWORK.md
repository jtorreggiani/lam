# Prolog networking and JSON

Build with `cargo build --features network` for sockets, HTTP and JSON.
Use `--features json` for JSON alone. Default builds enable neither feature.
The executable that runs a serialized program needs the same capabilities as
the one that compiled it. Network-enabled programs can open sockets and
make outbound requests. Only run trusted programs with this feature.

## Local demo

Run these commands in two terminals in the repository root. Wait for
`listening(8080).` before starting the second command.

```sh
cargo run --features network -- examples/network/server.pl --execute
```

```sh
cargo run --features network -- examples/network/client.pl --execute
```

The [server](../examples/network/server.pl) takes two connections and exits.
The [client](../examples/network/client.pl) checks the status and unifies the
echoed JSON with the original value. It prints

```text
Hello from LAM!
{"language":"prolog","values":[1,2,3],"working":true}
```

## Chat with local Qwen

On macOS or Linux, start llama.cpp with tool calling enabled and the model
alias `Qwen4-35B-A3B-Q4_K_M` on port 9931. The [terminal chat](../examples/network/chat.pl)
uses the directory where you launch it as its workspace. **Reads are
automatic.** The chat sends file contents to the configured model, so
choose a directory you're comfortable sharing. To work on LAM itself, run

```sh
cargo run --features network -- examples/network/chat.pl --execute
```

To work in another directory, build from the LAM repository first.

```sh
cargo build --features network
LAM_ROOT="$PWD"
cd /path/to/your/project
"$LAM_ROOT/target/debug/lamc" "$LAM_ROOT/examples/network/chat.pl" --execute
```

Try asking `Read README.md and create SUMMARY.md with three bullet points.`
Then try `Edit SUMMARY.md to add a heading above the first bullet.`
The agent can list directories, read text, create or replace a file, and
replace one exact, unambiguous match. Each write shows the path and the
old and new text as quoted JSON. Type exactly `yes` to save. Any other
line declines. If the file has changed since the preview, the save fails.

The chat allows up to eight tool calls per turn. Use relative paths and
existing parent directories. Listings are limited to 256 entries. Reads
and writes accept UTF-8 text up to 64 KiB without NUL bytes. The tools
reject absolute paths, `..`, hidden names, symlinks, hard-linked files
and some common credential filenames. Other files can still contain
secrets. The model has no shell or delete tool.

Enter one message per line. Each request sends the conversation so far
to `http://127.0.0.1:9931/v1/chat/completions` and waits for a complete
reply. The first request may take longer while llama.cpp loads the model.
Only user messages and final replies carry over to later turns.
Use `/reset` to clear history and `/quit` or Ctrl-D to exit. Failed requests
leave the previous history intact. Neither a reset nor a failed request
undoes a saved change. Edit `model/1` and `endpoint/1` at the
top of the program to use a different server configuration.

### File predicates used by the chat

The Prolog frontend provides these workspace operations on Unix. The chat
handles confirmation before calling `workspace_write/3`. Programs calling
that predicate directly must implement their own approval policy.

| Predicate | Behavior |
| --- | --- |
| `workspace_list(Path, Names)` | List visible entries in sorted order. Directory names end in `/`. |
| `workspace_file(Path, State)` | Return `missing` or `text(Contents)` with the contents as an atom. |
| `workspace_write(Path, State, Contents)` | Check the expected state, then stage and save the new text in the same directory. |
| `atom_replace_once(Text, Old, New, Result)` | Replace one nonempty substring. Missing or multiple matches raise a domain error. |

These restrictions apply to the workspace predicates. Ordinary Prolog
file operations such as `open/4` retain their usual access.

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
proxy settings are disabled. Responses are buffered up to 1 MiB.

| Option | Behavior |
| --- | --- |
| `as(auto)` | Default. Decode nonempty application/json and +json bodies. Return other bodies as UTF-8 atoms. |
| `as(json)` | Require a JSON value. |
| `as(atom)` | Return UTF-8 text. |
| `as(codes)` | Return raw response bytes. |
| `timeout(Seconds)` | Positive integer. Defaults to 10 seconds. |
| `status_code(Code)` | Unify with the HTTP status. Without this option a non-2xx response raises `error(http_status(Code), _)`. |
| `request_header(Name=Value)` | Add an atom-valued header. The transport reserves framing and connection headers. |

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
cargo test --locked --features network --test test_json --test test_network --test test_chat_files
```
