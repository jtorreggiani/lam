// src/prolog/compiler.rs
//! A minimal Prolog compiler that compiles a Prolog program (facts and rules)
//! into a LAM program.
//!
//! Compilation model:
//!
//! - Arguments are passed positionally in registers: argument `i` of a call
//!   goes in register `i`.
//! - A *call site* materializes its arguments with PUT instructions
//!   (`PutStr` / `PutConst` / `PutVar`) and then emits `Call`.
//! - A *clause head* consumes its arguments with GET instructions
//!   (`GetStr` / `GetConst` / `GetVar`), which unify against whatever the
//!   caller put in the argument registers. This is what makes calls like
//!   `parent(john, X)` actually bind `X` against the fact `parent(john, mary)`.
//! - Clause variables are compiled as *clause-relative offsets*; each clause
//!   starts with `EnterClause {{ nvars }}`, which allocates fresh runtime ids
//!   for them. This renames variables apart per activation, which is what
//!   makes recursive predicates work. `_` is always a fresh offset.
//! - Structured arguments (nested compounds, lists) are passed as literal
//!   terms via `PutTerm` / `GetTerm`, with unification doing the rest.
//! - User predicates are keyed as `name/arity` in the predicate table so that
//!   predicates with the same name but different arities do not collide.
//!   Built-in predicates (`write`, `nl`, `halt`, `=`, ...) keep their plain
//!   names.
//! - The program starts with a preamble that makes the emitted code fully
//!   self-contained: one `AssertClause` per clause registers the predicate
//!   table at runtime (so a compiled `.lam` file can be executed on a fresh
//!   machine), followed by `Call "main/0"` when the program defines `main/0`,
//!   and a `Halt`.
//!
//! Control constructs: `true` compiles to nothing, `fail`/`false` compile to
//! `Fail`, and `!` compiles to `Cut`. Arithmetic (`is/2`) and comparisons
//! (`<`, `>`, `=<`, `>=`, `=:=`, `=\=`) are ordinary builtin calls whose
//! argument terms are passed via registers 0 and 1.
//!
//! `?-` directives compile into the entry block: their goals run in order,
//! and each successful directive prints its variable bindings (`X = value`)
//! or `true` if it binds nothing.

use std::collections::HashMap;
use std::error::Error;
use crate::machine::core::is_builtin_name;
use crate::machine::instruction::Instruction;
use crate::machine::term::Term as MachineTerm;
use crate::prolog::ast::{Clause, Term};
use crate::prolog::parser::parse_program;

/// Allocates clause-relative variable offsets (0, 1, 2, ...), scoped by name.
/// At runtime, `EnterClause` turns offsets into fresh global ids per
/// activation.
struct VarAllocator {
    counter: usize,
    scope: HashMap<String, usize>,
    /// Named variables in first-occurrence order (for query binding output).
    order: Vec<(String, usize)>,
}

impl VarAllocator {
    fn new() -> Self {
        Self { counter: 0, scope: HashMap::new(), order: Vec::new() }
    }

    /// Begins a new clause scope: offsets restart at 0.
    fn enter_clause(&mut self) {
        self.scope.clear();
        self.order.clear();
        self.counter = 0;
    }

    /// Number of variable slots the current clause needs.
    fn nvars(&self) -> usize {
        self.counter
    }

    /// Returns the offset for `name` in the current clause, allocating if
    /// needed. The anonymous variable `_` always gets a fresh offset.
    fn id_for(&mut self, name: &str) -> usize {
        if name == "_" {
            let id = self.counter;
            self.counter += 1;
            return id;
        }
        if let Some(&id) = self.scope.get(name) {
            id
        } else {
            let id = self.counter;
            self.counter += 1;
            self.scope.insert(name.to_string(), id);
            self.order.push((name.to_string(), id));
            id
        }
    }
}

/// Converts a Prolog AST term into a machine term with clause-relative
/// variable offsets.
fn to_machine_term(term: &Term, vars: &mut VarAllocator) -> MachineTerm {
    match term {
        Term::Atom(s) => MachineTerm::Str(s.clone().into()),
        Term::Number(n) => MachineTerm::Const(*n),
        Term::Var(name) => MachineTerm::Var(vars.id_for(name)),
        Term::Compound(f, args) => MachineTerm::Compound(
            f.clone().into(),
            args.iter().map(|a| to_machine_term(a, vars)).collect(),
        ),
    }
}

