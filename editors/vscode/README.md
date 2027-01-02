# Prolang for Visual Studio Code

Syntax highlighting for Prolang (`.pln`) controlled-English logic programs
from the [LAM](../../README.md) project.

The TextMate grammar follows the surface defined by the shared Pest grammar
at `languages/prolang/grammar/english.pest`. Highlighting conventions:

- Statement-shaping words (`If`, `then`, `Let`, `Define`, `Find`, `where`,
  `Does`, `What`, `Who`) are control keywords.
- Controlled-English scaffolding (`is`, `a kind of`, `has a … of`, `and`,
  `called`, …) is rendered subdued so content words stand out.
- Capitalized identifiers are declared names in facts and questions, but
  logic variables inside `If`/`Find`/`Define`/`Let` statements — the grammar
  scopes them differently per statement.
- Kinds, relations and properties (lowercase words) keep the default
  foreground, matching the prose-first design of the language.

`tests/test_prolang_tm_grammar.rs` keeps the keyword lists here in sync with
the Pest grammar.

## Developing

Open this folder in VS Code and press `F5` to launch an Extension
Development Host, then open any file under `languages/prolang/examples/`.

## Installing locally

```bash
cd editors/vscode
npx --yes @vscode/vsce package
code --install-extension prolang-0.1.0.vsix
```
