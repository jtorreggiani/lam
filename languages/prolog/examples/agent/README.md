# LAM Agent

LAM Agent is a Prolog coding assistant. It defaults to local Qwen through
llama.cpp and can switch to Fireworks AI or RunPod Serverless vLLM.
Run commands below from the LAM repository root.

## Start the CLI

For local inference on macOS or Linux, start llama.cpp with tool calling and
the model alias `Qwen4-35B-A3B-Q4_K_M` on port 9931. The [terminal chat](main.pl)
uses its launch directory as the workspace. **The chat can send file contents
to the model automatically.** Choose a project you're comfortable sharing.

Run `just agent` from the LAM repository to start the chat with the full
tool set. The recipe uses the repository root as the workspace. Without
`just`, run the equivalent Cargo command.

```sh
cargo run --features agent -- languages/prolog/examples/agent/main.pl --execute
```

Use `--features network` in place of `--features agent` to leave Bash out of
the executable. To work on a different project, build in the LAM repository
and change directories before launching the chat. The launch directory
sets the workspace. Use `/instructions` to preview that project's guidance.

```sh
cargo build --features agent
LAM_ROOT="$PWD"
cd /path/to/your/project
"$LAM_ROOT/target/debug/lamc" "$LAM_ROOT/languages/prolog/examples/agent/main.pl" --execute
```

## Profiles and task limits

Enter `/agent` to check the current profile and budget. Switching profiles
keeps history and model selection and restores the selected profile's default.
A saved conversation cannot change the active profile.

| Command | Access | Tool batches per turn |
| --- | --- | --- |
| `/agent code` or `/code` | Approved changes, shell and extensions when available | Unlimited |
| `/agent readonly` or `/readonly` | Inspect files | Unlimited |
| `/agent build` | Same permissions as code, with implementation and verification guidance | 40 |
| `/agent plan` | Inspect files and propose a plan | 15 |
| `/agent review` | Inspect files and report findings | 20 |

Use `/steps 5`, `/steps unlimited` or `/steps default`. A step limit counts
batches. One batch can contain multiple calls, each subject to its own
checks. After the last batch the runner asks for a final answer with tools
disabled. It rejects any further calls even if the provider ignores that
restriction. Declines and repeated results can stop the turn earlier.
Timeouts still apply per request.

`/usage` shows completed model responses, total prompt tokens and tool
attempts in the latest turn or separate task. Counts exclude internal
summaries and failed requests. Missing token measurements are estimated.

### Project guidance

`/instructions` previews the root `AGENTS.md` (up to 16 KiB). Type `yes`
to include that snapshot as user guidance in future interactive turns
with the selected model. File changes require a new preview. Guidance
cannot grant permissions. A model switch, `/clear` or `/instructions off`
disables it. Other session commands keep it active. Disabling guidance
cannot remove information already sent or quoted in conversation history.

### Persistent memory

The agent keeps user-approved memories as Prolog facts in
`~/.lam/agent/memories/`, shared by every workspace and session. A memory
is either a `fact` about you or a standing `rule`; either may carry a
topic that scopes it and a hint — a short content-free pointer, such as
the question the memory answers. Selection is deterministic and tiered so
the prompt holds pointers rather than the whole store. Unscoped rules pin
in full on every turn, because an instruction the model cannot see is one
it cannot follow. Scoped entries pin in full exactly when the request
mentions their topic (ASCII case-insensitive), so the same request always
loads the same memories. Everything else costs one index line — id, kind,
topic and hint, never the text (`[4] fact(employer): Where does the user
work?`) — and the model reads a body on demand with `recall`. Pins are
rebuilt each turn, cannot grant permissions or approve actions, and the
current request always takes precedence.

