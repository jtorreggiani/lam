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
alias `Qwen4-35B-A3B-Q4_K_M` on port 9931. The [terminal chat](../examples/agent/main.pl)
uses its launch directory as the workspace. **The chat can send file contents
to the model automatically.** Choose a project you're comfortable sharing.

Run `just agent` from the LAM repository to start the chat with the full
tool set. The recipe uses the repository root as the workspace. Without
`just`, run the equivalent Cargo command.

```sh
cargo run --features agent -- examples/agent/main.pl --execute
```

Use `--features network` in place of `--features agent` to leave Bash out of
the executable. To work on a different project, build in the LAM repository
and change directories before launching the chat.

```sh
cargo build --features agent
LAM_ROOT="$PWD"
cd /path/to/your/project
"$LAM_ROOT/target/debug/lamc" "$LAM_ROOT/examples/agent/main.pl" --execute
```

### Streaming

The CLI requests Server-Sent Events (SSE) by default. Use `/stream off`
for buffered replies and `/stream on` to resume streaming. The setting
is independent of `/thinking on` and appears in `/context`. A server that
returns ordinary JSON instead of SSE still works on the same request.
If the endpoint rejects streaming options, switch to `/stream off`.
Internal summaries always use buffered requests.

In an interactive Unix terminal, press **Enter** to cancel at the next
event boundary. The agent checks for pending terminal input between
events. Piped scripts continue normally. A silent server can still leave
you waiting until the request timeout. Cancellation closes the response
stream and returns to the prompt. It does not undo previously completed
tools.

The agent assembles tool calls by index and checks the whole batch after
the model finishes and sends `[DONE]`. Partial text can appear on screen
before a disconnect or a token limit. The agent discards incomplete
answers and tool calls, and keeps receipts for tools that already ran.
When provided, the last usage event supplies the prompt token count.

### Multiline input

Paste directly at `You>`. In a terminal with bracketed paste, the whole
block stays in the editor, including blank lines and indentation. Use the
arrow keys to edit, **Enter** to send or **Ctrl-C** to discard the draft.
Pasted newlines, including a final newline, do not submit the message.

For terminals without bracketed paste, for typing several lines by hand,
or for piped input, enter `/paste` on its own line first. Finish with
`/end` on its own line to send, or `/cancel` to discard. For example,
the following sends one message.

```text
/paste
Explain this predicate.

greet(Name) :-
    format('Hello ~a~n', [Name]).
/end
```

Other slash commands inside the block are part of the text. Closing
input before `/end` discards the unfinished block. Outside `/paste`,
piped input still uses one line per message or approval.

### Example requests

Try these requests in a project with Rust files.

- `Find the Rust files, then search for TODO comments and show their line numbers.`
- `Read the first 40 lines of README.md and write a short summary to notes/summary.md.`
- `Edit two headings in notes/summary.md in one call, then read it back.`
- `Run cargo test and summarize any failures.`
- `Review the changes and commit them locally with a descriptive message.`

Git uses the Bash tool. Launch the chat inside your Git repository with
`--features agent` and use `/code` if you switched to read-only mode.
Review the paths and commit message in the command preview before typing
`run`. The agent can choose a message from the diff. A local commit does
not require a remote. The chat instructs the model to push only when
explicitly requested.

Use `/help` for the command list and current permissions, or `/tools` for
just the available tools and permissions. Use `/readonly` to disable changes and
commands, and `/code` to restore the tools compiled into the executable.
The chat enforces read-only mode when dispatching each call. Use `/reset`
to clear history without changing modes, `/clear` to start fresh in code
mode, and `/quit` or Ctrl-D to exit.

### Managing a long task

- `/goal Preserve answer ordering` pins a standing user goal. The current
  request takes precedence. Enter `/goal` alone to remove it.
- `/focus src/main.rs` adds the latest relevant tool receipt for that exact
  path at the start of each turn. A later save, move or Bash invocation
  supersedes an earlier read. This is historical evidence only. Re-read
  files to verify current contents. Enter `/focus` alone to remove it.