/// Returns the predicate-table key for a user predicate.
fn mangle(name: &str, arity: usize) -> String {
    format!("{}/{}", name, arity)
}

/// Returns the name to use at a call site: builtins keep their plain name,
/// user predicates are keyed by name/arity.
fn call_target(name: &str, arity: usize) -> String {
    if is_builtin_name(name) {
        name.to_string()
    } else {
        mangle(name, arity)
    }
}

/// Emits a PUT instruction placing `arg` into `register`.
fn emit_put(
    block: &mut Vec<Instruction>,
    vars: &mut VarAllocator,
    register: usize,
    arg: &Term,
) -> Result<(), Box<dyn Error>> {
    match arg {
        Term::Atom(s) => block.push(Instruction::PutStr { register, value: s.clone() }),
        Term::Number(n) => block.push(Instruction::PutConst { register, value: *n }),
        Term::Var(name) => {
            let var_id = vars.id_for(name);
            block.push(Instruction::PutVar { register, var_id, name: name.clone() });
        },
        Term::Compound(_, _) => {
            let term = to_machine_term(arg, vars);
            block.push(Instruction::PutTerm { register, term });
        },
    }
    Ok(())
}

/// Emits a GET instruction unifying `register` with `arg` (head argument).
fn emit_get(
    block: &mut Vec<Instruction>,
    vars: &mut VarAllocator,
    register: usize,
    arg: &Term,
) -> Result<(), Box<dyn Error>> {
    match arg {
        Term::Atom(s) => block.push(Instruction::GetStr { register, value: s.clone() }),
        Term::Number(n) => block.push(Instruction::GetConst { register, value: *n }),
        Term::Var(name) => {
            let var_id = vars.id_for(name);
            block.push(Instruction::GetVar { register, var_id, name: name.clone() });
        },
        Term::Compound(_, _) => {
            let term = to_machine_term(arg, vars);
            block.push(Instruction::GetTerm { register, term });
        },
    }
    Ok(())
}

/// Compiles one body goal into `block`.
fn compile_goal(
    block: &mut Vec<Instruction>,
    vars: &mut VarAllocator,
    goal: &Term,
) -> Result<(), Box<dyn Error>> {
    match goal {
        // Control constructs.
        Term::Atom(s) if s == "true" => {},
        Term::Atom(s) if s == "fail" || s == "false" => block.push(Instruction::Fail),
        Term::Atom(s) if s == "!" => block.push(Instruction::Cut),
        // Zero-arity goal: builtin or user predicate.
        Term::Atom(s) => block.push(Instruction::Call { predicate: call_target(s, 0) }),
        // Any compound goal: place arguments positionally, then call.
        // This covers `=`/2 (registers 0 and 1 feed the builtin) and
        // `write`/1 (register 0 feeds the builtin) with no special cases.
        Term::Compound(functor, args) => {
            for (i, arg) in args.iter().enumerate() {
                emit_put(block, vars, i, arg)?;
            }
            block.push(Instruction::Call { predicate: call_target(functor, args.len()) });
        },
        Term::Var(_) => return Err(Box::from("Variable goals (call/1) are not supported yet")),
        Term::Number(_) => return Err(Box::from("A number is not a callable goal")),
    }
    Ok(())
}

