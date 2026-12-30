# LAM Formal Specification

## Architecture rules

1. Route executable code through one LAM loader and execution contract. Move remaining general operations onto shared state as their semantics become representable.
2. Keep language syntax, libraries, error policy and search semantics in the frontends. The core must build and run independently of every frontend.
3. Justify optimizations by instruction semantics, data flow or checked runtime properties. Preserve observable behavior including order, multiplicity and effects.
4. Keep optional capabilities opt-in. Plain queries must avoid allocating tables, constraint domains or scheduler queues.
5. Test and measure machine primitives independently. Also verify each frontend end to end, including serialized instructions where applicable.

### Compilation and suspension

A shared module contains ordered clauses and an entry sequence. Each clause
declares its local variable count, head patterns and ordered goals. An opaque
instruction block preserves internal ordering and relative offsets. A final
invocation can reuse a return continuation when all local alternatives of the
target permit it. Frontends supply any reflection metadata.

An `InstructionSource` must expose the same finite sequence through
`instructions()` and `into_instructions()`. Its instruction count includes
registrations and metadata. Reading either view is side-effect free.
Serialization and general execution use the original absolute addresses.
A lowering pass may consume an initial run of static registrations and
metadata, subtract its length from absolute clause and alternative addresses,
and preserve relative offsets within the executable suffix. Registration
order and duplicate alternatives must survive. References back into the
removed prefix or later assertions require general execution. If lowering
fails, materialize the original sequence before executing any instruction.
The running program never switches representations.

A fresh program's `answers(width)` cursor runs to success and reads ground
scalars in registers zero through width minus one. The next request retries
the most recent surviving choice. Logical exhaustion ends the cursor.
After a successful `run()`, the cursor begins with the next alternative.
After a failed `run()`, it is exhausted. An execution or projection error
during iteration is returned once and ends iteration.
Suspension preserves bindings, choice points and host state. Dropping the
cursor abandons the remaining search. A host may attach actions to its
retry records. The VM reports invocation returns and the suffix of choices
being discarded so the host can release resources in innermost-first order.
An exceptional exit preserves the original error. Explicit `Program::finish`
abandons the remaining answers and reports finalization errors. Drop performs
best-effort finalization and cannot return errors. Scheduling occurs between answers.
A divergent goal can therefore block a scheduler.

A synchronous nested search starts with a copy of the caller's bindings
and variable allocation boundary. It has its own registers, frames, trails
and alternatives. The suspended caller lends the program, host and
predicate tables to the nested search. Code appended during the search
and changes to those shared resources survive failure and exceptions.
The caller imports answers with fresh variables, preserving sharing within
an answer and isolating separate answers. The frontend determines which
answers to collect and how to group them.

Only a frontend promising flat, ground set relations and pure conjunction
may request join reordering. A successful relation probe grounds all its
arguments. A fully grounded probe yields at most one row under set semantics.
These assumptions do not apply to ordinary Prolog calls.

## Overview

The Logical Abstract Machine (LAM) is a register-based abstract machine for logic programming. Its state consists of the following components:

- **Registers:** A vector (of current size R) storing partial terms (constants, variables, compound terms, etc.).
- **Control Stack:** Frames record return addresses, invocation cut boundaries, and optional shared exception-handler snapshots.
- **Environment Stack:** A stack of frames that hold local variable bindings.
- **Choice Stack:** A stack of choice points for backtracking. Each choice point records:
  - The register values needed to resume the alternative.
  - The current substitution.
  - The current control stack.
  - The union-find trail length.
  - The call level (typically the current length of the control stack).
- **Predicate Table & Index Table:** Structures mapping predicate names (and keys) to clause addresses.
- **Substitution:** A mapping (implicitly maintained via the union-find structure) that records variable bindings.
- **Union-Find Structure:** Implements unification using a trailing mechanism for efficient rollback.
- **Program Counter (PC):** An integer pointer into the program’s instruction list.

We denote the overall machine state as:

    S = (Registers, Control Stack, Environment Stack, Choice Stack, 
         Predicate Table, Index Table, Substitution, Union-Find, PC)