- `/thinking on` asks llama.cpp to enable model thinking. Support depends on
  the model template. When the server returns `reasoning_content` or
  `reasoning` as text, the chat prints it under `Qwen thinking>` before
  tool calls or the answer. The chat keeps
  these fields out of history. The same reply budget and timeout apply. Use
  `/thinking off` for the default. Summaries always disable thinking.
- `/context` shows preferences, window size and estimated history tokens.
  The estimate excludes the system prompt, tools, pins and generation reserve.
- `/history` displays the in-memory tool journal in execution order. It
  can include paths, shell commands and errors. Compaction preserves it.
  Both `/reset` and `/clear` erase the journal and reset preferences.
  Exiting discards the session.

### Markdown replies

Streaming appends each fragment once, preserving line breaks, indentation
and Markdown punctuation. The terminal wraps long lines naturally. The
agent highlights headings, emphasis and code as it recognizes them.
Use `/stream off` for full-document Markdown rendering. In this mode,
the chat formats Qwen’s headings, emphasis,
lists, quotes, links, tables and code blocks. Wide tables switch to
stacked fields on narrow screens. Link destinations remain visible.
The renderer never opens links or loads images. The conversation retains
the original Markdown. Tool previews, approvals and the `LAM>` report
stay literal.

To copy the Markdown source, start the chat with `NO_COLOR=1`. The chat
also uses plain output when stdout is redirected or `TERM=dumb`.

### Agent source files

[main.pl](../examples/agent/main.pl) defines `main/0` and the interactive
command loop. Each component uses `ensure_loaded/1` to load its dependencies
relative to its own file. LAM loads each file once and shares predicate
names across files. The launch directory remains the workspace.

| File | Responsibility |
| --- | --- |
| [agent.pl](../examples/agent/agent.pl) | Run a turn, dispatch tool batches and detect repeated results. |
| [model.pl](../examples/agent/model.pl) | Configure llama.cpp, discover the context window and exchange HTTP messages. |
| [streaming.pl](../examples/agent/streaming.pl) | Read SSE events, assemble tool arguments and collect the completed answer. |
| [context.pl](../examples/agent/context.pl) | Build prompts, compact history and retry after context overflow. |
| [memory.pl](../examples/agent/memory.pl) | Record tool receipts and select prior evidence for a focused path. |
| [capabilities.pl](../examples/agent/capabilities.pl) | Define the system prompt and tool schemas for each mode. |
| [tools.pl](../examples/agent/tools.pl) | Enforce permissions, dispatch calls and run approved Bash commands. |
| [workspace.pl](../examples/agent/workspace.pl) | Search, read, edit, write and move files. |
| [terminal.pl](../examples/agent/terminal.pl) | Read multiline messages, display replies, preview changes and collect approvals. |
| [reports.pl](../examples/agent/reports.pl) | Build the action report from executed calls. |
| [protocol.pl](../examples/agent/protocol.pl) | Read JSON fields and order messages and events. |

### Tools and approvals