/// Compiles a Prolog program (facts, rules, and directives) into a LAM
/// program. Returns a tuple of (compiled instructions, predicate table).
///
/// The predicate table maps each predicate key (`name/arity`) to the list of
/// starting addresses of its clauses, in source order.
pub fn compile_prolog(
    program: &str,
) -> Result<(Vec<Instruction>, HashMap<String, Vec<usize>>), Box<dyn Error>> {
    let clauses = parse_program(program)
        .map_err(|e| Box::<dyn Error>::from(format!("Parse error: {:?}", e)))?;

    let mut vars = VarAllocator::new();

    let has_main = clauses.iter().any(|clause| {
        let head = match clause {
            Clause::Fact { head } => head,
            Clause::Rule { head, .. } => head,
            Clause::Directive { .. } => return false,
        };
        matches!(head, Term::Atom(s) if s == "main")
    });

    // ------------------------------------------------------------------
    // Entry block: all `?-` directives in source order (with binding
    // output), or `Call main/0` when the program defines main/0 instead.
    // Top-level query variables share one scope (base 0 at runtime).
    // ------------------------------------------------------------------
    let mut entry = Vec::new();
    vars.enter_clause();
    for clause in &clauses {
        if let Clause::Directive { goals } = clause {
            let before = vars.order.len();
            for goal in goals {
                compile_goal(&mut entry, &mut vars, goal)?;
            }
            // Print this directive's bindings: "X = value" per variable, or
            // "true" if the query introduced no named variables.
            let bindings: Vec<(String, usize)> = vars.order[before..].to_vec();
            if bindings.is_empty() {
                entry.push(Instruction::PutStr { register: 0, value: "true".to_string() });
                entry.push(Instruction::Call { predicate: "write".to_string() });
                entry.push(Instruction::Call { predicate: "nl".to_string() });
            } else {
                for (name, offset) in bindings {
                    entry.push(Instruction::PutStr { register: 0, value: format!("{} = ", name) });
                    entry.push(Instruction::Call { predicate: "write".to_string() });
                    entry.push(Instruction::PutVar { register: 0, var_id: offset, name });
                    entry.push(Instruction::Call { predicate: "write".to_string() });
                    entry.push(Instruction::Call { predicate: "nl".to_string() });
                }
            }
        }
    }
    let has_directives = !entry.is_empty()
        || clauses.iter().any(|c| matches!(c, Clause::Directive { .. }));
    if !has_directives && has_main {
        entry.push(Instruction::Call { predicate: mangle("main", 0) });
    }

    // ------------------------------------------------------------------
    // Clause blocks. Every clause starts with EnterClause {{ nvars }} so its
    // variables are renamed apart per activation (recursion-safe).
    // ------------------------------------------------------------------
    let mut body_code = Vec::new();
    // (predicate key, clause address relative to the start of the clause code)
    let mut clause_entries: Vec<(String, usize)> = Vec::new();

    for clause in &clauses {
        let (head, body): (&Term, &[Term]) = match clause {
            Clause::Fact { head } => (head, &[]),
            Clause::Rule { head, body } => (head, body.as_slice()),
            Clause::Directive { .. } => continue,
        };
        vars.enter_clause();
        let addr = body_code.len();

        let mut cblock = Vec::new();
        // Compile the head: unify argument registers with the head arguments.
        let key = match head {
            Term::Atom(s) => mangle(s, 0),
            Term::Compound(functor, args) => {
                for (i, arg) in args.iter().enumerate() {
                    emit_get(&mut cblock, &mut vars, i, arg)?;
                }
                mangle(functor, args.len())
            },
            _ => return Err(Box::from("Unsupported clause head type")),
        };
        // Compile the body goals.
        for goal in body {
            compile_goal(&mut cblock, &mut vars, goal)?;
        }

        body_code.push(Instruction::EnterClause { nvars: vars.nvars() });
        body_code.extend(cblock);
        body_code.push(Instruction::Proceed);
        clause_entries.push((key, addr));
    }

    // ------------------------------------------------------------------
    // Assemble: asserts (self-registering predicate table), entry code,
    // Halt, then the clause code. Clause addresses are offset accordingly.
    // ------------------------------------------------------------------
    let preamble_len = clause_entries.len() + entry.len() + 1; // +1 for Halt
    let mut instructions = Vec::with_capacity(preamble_len + body_code.len());
    let mut predicate_table: HashMap<String, Vec<usize>> = HashMap::new();
    for (key, rel_addr) in &clause_entries {
        let address = preamble_len + rel_addr;
        instructions.push(Instruction::AssertClause { predicate: key.clone(), address });
        predicate_table.entry(key.clone()).or_insert_with(Vec::new).push(address);
    }
    instructions.extend(entry);
    instructions.push(Instruction::Halt);
    instructions.extend(body_code);

    Ok((instructions, predicate_table))
}