| Command | Effect |
| --- | --- |
| `/remember TEXT` | Store a fact about the user, shown in the memory index. |
| `/remember fact TOPIC: TEXT` | Store a fact loaded when the request mentions TOPIC. |
| `/remember rule: TEXT` | Store a rule applied to every request. |
| `/remember rule TOPIC: TEXT` | Store a rule applied when the request mentions TOPIC. |
| `/remember ID: TEXT` | Replace the text of memory ID, keeping its id, kind, topic and creation stamp. |
| `/memories` | List stored memories with ids, hints and provenance. |
| `/forget ID` | Delete one memory from the store. |

Append `" | HINT"` to any `/remember` form to set the index pointer, e.g.
`/remember prefers answers in French | What language should replies use?`.
The remember tool takes the same `hint` argument, and the model is
instructed to always supply one, so stored content stays out of the prompt
while remaining discoverable.

Every memory records provenance: when it was created, when it last
changed, and the saved-session id each happened in (`unsaved` for private
chats). `/memories` and `recall` show the stamps; per-turn pins omit them.
Ids are monotonic for the lifetime of the store and are never reused after
`/forget`, so an id quoted earlier in a conversation can never silently
point at a different memory. To store a fact whose text begins with a
number and colon, use the explicit form `/remember fact: TEXT`.

The model has matching tools: `recall` reads memories in any profile — one
entry by `id`, entries mentioning a `topic`, or everything — while
`remember` proposes a new memory (or, given an id, updates that entry in
place: any of text, topic and hint may be supplied and only those change,
keeping the id, kind and history — an empty topic unscopes the entry) and
`forget` proposes deleting one by id, so asking the agent to "remember
that I prefer squash merges", "update memory 2 to say X", "set the topic
for 19 to task" or "forget memory 4" works in conversation. A proposal takes effect only after you
type `yes`, so model output can never store or erase a standing
instruction on its own, and read-only profiles cannot change memories at
all. `/reset` and `/clear` leave memories intact.

### Separate read-only tasks

Use `/ask review Check the parser for missing error cases` or
`/ask plan Outline the parser change` for a synchronous task. It uses
the selected model, workspace and child profile's default batch limit.
It starts with empty history and no standing goal, focus or instruction
snapshot. Only its final answer and report are displayed. The parent
conversation and journal receive no child messages or receipts.
The child can still read workspace files and send them to the model.

A trusted Prolog program can load [agent.pl](agent.pl) and call
`agent_query(review, Question, Window, Result)` between turns. Supply
an atom and the model's context window in tokens. The buffered JSON
result contains `answer`, `report`, `steps`, `prompt_tokens` and `attempts`.
The API also accepts `plan`. It uses the same runner as the CLI.

## Model providers