Each instruction I defines a state transition:

    S --[I]--> S'

---

## Instruction Semantics

Below is the specification of each instruction in the LAM instruction set.

### 1. PutConst { register, value }
- Precondition:
  - register < R   (where R is the number of registers)
- Effect:
  - Sets Registers[register] to Const(value).
  - Other machine state components remain unchanged.
  - The program counter (PC) is incremented normally.

---

### 2. PutVar { register, var_id, name }
- Precondition:
  - register < R.
  - var_id uniquely identifies the variable.
  - name is a human-readable identifier (used for debugging).
- Effect:
  - Sets Registers[register] to Var(var_id).
  - Updates the variable names mapping: variable_names[var_id] is set to name.
  - Other state components remain unchanged.

---

### 3. GetConst { register, value }
- Precondition:
  - register < R and Registers[register] is initialized.
  - The term in Registers[register] must be unifiable with Const(value).
- Effect:
  - Attempts to unify the term in Registers[register] with Const(value).
  - On success, variable bindings (via the union-find mechanism) are updated.
  - On failure, an error is returned (triggering backtracking if possible).
  - PC is incremented normally.

---

### 4. GetVar { register, var_id, name }
- Precondition:
  - register < R.
- Effect:
  - If Registers[register] is uninitialized, sets it to Var(var_id) and records variable_names[var_id] = name.
  - If the register holds a term, attempts to unify that term with Var(var_id), updating the union-find structure.
  - PC increments normally.

---

### 5. Call { predicate }
- Precondition:
  - predicate must exist either as a built-in or in the predicate table.
- Effect:
  - If the predicate is built-in:
      - Invokes the corresponding built-in function.
  - If the predicate is user-defined:
      1. Pushes a control frame onto the control stack (saving the current PC as the return address).
      2. If the predicate has more than one clause, saves a choice point recording the current change-trail and union-find-trail positions, the call level, and the predicate's clause list (shared, in source order). Register handles, control frames, and variable-scope bookkeeping are snapshotted; other reversible mutations use the trails. Single-clause predicates create no choice point.
      3. Sets the PC to the first clause address for predicate.

---

### 6. Proceed
- Precondition:
  - At least one frame exists in the control stack.
- Effect:
  - Pops the top frame from the control stack.
  - Sets the PC to the return PC stored in that frame.
  - Other state components remain unchanged.

---

### 7. Choice { alternative }
- Precondition:
  - alternative is a valid clause address.
- Effect:
  - Saves a choice point containing the current registers, substitution, control stack, union-find trail length, and call level, with the alternative clause address stored.
  - PC remains unchanged until a failure triggers backtracking.

---

### 8. Allocate { n }
- Precondition:
  - n >= 0 is the number of local variables required.
- Effect:
  - Pushes a new environment frame onto the environment stack with n uninitialized slots.
  - Other state components are unaffected.

---

### 9. Deallocate
- Precondition:
  - The environment stack is non-empty.
- Effect:
  - Pops the top environment frame from the environment stack.
  - Other state remains unchanged.

---

### Numeric domains and operation selection

Integers are bounded to `[-2^60, 2^60 - 1]`, represented as `i64`. Integer
intermediates are checked; overflow must not wrap or panic. Source parsers
reject out-of-range integer literals.

`IsTerm`, `Compare`, and arithmetic builtins additionally support finite
binary64 `Float` terms. `/` yields a float; `//` truncates integer division;
`div` floors integer division; `mod` has the divisor's sign; `rem` has the
dividend's sign. `MIN // -1` and negating `MIN` overflow; `MIN mod -1` and
`MIN rem -1` are zero. Integer division/remainder require integer operands.

Arithmetic comparison is numeric and permits mixed types; integer-to-float
rounding must not erase significant integer bits during comparison.
Unification remains type-sensitive: integer `1` does not unify with float
`1.0`. Floating-point terms reject NaN and infinity and canonicalize signed
zero for equality/hash consistency. Printing retains float syntax.

