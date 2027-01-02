# Prolog on LAM

The Prolog frontend compiles `.pl` source to LAM instructions and executes
them in-process or writes a self-contained `.lam` file. It targets
**ISO/IEC 13211-1:1995 with all three corrigenda** but is **not yet ISO
compliant** — see the [implementation inventory and milestones](../../docs/ISO_CONFORMANCE.md)
for verified behavior and remaining requirements.

## Usage

Run from the repository root:

```bash
./bin/examples                                  # run top-level languages/prolog/examples/*.pl
./bin/examples factorial                        # run a single example by name
cargo run -- languages/prolog/examples/factorial.pl --execute  # compile and run
cargo run -- languages/prolog/examples/factorial.pl --check    # compile only, no output file
cargo run -- languages/prolog/examples/factorial.pl            # compile -> sibling .lam file
cargo run -- languages/prolog/examples/factorial.lam           # run the saved instructions
```

Both executions print `F = 3628800`. Running the saved file also prints a
file banner. Both paths use `Program::load` and `Program::run`.

## Language support

Control support includes conjunction, disjunction, if-then-else, negation,
repeat, variable goals, and `call/1-8`. `catch/3` and `throw/1` support binding
rollback and recovery. Meta-call type/instantiation errors are catchable;
legacy arithmetic and other VM errors still need ISO exception conversion.
The Prolog host supplies closure invocation and exception recovery, and owns
streams, flags, operators, clause metadata and meta-call templates
([host.rs](src/host.rs)).

### Numeric semantics

Term arithmetic distinguishes checked signed 61-bit integers from finite
IEEE-754 binary64 floats. Integers range from `-1152921504606846976` to
`1152921504606846975`. Integer intermediates are checked rather than wrapped.

- `/` produces a float (`7 / 2` is `3.5`, `4 / 2` is `2.0`). Existing Prolog
  programs needing truncating integer division must switch to `//`.
- `//` truncates toward zero; `div` rounds down. `mod` has the divisor's sign;
  `rem` has the dividend's sign.
- Numeric comparisons allow mixed types without losing large-integer precision.
  Unification preserves types: `1 =:= 1.0` succeeds, but `1 = 1.0` fails.
- Integer overflow, float overflow/invalid values, zero divisors, and
  unbound arithmetic operands raise errors.
- Programs with floats currently retain general LAM instructions.
- The low-level register `ArithmeticIs` instruction retains its integer-only
  `/` operation. The Prolog compiler uses typed term arithmetic instead.

Direct `.pl` and compiled `.lam` execution share these term-arithmetic rules.
Arbitrary-size integers, rationals, and a complete scientific function set
are not implemented. A runnable example is [iso_numeric.pl](examples/iso_numeric.pl).

## I/O helpers

The frontend provides these predicates directly, including in serialized
programs. Save this example as `greet.pl` and run
`printf 'Ada\n' | cargo run --quiet -- greet.pl --execute`.

```prolog
main :-
    read_line_to_string(user_input, Name),
    ( Name == end_of_file ->
        writeln(user_error, 'No input')
    ; format('Hello, ~s!~n', [Name])
    ).
```

For files, protect the stream across every answer of the goal.

```prolog
save_report(Path, Count) :-
    setup_call_cleanup(
        open(Path, write, Out),
        (writeln(Out, 'Report'), format(Out, 'Count = ~d~n', [Count])),
        close(Out)).
```

- `writeln(Term)` and `writeln(Stream, Term)` use the ordinary term writer
  and append a newline.
- `read_line_to_codes(Stream, Codes)` and `read_line_to_string(Stream, Text)`
  strip LF or CRLF, preserve an unterminated final line and return
  `end_of_file` when there is no line left. Text streams decode UTF-8.
  Binary streams return byte values. LAM represents string results as
  atoms. Use codes to distinguish a literal line containing `end_of_file`
  from the end marker.
- `read_file_to_codes(Path, Codes, Options)` reads the entire file and
  closes it even if decoding or unification fails. Pass `[]` for UTF-8.
  It accepts the existing file stream options, `encoding(utf8)`,
  `encoding(octet)` and `tail(Tail)` for a difference list.
- `setup_call_cleanup(Setup, Goal, Cleanup)` commits to the first successful
  setup, allows retries of Goal and runs Cleanup once on deterministic
  completion, exhaustion, cut, exception or abandonment. A failing setup
  skips cleanup. Cleanup failure is ignored. A cleanup exception propagates
  unless the goal is already throwing.

### `format/2,3`

`format(Template, Args)` uses the current output stream.
`format(Destination, Template, Args)` accepts a stream or alias and also
supports `atom(A)`, `string(A)`, `codes(Cs)` and `chars(Cs)` for capture.
The latter two accept an optional tail argument. Templates may be atoms,
character lists or code lists. For example,
`format(atom(A), '~w-~16R', [item, 255])` binds A to `'item-FF'`.

| Directives | Meaning |
| --- | --- |
| `~w`, `~p`, `~q`, `~k`, `~W` | Ordinary rendering for both `~w` and `~p`, quoted, canonical, or explicit write options |
| `~a`, `~s`, `~c` | Atom, text, or character code |
| `~d`, `~D`, `~r`, `~R` | Decimal, grouped decimal, lower or upper case radix |
| `~f`, `~e`, `~E`, `~g`, `~G` | Fixed, scientific or general numeric rendering |
| `~n`, `~N`, `~~`, `~i` | Newline, conditional newline, literal tilde, skip an argument |
| `~t`, `~\|`, `~+` | Padding, absolute tab stop, relative tab stop |

Numeric parameters can be literal or supplied with `*`, as in
`~2f` or `~*f`. A backtick introduces a character parameter for padding.
This is a subset of SWI formatting. Unsupported directives and mismatched
argument counts raise catchable errors before output is written.
Tabulation counts Unicode scalar values. Repositioning resets the column
counter. Directive parameters are bounded at 1,000,000 and floating-point
precision at 65,531.

## Networking (optional)

Build with `cargo build --features network` to add HTTP and HTTPS clients, a
local HTTP server, TCP streams, UDP datagrams and JSON (`--features json`
for JSON alone). Both capabilities are off by default. See the
[networking guide](../../docs/NETWORK.md) for a runnable
[server](examples/network/server.pl) and [client](examples/network/client.pl),
predicate reference and limits.

## LAM Agent

The [Prolog coding assistant](examples/agent/README.md) defaults to local Qwen
and supports [Fireworks AI and RunPod](examples/agent/README.md#model-providers).
It can search project files, read line ranges, preview grouped edits and
run tests. Start it with `just agent` or:

```sh
cargo run --features agent -- languages/prolog/examples/agent/main.pl --execute
```

File reads are automatic. Type `yes` to save a previewed change or `run`
to approve a Bash command with your full user permissions. Use
`--features network` to omit Bash or enter `/readonly` in the chat to
disable both commands and writes. Use [agent profiles](examples/agent/README.md#profiles-and-task-limits)
to plan or review in read-only mode, limit tool batches or run a separate
question with its own history. Press [Esc to interrupt a turn](examples/agent/README.md#interrupting-a-turn)
and return to the prompt. Completed changes stay in place.