Set `FIREWORKS_API_KEY` or `RUNPOD_API_KEY` in the environment before
running `just agent`. Keep secrets out of chat and the workspace. The recipe
maps keys to [HTTP credentials](../../docs/NETWORK.md#http-client) and
unsets the original variables. For direct launches, use `LAM_HTTP_FIREWORKS`
or `LAM_HTTP_RUNPOD` instead.

The CLI starts locally. A local server is optional for hosted use. If the
startup context probe fails, select your provider at the first prompt.
`/providers` lists supported commands and checks whether keys are present.
Use `/model` to see the active model and open the picker. Type to filter
by alias, provider or model ID. Use ↑ and ↓ to move, Enter to select or
Esc to cancel. An asterisk marks the active preset. A missing key prevents
switching. In a pipe or dumb terminal, `/model` lists choices without
consuming the next line.

### Personal presets

On first launch, `just agent` copies [the starter presets](models.example.json)
to `~/.lam/agent/models.json`. Subsequent launches preserve your edits.
Use `just agent-config` to create the file without starting the CLI. Direct
Cargo launches read an existing file. Restart the agent after editing it.

Replace `YOUR_ENDPOINT_ID` with your RunPod endpoint ID to enable `glm`.
Adjust the token limits to match your deployment. The picker skips this
preset while the placeholder is present.

| Shortcut | Selection |
| --- | --- |
| `/model local` | Local Qwen |
| `/model glm` | RunPod GLM-5.3 |
| `/model fw-glm` | Fireworks GLM-5.3 |
| `/model flash` | Fireworks GLM-5.3 Flash |
| `/model kimi` | Fireworks Kimi K3 (built-in) |

The `kimi` alias is built into the agent and appears in the picker even
without a presets file. Defining a personal preset with the same alias or
the same provider and model replaces it.

Add a private deployment by inserting another entry in `models`. For
example, a file with two presets could look like this.

```json
{
  "models": {
    "dev": {
      "provider": "runpod",
      "endpointId": "YOUR_ENDPOINT_ID",
      "model": "org/served-model",
      "contextWindow": 65536,
      "maxTokens": 8192
    },
    "flash": {
      "provider": "fireworks",
      "model": "accounts/fireworks/models/glm-5p3-flash"
    }
  }
}
```

Use letters, digits, hyphens or underscores for aliases. The name `local`
is reserved. Give each deployment and model combination one alias. Only
RunPod uses `endpointId`. Keep API keys in the environment. Hosts come
from the provider registry. The file contains no commands or credentials.

Optional `contextWindow` and `maxTokens` override the model's context and
automatic reply budgets, including when selecting the same target by its
full command. Use a window of at least 4,096 tokens. The automatic reply
budget is capped at a quarter of that window. Invalid entries disable all
personal presets until corrected. The full commands remain available.

### Direct selection

| Selection | Command |
| --- | --- |
| [Fireworks AI](https://docs.fireworks.ai/getting-started/quickstart) | `/model fireworks accounts/fireworks/models/glm-5p3-flash` |
| [RunPod GLM-5.3](https://docs.runpod.io/model-apis/models/glm-5-3) | `/model runpod ENDPOINT_ID glm-5.3` |
| [RunPod Serverless vLLM](https://docs.runpod.io/serverless/vllm/openai-compatibility) | `/model runpod ENDPOINT_ID MODEL` |
| Local llama.cpp | `/model local` |

Use a tool-capable model ID available to your account. For RunPod, supply
your Serverless endpoint ID and the model name served by that worker.
The worker must support automatic tool calling. Use `/stream off` if the
deployment only returns buffered completions. On hosted providers,
`/thinking on` displays reasoning when returned by the server.

**A hosted model receives new messages and tool results, including automatic
file reads.** Usage can incur charges. Confirm a switch with `yes`. This
starts a fresh chat, clearing history, receipts, goals and preferences while
preserving the access mode. A declined switch or missing key leaves the
session intact. The first request tests the key and model. Requests never
fall back to a different provider automatically.

[providers.pl](providers.pl) holds the registry. To add a compatible
provider, define a `hosted/6` fact with its CLI name, label, credential
name, fixed URL or deployment URL parts, timeout in seconds and context
budget. The shared transport uses OpenAI chat completions with bearer
authentication.

### Context budgets

| Model or deployment | Context tokens | Automatic reply limit |
| --- | ---: | ---: |
| Local llama.cpp | Discovered at startup | 8,192 |
| [RunPod GLM-5.3](https://docs.runpod.io/model-apis/models/glm-5-3) starter preset | 262,144 | 16,384 |
| Fireworks [GLM-5.3](https://fireworks.ai/models/fireworks/glm-5p3) and [GLM-5.3 Flash](https://fireworks.ai/models/fireworks/glm-5p3-flash) | 1,040,000 | 16,384 |
| Other hosted deployments | 32,768 | 2,048 |

The agent chooses these budgets using the provider, deployment and model
name. Use [personal presets](#personal-presets) for private worker limits. A smaller window reported on a successful
overflow retry takes precedence for the session. Reasoning can consume
part of the reply budget. Longer prompts and replies can cost more.

## Extensions and Brave Search

Set `BRAVE_API_KEY` in your environment before running `just agent`. For
direct Cargo or binary launches, use `LAM_HTTP_BRAVE` instead. Keep keys
outside the workspace and chat. The recipe maps the key to the HTTP
credential and removes the original variable before launch.

Enter `/extensions` to check configuration. In `/code`, a configured key
enables `web_search` even in builds without Bash. Try “Search the web for
recent Prolog releases and cite the sources.” Review the query and type
`yes` to send it to Brave. Each search can incur API charges. The tool
returns titles, URLs and snippets for five results by default (maximum ten).
It never opens result URLs. Use `/readonly` to disable external tools.

To add a trusted provider, follow [Brave](extensions/brave_search.pl) and
add an `ensure_loaded/1` directive to [extensions.pl](extensions.pl).
Declare provider predicates `multifile`. `extension/4` supplies the provider,
tool name, status (`ready` or a setup hint) and schema. `extension_request/4`
validates arguments and returns the preview and a fixed handler with its
arguments. The registry calls the handler with one extra result argument
after approval. An optional `extension_guidance(Name, Hint)` adds instructions
to the system prompt only while the named tool is available. Brave uses
this to suggest searches for prices, news and other changing facts.
Extensions run as trusted Prolog code. Review them before loading.

## Tools and approvals

Enter `/tools` to see what is available now. [registry.pl](registry.pl)
builds the tool definitions sent with each request from the current mode and
build features. [tools.pl](tools.pl) checks permissions before dispatch.
Legacy aliases inherit the canonical tool's permissions. The dispatcher
checks required keys, types, bounds and nested edits before each handler
and rejects unknown keys. Ambiguous edits remain errors even when the
replacement already occurs in the file.

The table lists the built-in tools available in `/code` with `--features agent`.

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

The chat uses automatic tool selection (`tool_choice=auto`). The model can
answer a message directly or request tools when the task needs them.
The provider prompt (for example, `Qwen>`) shows model-generated text, which may be inaccurate.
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

## Streaming

The CLI requests Server-Sent Events (SSE) by default. Use `/stream off`
for buffered replies and `/stream on` to resume streaming. The setting
is independent of `/thinking on` and appears in `/context`. A server that
returns ordinary JSON instead of SSE still works on the same request.
If the endpoint rejects streaming options, switch to `/stream off`.
Internal summaries always use buffered requests.

### Interrupting a turn

Press **Esc** once in an interactive Unix terminal to return to `You>`.
This works while waiting for the first response, during streaming or
buffered requests, at tool approvals, during Bash and in `/ask` tasks.
Enter also cancels while waiting for streaming data.
No further calls in the batch start after the agent detects cancellation.
The agent closes the HTTP connection. A remote provider may continue
processing a request it already received.

An interrupted approval grants no permission. For a running Bash command
the agent attempts to kill the process group and records `cancelled`.
Detached processes can survive. Workspace searches check periodically.
A single filesystem operation, including an in-progress save, can finish
before the agent returns to the prompt. Completed changes and receipts
remain in place. Use `/history` to review them.

The agent polls for interrupts only while a turn is active. Wait for a
prompt before typing the next command. Piped input and dumb terminals do
not use interactive cancellation.

The agent assembles tool calls by index and checks the whole batch after
the model finishes and sends `[DONE]`. Partial text can appear on screen
before a disconnect or a token limit. The agent discards incomplete
answers and tool calls, and keeps receipts for tools that already ran.
When provided, the last usage event supplies the prompt token count.

## Multiline input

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

## Example requests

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
to clear history without changing modes. Use `/clear` to clear the screen
and scrollback (where supported) and start fresh in code mode with the
same model. Use `/quit` or Ctrl-D to exit.

## Managing a long task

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
- `/context` shows the model, preferences, window, reply limit and estimated
  tokens remaining before compaction. The prompt estimate includes history,
  the system message, tool definitions and pins. The reply reserve is
  deducted before calculating the compaction threshold.
- `/history` displays the in-memory tool journal in execution order. It
  can include paths, shell commands and errors. Compaction preserves it.
  Both `/reset` and `/clear` reset the active journal and preferences.
  Saved conversations stay on disk.

## Session history

Chats start in memory by default. Type `/save` at any point to save the
conversation so far and turn on autosave for the rest of that chat. The
agent prints its ID. When you return, use `/sessions` to browse or `/resume`
to continue the most recently updated session. IDs accept unique prefixes.

| Command | Effect |
| --- | --- |
| `/sessions [query]` | Search saved metadata and transcripts, newest first. Select a row to view it. Pipes print the list. |
| `/view ID` | Read a saved transcript locally while keeping the current chat active. |
| `/transcript` | Print the current conversation, including turns removed from model context. |
| `/resume [ID]` | Replace the active chat with the saved checkpoint and enable autosave. |
| `/rename TITLE` | Change the title, which defaults to the first 64 characters of the first message. |
| `/new` | Start fresh with the default history setting and current access mode. |
| `/private` | Start fresh with disk saving disabled for this chat. |
| `/export ID` | Write a separate Markdown copy under the sessions directory. |
| `/delete ID` | Confirm permanent deletion of the saved JSON file. Copies exported earlier remain. |

Save any unsaved chat before replacing it, changing models, resetting or
exiting. A successful model change, `/reset` and `/clear` start with the
default history setting. Resume keeps the active model, context window and
access mode. It prompts before changing workspace context or sharing a
different target's saved context with a hosted model. Old actions and
approvals are never replayed.

Each chat uses a private, **unencrypted** JSON file under
`~/.lam/agent/sessions/`. Messages, preferences, working notes, paths,
model details and tool receipts may contain sensitive information.
Tool records omit raw arguments, shell commands, file bodies and output.
Messages and summaries can still quote these. Model thinking stays out of
the transcript. Keep saved files outside projects you share.

The agent records user messages and tool receipts incrementally. A finished
turn saves the full answer and a checkpoint of the working context. After
an interruption, review the transcript for effects that happened after
the last checkpoint. A stale writer cannot overwrite another process's
edits. If saving fails, review `/transcript` before leaving the chat.

To enable autosave for new conversations, create
`~/.lam/agent/settings.json` with the following content.

```json
{"history": {"enabled": true}}
```

Optional nonnegative integers `retentionDays` and `maxSessions` in the
`history` object default to zero (unlimited). With autosave enabled, startup
**permanently deletes** saved sessions that exceed either configured limit,
using file modification time. This includes manually saved sessions.
Markdown exports are excluded.

## Markdown replies

On a color terminal the chat streams ordinary prose immediately. Once it
encounters Markdown punctuation it can hold the rest of the line until a
newline or the end of the answer. This lets it style complete headings,
bullets, emphasis and code even when the model splits a marker across
events. Pipe tables and fenced code blocks appear when the block ends.
Use `/stream off` for Markdown that spans multiple lines or depends on
references elsewhere in the reply.

Wide tables switch to
stacked fields on narrow screens. Link destinations remain visible.
The renderer never opens links or loads images. The conversation retains
the original Markdown. Tool previews, approvals and the `LAM>` report
stay literal.

To copy the Markdown source, start the chat with `NO_COLOR=1`. The chat
also uses plain output when stdout is redirected or `TERM=dumb`.

## Agent source files

[main.pl](main.pl) defines `main/0` and the interactive
command loop. Each component uses `ensure_loaded/1` to load its dependencies
relative to its own file. LAM loads each file once and shares predicate
names across files. The launch directory remains the workspace.

| File | Responsibility |
| --- | --- |
| [agent.pl](agent.pl) | Assemble a turn and commit its history and receipts. |
| [runner.pl](runner.pl) | Dispatch batches, enforce budgets and detect repeated results. |
| [task.pl](task.pl) | Run a separate read-only query with fresh memory. |
| [profiles.pl](profiles.pl) | Declare permissions, profile guidance and step limits. |
| [registry.pl](registry.pl) | Resolve tool handlers, derive schemas and validate arguments. |
| [instructions.pl](instructions.pl) | Preview and pin approved workspace guidance. |
| [events.pl](events.pl) | Notify trusted observers, count usage and record tool outcomes. |
| [extensions.pl](extensions.pl) | Register trusted providers and check for name conflicts. |
| [presets.pl](presets.pl) | Load and validate saved models and display the picker. |
| [providers.pl](providers.pl) | Define endpoints, model selection, credentials and limits. |
| [model.pl](model.pl) | Discover the local context window and exchange HTTP messages. |
| [streaming.pl](streaming.pl) | Read SSE events, assemble tool arguments and collect the completed answer. |
| [context.pl](context.pl) | Build prompts, compact history and retry after context overflow. |
| [sessions.pl](sessions.pl) | Browse, resume, display, export and manage saved conversations. |
| [session_store.pl](session_store.pl) | Record events, validate checkpoints and apply history settings. |
| [memory.pl](memory.pl) | Record tool receipts and select prior evidence for a focused path. |
| [memories.pl](memories.pl) | Store user-approved facts and rules and pin the applicable ones each turn. |
| [prompt.pl](prompt.pl) | Set the agent identity, project background and instructions. |
| [capabilities.pl](capabilities.pl) | Describe profile permissions and guidance. |
| [tools.pl](tools.pl) | Enforce permissions, dispatch calls and run approved Bash commands. |
| [workspace.pl](workspace.pl) | Search, read, edit, write and move files. |
| [terminal.pl](terminal.pl) | Read multiline messages, display replies, preview changes and collect approvals. |
| [reports.pl](reports.pl) | Build the action report from executed calls. |
| [protocol.pl](protocol.pl) | Read JSON fields and order messages and events. |

### Observer hooks

Trusted code may declare `:- multifile agent_observer/1.` and register
a predicate with `agent_observer(my_observer).` The runner invokes
`my_observer(Event)` once per notification. Events include
`turn_started(Profile)`, `step_completed(Step, Tokens)`, `compacting`,
`tool_requested(Id, Name)`, `tool_interrupted(Id)`, `tool_completed(Id, Fact)` and
`turn_completed(Profile)`. A request may fail validation. Completion
facts omit raw arguments, shell commands and outputs. Treat IDs, names
and paths as untrusted. A failing or throwing callback generates a warning.
Observers are trusted code in the same process and should only observe.

### Verification

Run `languages/prolog/examples/agent/verification/check` from the repository
root with Lean 4 and Cargo installed. [Agent.lean](verification/Agent.lean)
proves that protected effects in the model require both write access and
consent, finite traces execute at most the initial batch limit, and a
final state executes zero batches. It also proves that a cancellation
preserves the prefix of calls already started and prevents later starts
in the model, assuming the interrupt stays set and is checked before
each call. The script compares all profile and
effect decisions plus limits 1 through 64 and unlimited against the actual
Prolog predicates, from source and serialized instructions.

The proof assumes that handlers respect consent and that retries leave
the budget unchanged. It does not verify the interpreter, filesystem,
provider, or all Prolog control flow. Exercise these boundaries with
`cargo test --features agent --test test_chat_files --test test_network`.
Repeat with `--features network` to check the build without shell support.
Network tests use local mock endpoints.

## File and search limits

- File tools allow `.gitignore` as a regular file. They reject other hidden
  names, absolute paths, `..`, symlinks and common credential filenames.
  Reads and writes also reject hard-linked files, non-UTF-8 contents and
  NUL bytes. Other files can still contain secrets. These checks do not constrain Bash.
- Reads, targeted edits, moves and content searches handle files up to 4 MiB.
  A read returns at most 2,000 lines or 50 KiB of text. Follow the offset
  hint to continue. Individual lines over 50 KiB are clipped.
- Recursive searches apply `.gitignore` rules in directories visited
  from the requested root. Direct reads and listings can still access
  ignored names. Search output is limited to 50 KiB and at most 2,000
  results. Narrow the path or glob if a search reports truncation.
  Search stops at 20,000 entries, roughly 64 MiB of text or five seconds.
  Grep clips individual lines after 500 bytes.

## Model waits and conversation history

Each model request includes the host’s current local date, time and UTC
offset. The agent refreshes it after tool calls, on retries and for
summaries. The timestamp stays out of chat history. For recent news the
Brave extension asks the model to use the current month and year unless
you specify another period.

Local requests go to `http://127.0.0.1:9931/v1/chat/completions`. Edit
`model/1` and `endpoint/1` in [providers.pl](providers.pl) to change local settings. See [profiles and task limits](#profiles-and-task-limits) for batch limits.
Local requests default to a 240-second timeout and up to 8,192 generated
tokens per reply. See [context budgets](#context-budgets) for hosted limits.
Automatic limits
reserve at most a quarter of the context window. A turn can include
multiple replies and tool calls.

Use `/tokens` to check the reply limit, `/tokens 16384` to request a larger
budget for this session or `/tokens auto` to restore the default. A custom
limit can use up to half the context window. Larger limits leave less room
for history and tool results. Servers may impose lower limits. Internal
summaries use a separate 2,048-token cap.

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

## Testing the chat

The scripted tests run a local HTTP server and use temporary workspaces.
They exercise compaction, receipt selection, large tool payloads, retries
and consent without a running model. Run the builds sequentially because
both use the same `target/debug/lamc` path.

```sh
cargo test --features agent --test test_network --test test_chat_files
cargo test --features network --test test_network --test test_chat_files
cargo build --features agent
python3 tests/agent_paste.py target/debug/lamc
python3 tests/agent_interrupt.py target/debug/lamc
cargo test -p lam-prolog --features markdown --lib text::markdown
```

## Prolog predicates used by the chat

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
| `terminal_clear` | Clear the display and scrollback and move the cursor home. Fails on pipes and dumb terminals. Requires `readline`. |
| `terminal_begin_turn`, `terminal_end_turn` | Scope nonblocking interrupt checks to a turn with `setup_call_cleanup/3`. Requires `readline`. |
| `terminal_interrupted` | Check for an interrupt. Once detected, succeeds until the turn ends. Requires `readline`. |
| `terminal_input_pending` | Succeeds if a Unix terminal has unread input. Leaves that input in place and fails on pipes. Requires `readline`. |
| `current_timestamp(Time)` | Unify with the current local RFC 3339 timestamp to the second. Requires the Prolog `clock` feature, included with networking. |
| `home_directory(Path)` | Unify with the home directory of the current user. |
| `terminal_select(Title, Items, Choice)` | Select an atom with fuzzy search or return `[]` on cancellation. Fails without consuming input on pipes or dumb terminals. Requires `readline` on Unix. |
| `terminal_readline(Prompt, Result)` | Prompt for an editable line with bracketed paste on interactive Unix terminals. Returns `line(Text)`, `interrupted` or `end_of_file`. Uses ordinary line input for pipes. Requires the frontend `readline` feature, included with networking. |
| `terminal_markdown_chunk(Pending, Delta, Rest, Display)` | Start with an empty atom and pass each returned `Rest` as the next `Pending`. Print `Display` once per call, including a final call with an empty delta to flush pending text. Has the same display requirements as `terminal_markdown/2`. |
| `terminal_markdown(Text, Rendered)` | Render Markdown with ANSI styles for interactive stdout. Fails for redirected output, a nonempty `NO_COLOR` or `TERM=dumb`. Requires the frontend `markdown` feature, included with networking. |
| `shell_enabled/0` | Succeed when the executable supports Bash. |
| `shell_capture(Command, Seconds, Status, Output)` | Run Bash with no confirmation at the predicate level. Status is an exit code, `signal(Number)`, `timeout` or `cancelled`. Requires the frontend shell feature, included with `agent`. |