The program loader lowers eligible operations to tagged instructions. If a
program cannot be lowered, the original general instructions are retained.
This decision precedes execution. The driver never restarts a running program.
Language hosts supply meta-call behavior, exception policy, output and
nondeterministic callbacks. A bare LAM build requires no Prolog frontend.
Float term handling and fallback are covered by `test_iso_foundation`.

`ArithmeticIs` and the standalone register-expression evaluator remain
integer-only, including a truncating `/`. This is a separate operation
contract; the Prolog frontend does not emit it for Prolog arithmetic.

Arithmetic errors abort rather than backtrack. The exact ISO exception
representation and complete arithmetic-function set remain future work;
see [the conformance inventory](docs/ISO_CONFORMANCE.md). These are machine
capabilities, not a claim of complete ISO language conformance.

### 10. ArithmeticIs { target, expression }
- Precondition:
  - target < R.
  - The arithmetic expression is syntactically valid and any referenced registers are initialized.
- Effect:
  - Evaluates the arithmetic expression using the current register values.
  - Stores the result as Const(result) in Registers[target].
  - Other state components remain unchanged.

---

### 11. SetLocal { index, value }
- Precondition:
  - The environment stack is non-empty.
  - index is a valid index into the top environment frame.
- Effect:
  - Updates the current environment frame by setting the slot at position index to Some(value).
  - Other state components remain unchanged.

---

### 12. GetLocal { index, register }
- Precondition:
  - The environment stack is non-empty.
  - index is a valid index in the top environment frame.
  - register < R.
- Effect:
  - Retrieves the term from the top environment frame at position index.
  - If Registers[register] already holds a term, attempts to unify it with the retrieved term.
  - Otherwise, copies the term into Registers[register].
  - Other state components remain unchanged.

---

### 13. Fail
- Precondition:
  - There exists at least one choice point in the choice stack.
- Effect:
  - Triggers backtracking by popping the most recent choice point.
  - Restores machine state by unwinding the change trail and the union-find trail to the positions recorded in the choice point (registers, control stack, environment stack, and variable-base bookkeeping are all restored this way, in O(changes since the choice point)).
  - If alternative clause addresses remain, selects the next one in source order (keeping the choice point if further alternatives remain) and sets the PC accordingly.
  - For a boxed Prolog `clause/2` or `retract/1` choice point, alternatives are source clause addresses visible at invocation. Freshen each remaining clause in source order and unify it with the saved pattern. Undo partial bindings on mismatch. On success, resume the caller at the saved PC. A retraction removes the matched address from the current database if still present. Database updates survive backtracking and do not alter older snapshots.
  - If no choice point is available, returns a failure error. Both trails are cleared whenever the choice stack empties.

---

### 14. GetStructure { register, functor, arity }
- Precondition:
  - register < R and Registers[register] is initialized.
  - The term in the register is expected to be a compound term.
- Effect:
  - Resolves the term in Registers[register] through the union-find (so a variable bound to a compound term is seen as that compound term).
  - Checks if the resolved term is a compound term with functor equal to functor and exactly arity arguments.
  - Succeeds if the check passes; otherwise, it fails (triggering backtracking).
  - No change is made to the state on success.

---

### 15. IndexedCall { predicate, index_register }
- Precondition:
  - index_register < R and Registers[index_register] is initialized.
  - The term in Registers[index_register] is used as a key.
  - The predicate must have an index entry in the index table.
- Effect:
  - Looks up the list of clause addresses for predicate using the key from Registers[index_register].
  - If a matching clause address is found, saves a choice point (capturing the current state) and sets the PC to that clause address.
  - If no matching clause is found, the instruction fails.

---

### 16. MultiIndexedCall { predicate, index_registers }
- Precondition:
  - At least one index register is required. The parser rejects an empty list.
    A programmatically constructed empty list raises `InvalidControlState`.
  - Every register in index_registers is within bounds and initialized.
- Effect:
  - Constructs a composite key from the terms in the specified registers.
  - Looks up this key in the index table for predicate.
  - If matching clause addresses are found, saves a choice point and sets the PC to the first clause address.
  - Otherwise, the instruction fails.

---

### 17. TailCall { predicate }
- Precondition:
  - predicate must exist as a built-in or in the predicate table.