The chat uses the [Pi coding and discovery tool names](https://github.com/badlogic/pi-mono/blob/main/packages/coding-agent/src/core/tools/index.ts).
Directory arguments default to `.`, and paths
in search results are relative to the workspace.

| Tool | What it does | Approval |
| --- | --- | --- |
| `ls` | List sorted names, with a trailing slash for directories. Default limit 500. | Automatic |
| `find` | Find files recursively by glob such as `**/*.pl`. Default limit 1,000. | Automatic |
| `grep` | Search a file or directory by regex or literal. Supports `glob`, `ignoreCase`, `literal` and up to 20 lines of `context`. Default limit 100 matches. | Automatic |
| `read` | Read UTF-8 text with a one-based line `offset` and optional line `limit`. | Automatic |
| `write` | Create a file and missing parent directories or replace a whole file. Limited to 64 KiB. | Type `yes` |
| `edit` | Apply up to 64 exact `oldText` and `newText` replacements to one file. Each match must be unique and disjoint in the original. | Type `yes` once for the batch |
| `move` | Rename a text file or move it to an existing directory on the same filesystem. Supply the full destination filename. Existing files are never overwritten. | Type `yes` |
| `bash` | Run a command in a fresh noninteractive Bash process. Return the exit status and combined stdout and stderr. Requires the `agent` feature. | Type `run` |

Review the quoted preview before approving a change. Any other input declines
the action. A changed file fails the pre-save content check. Accepted changes
persist across errors and resets. Declining an action stops the current turn.
The chat does not provide undo.

The chat uses automatic tool selection (`tool_choice=auto`). Qwen can
answer a message directly or request tools when the task needs them.
`Qwen>` shows model-generated text, which may be inaccurate.
The independent `LAM>` report summarizes tool calls for the turn. For
example, `4 tools · 1 inspection · 3 shell commands` replaces four separate
lines. Saves, moves, errors and denials still appear in execution order.
A failed shell command counts as a failure and shows its exit status.
Plain answers have no report. Use `/verbose` to toggle full reports,
`/verbose on` or `/verbose off` to set the mode, and `/history` to
inspect earlier receipts. A verified move means LAM checked
that the source disappeared and the destination matched the previewed
contents. A Bash exit status only describes how the process exited.

**Bash runs with your user permissions.** Approved commands can access
files outside the workspace, use the network, read environment variables
and delete files. The chat sends command output to the model. Inspect the
entire command before typing `run`. Bash gets no stdin and starts in the
workspace for every call. The default timeout is 30 seconds, adjustable from
1 to 300 seconds. On timeout the runner attempts to stop the process group.
A process that detaches can outlive the command. Output keeps the last
2,000 lines or 50 KiB, whichever is smaller.

### File and search limits

- File tools reject absolute paths, `..`, hidden names, symlinks and
  common credential filenames. Reads and writes also reject hard-linked
  files, non-UTF-8 contents and NUL bytes. Other files can still contain
  secrets. These checks do not constrain Bash.
- Reads, targeted edits, moves and content searches handle files up to 4 MiB.
  A read returns at most 2,000 lines or 50 KiB of text. Follow the offset
  hint to continue. Individual lines over 50 KiB are clipped.
- Recursive searches apply `.gitignore` rules in directories visited
  from the requested root. Direct reads and listings can still access
  ignored names. Search output is limited to 50 KiB and at most 2,000
  results. Narrow the path or glob if a search reports truncation.
  Search stops at 20,000 entries, roughly 64 MiB of text or five seconds.
  Grep clips individual lines after 500 bytes.

### Model waits and conversation history

Requests go to `http://127.0.0.1:9931/v1/chat/completions`. Edit `model/1`
and `endpoint/1` in [model.pl](../examples/agent/model.pl) to change servers. There is no
tool-call limit per turn. The chat displays the timeout before each request.
`request_limits(60, 2048)` sets the timeout in seconds and the maximum
generated tokens per request. Raise the timeout if loading the model
takes longer. A turn may involve multiple requests.

If a request times out or reaches the token limit, the chat discards
the incomplete response, reports any actions already taken and returns
to the prompt. Three consecutive identical inspections or failures with
the same inputs and results also stop a turn. Check the report before
retrying a change.

The chat checks llama.cpp’s `/props?model=…` at startup for the context
window. If the server does not report it, the chat assumes 32,768 tokens
and prints a warning. It reserves space for the reply, uses
`usage.prompt_tokens` when available and estimates new input at three
JSON characters per token. Tool definitions count toward the prompt.

When the prompt exceeds 90% of the available input space, the chat asks
the same model for working notes on earlier messages, with tools disabled.
It keeps the current user request verbatim and sends the latest batch of
calls and results together. When space permits, up to 10% of the input
budget can go to the last complete turn or to recent receipt pairs within
the active turn. A retained previous turn stays out of the summary request.
Long results that still cannot fit are shortened and marked so the model
can request smaller ranges. If the server reports
a context overflow, the chat can retry once with a smaller prompt. It
does not rerun the tools.

Working notes can omit details. If summarization fails, the chat warns
you and continues with the current request and newest results. Neither
notes nor assistant replies can approve actions or populate the `LAM>`
report. That report covers the entire turn, including actions before
compaction.

During a turn the model can see file contents and command output. Later
turns retain working notes, recent user messages, assistant replies, tool
calls with arguments and brief receipts in place of raw tool output.
For calls above 1,024 serialized characters, later turns get a historical
note with the call ID and result in place of the entire exchange. The
model may need to read a file again to recover details of an edit.
Use `/reset` to clear the conversation, including working notes.

### Testing the chat

The scripted tests run a local HTTP server and use temporary workspaces.
They exercise compaction, receipt selection, large tool payloads, retries
and consent without a running model. Run the builds sequentially because
both use the same `target/debug/lamc` path.

```sh
cargo test --features agent --test test_network --test test_chat_files
cargo test --features network --test test_network --test test_chat_files
```

### Prolog predicates used by the chat

The Prolog frontend supplies the workspace predicates on Unix. The chat
handles confirmations. Trusted programs that call the predicates directly
must implement their own approval policy. Ordinary Prolog file operations
such as `open/4` retain their usual access.

| Predicate | Behavior |
| --- | --- |
| `workspace_list(Path, Names)` | List up to 256 visible entries in sorted order. |
| `workspace_file(Path, State)` | Return `missing` or `text(Contents)`. The optional third argument sets the byte limit, default 64 KiB and maximum 4 MiB. |
| `workspace_write(Path, State, Contents)` | Check the expected state, create missing parents for a new file, then stage and save the text. The optional fourth argument sets the same byte limit. |
| `workspace_move(Source, Destination, ExpectedText)` | Check the source contents, rename without replacing an existing destination and verify both paths. Supported on macOS and Linux. |
| `workspace_read(Path, Offset, Limit, Text)` | Return a page of text. Requires the frontend search feature, included with networking. |
| `workspace_search(Path, Query, Limit, Text)` | Accept `ls`, `find(Glob)` or `grep(Pattern, Glob, IgnoreCase, Literal, Context)`. Flags are `true` or `false`. Requires search. |
| `atom_replace_once(Text, Old, New, Result)` | Replace one unique, nonempty substring. |
| `atom_replace_many(Text, Edits, Result)` | Apply a list of `replace(Old, New)` terms against the original text. |
| `terminal_text(Text, Safe)` | Escape terminal control and directional formatting characters while keeping newlines and tabs. |
| `terminal_input_pending` | Succeeds if a Unix terminal has unread input. Leaves that input in place and fails on pipes. Requires `readline`. |
| `terminal_readline(Prompt, Result)` | Prompt for an editable line with bracketed paste on interactive Unix terminals. Returns `line(Text)`, `interrupted` or `end_of_file`. Uses ordinary line input for pipes. Requires the frontend `readline` feature, included with networking. |
| `terminal_markdown_chunk(Pending, Delta, Rest, Display)` | Return styled output for the new fragment and bounded formatting context for the next call. Start with an empty atom. An empty delta clears the context. Has the same display requirements as `terminal_markdown/2`. |
| `terminal_markdown(Text, Rendered)` | Render Markdown with ANSI styles for interactive stdout. Fails for redirected output, a nonempty `NO_COLOR` or `TERM=dumb`. Requires the frontend `markdown` feature, included with networking. |
| `shell_enabled/0` | Succeed when the executable supports Bash. |
| `shell_capture(Command, Seconds, Status, Output)` | Run Bash with no confirmation at the predicate level. Status is an exit code, `signal(Number)` or `timeout`. Requires the frontend shell feature, included with `agent`. |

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
cargo test --locked --features agent --test test_chat_files
python3 tests/agent_paste.py target/debug/lamc
cargo test --locked -p lam-prolog --features markdown --lib text::markdown
```