- Effect:
  - Environment Deallocation:
      - Pops the current environment frame if one exists (a tail call from a clause that never allocated an environment is legal).
  - Control Flow:
      - If predicate is built-in, invokes its function.
      - If predicate is user-defined and alternative clauses exist, saves a choice point; then sets the PC to the first clause address for predicate.
  - No new control frame is pushed; the tail call reuses the caller’s control frame.

---

### 18. AssertClause { predicate, address }
- Precondition:
  - predicate is provided as a string.
  - address is the code address of the new clause.
- Effect:
  - Appends address to the predicate table entry for predicate.
  - If an index entry exists for predicate, then for each key in that entry the new clause address is appended to the associated list.
  - Other state components remain unchanged.

---

### 19. RetractClause { predicate, address }
- Precondition:
  - predicate exists in the predicate table.
  - address is present in the predicate table for predicate.
- Effect:
  - Removes address from the predicate table entry for predicate.
  - Updates the index table by removing address from all keys associated with predicate.
  - If the clause address is not found, returns an error.
  - No other state is modified.

---

### 20. Cut
- Precondition:
  - The machine may have one or more choice points.
- Effect:
  - Truncates the choice stack to the boundary saved on entry to the current predicate, before that predicate's own alternatives are pushed. At top level the boundary is zero.
  - This removes alternatives created during the current invocation, while preserving alternatives from earlier calls even when they had the same control-stack depth. All instruction forms use this boundary; a tail transfer refreshes it for the callee.
  - Other state (registers, environment, etc.) remains unchanged.

---

### 21. BuildCompound { target, functor, arg_registers }
- Precondition:
  - target < R.
  - Every register in arg_registers is within bounds and holds an initialized term.
- Effect:
  - Reads the terms from the registers listed in arg_registers (in order).
  - Constructs a compound term: Compound(functor, args), where args is the vector of retrieved terms.
  - Stores the resulting compound term in Registers[target].
  - Other state remains unchanged.

---

### 22. PutStr { register, value }
- Precondition:
  - register < R.
- Effect:
  - Stores Str(value) in Registers[register].
  - Other state remains unchanged.

---

### 23. GetStr { register, value }
- Precondition:
  - register < R and Registers[register] is initialized.
- Effect:
  - Attempts to unify the term in Registers[register] with Str(value).
  - On success, updates the register with the resolved term.
  - On failure, returns an error (triggering backtracking if possible).

---

### 24. Move { src, dst }
- Precondition:
  - src < R and dst < R.
- Effect:
  - Copies the content of Registers[src] to Registers[dst].
  - Other state components remain unchanged.

---

### 25. EnterClause { nvars }
- Precondition:
  - None.
- Effect:
  - Begins a clause activation: pushes the current variable base onto the variable-base stack, sets the base to the fresh-variable counter, and advances the counter by nvars.
  - All variable ids in subsequent PutVar/GetVar/PutTerm/GetTerm instructions are interpreted as offsets against the current base, so each activation of a clause sees fresh variables (renaming apart). This is what makes recursive predicates sound.
  - Proceed (and TailCall) pop the variable-base stack, restoring the caller's base.

---

### 26. PutTerm { register, term }
- Precondition:
  - register < R.
- Effect:
  - Renames the variable offsets inside term against the current variable base and stores the resulting term in Registers[register].
  - Used to pass structured arguments (nested compounds, lists) at call sites.

---

### 27. GetTerm { register, term }
- Precondition:
  - register < R.
- Effect:
  - Renames the variable offsets inside term against the current variable base and unifies the result with the contents of Registers[register] (storing the renamed term directly if the register is empty).
  - Unification failure triggers backtracking.
  - Used to match structured arguments in clause heads.

---

### 28. Compare { op, lhs, rhs }
- Effect:
  - Evaluates both term expressions arithmetically (variables are clause-relative offsets; integers with `+`, `-`, `*`, `/`, `mod`) and succeeds iff the relation `op` (one of `<`, `>`, `=<`, `>=`, `=:=`, `=\=`) holds; otherwise fails (backtracks).
  - Operand expressions are compiled at load time; evaluation allocates nothing and touches no registers.

---

### 29. IsTerm { target, expr }
- Effect:
  - Evaluates `expr` arithmetically and unifies `target` (typically a clause variable) with the resulting integer constant.

---

### 30. ClauseHead { nvars, patterns }
- Effect:
  - Fused clause head: performs EnterClause { nvars }, then unifies argument register `i` with `patterns[i]` for each pattern, in place (patterns are not materialized; pattern variables bind directly to shared subterms of the register contents). An empty argument register receives the materialized pattern.
  - Any unification failure backtracks.

---

### 31. CallArgs { predicate, args }
- Effect:
  - Fused call: materializes each argument term into argument register `i`, then performs the Call protocol (builtin dispatch, or user-predicate transfer with clause indexing based on bound arguments and no choice point when at most one candidate remains).

---

### 32. TailCallArgs { predicate, args }
- Effect:
  - Last-call optimization: materializes the arguments, ends the current clause activation (restoring the caller's variable base), and transfers to the predicate WITHOUT pushing a control frame; the callee returns through the caller's frame. Deep determinate recursion therefore runs in constant control-stack space.
  - The compiler conservatively emits this only for targets defined in the same program that contain no cuts, including cuts nested in control constructs. The reused frame receives the callee's invocation boundary.

---

### 33. Halt
- Precondition:
  - None.
- Effect:
  - Stops execution by setting the PC to the end of the program.
  - No further instructions are executed.

---

### 34. Relative branches and scoped choice pruning

- `JumpRelative { offset }` (`JUMP_REL`) transfers to the next PC plus the signed offset.
- `ChoiceRelative { offset }` (`CHOICE_REL`) saves a normal backtracking choice whose alternative is the next PC plus the signed offset.
- Targets must be in `0..=code.len()`; an invalid target is a hard `InvalidControlState` error.
- `SaveChoice { var_id }` (`SAVE_CHOICE`) binds a compiler-reserved clause-relative variable to the current choice-stack length. The marker follows normal variable scoping and rollback.
- `CutTo { var_id }` (`CUT_TO`) truncates choices to that marker. A missing, noninteger, negative, or out-of-range marker is a hard `InvalidControlState` error.
- The Prolog compiler uses these primitives for disjunction, if-then-else, negation, and repeat. Condition and negation cuts are scoped; disjunction and then/else cuts retain the enclosing cut scope.
- Programs using these instructions retain the general instruction representation.

---

### 35. Prolog MetaCall { args }

- `META_CALL N, Term0, ..., TermN-1` accepts 1–8 terms: a closure followed by optional extra arguments. Variable offsets are relative to the current clause activation.
- The Prolog runtime resolves the closure, appends extra arguments, and dispatches by predicate name and arity. Registers grow when a runtime arity exceeds their current capacity.
- Control expressions lower to cached parameterized instruction templates. Runtime leaf values and variable IDs are not part of the cache key. New templates append code without moving existing addresses; a halt barrier preserves the original end of the program.
- Each control template receives a fresh clause activation and an invocation cut boundary. Control conversion uses bindings at meta-call entry. Still-unbound subgoals become opaque meta-calls; already-bound cuts retain the enclosing control scope. Cyclic control graphs are rejected as non-callable; their ISO behavior remains unaudited.
- `catch/3` establishes a handler on a wrapper frame. Its snapshot retains entry trail positions, registers, frames, variable scope, catcher, and recovery. Choice-point snapshots preserve the handler for redo; returning pops it from the active stack.
- `throw/1` raises `MachineError::Exception`. The runtime copies the thrown variable graph before unwinding, restores the handler's entry state, discards protected choices, and tries to unify the catcher. A failed match unwinds its partial bindings and continues outward; a successful match invokes recovery with an opaque cut scope.
- Trails remain live while any handler may need them, even with no ordinary choice points. Immediate rethrows dispatch iteratively rather than recursing on the host stack.
- Invalid meta-call terms and unbound throws produce structured Prolog errors. Other legacy VM errors have not yet been converted. No heap implementation is provided for this instruction.

---

## Built-in Predicates

The machine registers the following built-ins (callable via Call):

- `print`, `print_subst` — debugging output of registers / current bindings.
- `write` — prints the deep-resolved term in register 0 using Prolog surface syntax (lists as `[a, b|T]`, unbound variables as `_Gn`).
- `nl` — newline. `halt` — stops execution.
- `=` — unifies registers 0 and 1.
- `is` — evaluates the arithmetic term in register 1 (integers with `+`, `-`, `*`, `/`, `mod`) and unifies the result with register 0.
- `<`, `>`, `=<`, `>=`, `=:=`, `=\=` — evaluate registers 0 and 1 arithmetically and succeed or fail (failure backtracks).

---

## Invariants and Side Conditions

- **Register Bound Invariant:**  
  Every instruction that accesses a register must satisfy:  
  register < R.  
  The machine constructor sizes the register file to cover every register referenced by the loaded program, so this invariant holds by construction for static code.

- **Unification Invariant:**  
  For any two terms t1 and t2, if unification succeeds then there exists a substitution sigma such that:
  
      sigma(t1) = sigma(t2)
  
  The union-find mechanism (with trailing and rollback via undo_trail) guarantees this invariant.

- **Clause indexing**
  An index may reject only clauses whose heads cannot unify with the call. Bound arguments may select different indexes. Preserve variable-headed clauses, duplicates and source order. A single candidate needs no alternative.

- **Storage and backtracking**
  Clause offsets describe logical variables. A temporary register may hold a value when no continuation or retry needs that register. An escaping unbound variable must have stable, shared identity. Tagged execution saves argument cells and a continuation link, protects frames and rewinds the trail and heap on retry. General execution restores its saved state and trails. Both must restore observable bindings, alternatives and cut boundaries. Collection must preserve aliases and live rollback positions.

- **Optional runtime services**
  Positive set evaluation uses fixed rules and insertion-only facts. A round reads frozen tables. Its outputs become visible together after all consumers succeed. When multiple inputs have changed, a tuple combination belongs to its earliest changed position. A uniqueness proof applies only to the view from which it was derived. These transformations require pure set semantics.

  Finite-domain assignments reduce domains to arc consistency. A failed assignment restores the entry state. Undo of a successful branch restores the exact previous domain order and bindings. Arc consistency alone does not establish satisfiability.

- **Optimization equivalence**
  Transformations must preserve the complete ordered answer stream, side effects, exceptions, logical failure and termination behavior for supported modes. Never identify a benchmark algorithm or substitute its result. See [performance integrity](AGENTS.md#performance-integrity).

- **Failure vs. Error:**  
  Errors are partitioned into *logical failures* (unification failure, structure mismatch, missing matching clause, false arithmetic comparison) and *hard errors* (register out of bounds, uninitialized register, unknown predicate, arithmetic evaluation error). During `run`, logical failures trigger backtracking when a choice point exists; `Exception` errors search active handlers; other hard errors abort execution immediately.

- **Tail-Call Invariant:**  
  Executing a tail call deallocates the current environment frame, if any. That is, if epsilon is the current environment frame, then after a tail call epsilon is removed and the tail-called predicate reuses the caller’s control frame.

- **Dynamic Clause Management:**  
  Every clause asserted dynamically appears in the predicate table and, if applicable, in the index table. When a clause is retracted, it is removed from both.

---

## Further Notes

- **Extensibility:**  
  This instruction set is designed to be extended. Additional built-in predicates (such as those for arithmetic comparisons, list processing, or constraints) can be added following the same formal specification style.

- **Error Handling:**  
  When a precondition is violated (e.g., register out-of-bounds, uninitialized term, unification failure), the machine returns a corresponding error (a variant of MachineError). Such errors trigger backtracking when applicable.

- **Assumptions:**  
  The specification assumes that unification is implemented via a union-find mechanism with trailing, and that choice points capture a complete snapshot of the machine state for proper backtracking.

- **Rendering:**  
  This document uses plain text and ASCII notation for formulas. For a version with rendered math, consider using GitHub Pages with MathJax/KaTeX or converting this document to PDF.
