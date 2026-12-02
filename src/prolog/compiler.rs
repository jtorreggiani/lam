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
//! The last body goal of a clause compiles to `TailCallArgs` (last-call
//! optimization) when its target predicate is defined in this program and is
//! cut-free (a conservative optimization policy). Invocation boundaries,
//! rather than stack depths, define cut scope.
//!
//! Control constructs: `true` compiles to nothing, `fail`/`false` compile to
//! `Fail`, and `!` compiles to `Cut`. Arithmetic (`is/2`) and comparisons
//! (`<`, `>`, `=<`, `>=`, `=:=`, `=\=`) use dedicated typed term instructions;
//! other builtins receive arguments through registers. Static control trees
//! use relative branches; variable goals, call/1–8, catch/3, and throw/1 use
//! the Prolog runtime's MetaCall instruction.
//!
//! `?-` directives compile into the entry block: their goals run in order,
//! and each successful directive prints its variable bindings (`X = value`)
//! or `true` if it binds nothing.

use std::collections::HashMap;
use std::error::Error;

use crate::machine::instruction::{CmpOp, Instruction};
use crate::machine::term::Term as MachineTerm;
use crate::prolog::ast::{Clause, Term};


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
        Term::Float(n) => MachineTerm::Float(*n),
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

/// Arity is part of a predicate identity, including builtin identities.
fn is_builtin(name: &str, arity: usize) -> bool {
    match name {
        "write" | "var" | "nonvar" | "integer" | "float" | "number" | "atom" | "atomic" | "compound" | "callable" => arity == 1,
        "nl" | "halt" | "print" | "print_subst" => arity == 0,
        "=" | "is" | "<" | ">" | "=<" | ">=" | "=:=" | "=\\=" => arity == 2,
        _ => false,
    }
}

/// Returns the name to use at a call site: builtins keep their plain name,
/// user predicates are keyed by name/arity.
pub(crate) fn call_target(name: &str, arity: usize) -> String {
    if is_builtin(name, arity) {
        name.to_string()
    } else {
        mangle(name, arity)
    }
}

/// Returns the mangled target of a goal if it is a plain user-predicate
/// call (not a builtin, not a control construct, not arithmetic).
fn user_call_target(goal: &Term) -> Option<String> {
    match goal {
        Term::Atom(s) if s == "true" || s == "fail" || s == "false" || s == "!" || s == "repeat" => None,
        Term::Atom(s) if is_builtin(s, 0) || crate::prolog::library::supported(s, 0) => None,
        Term::Atom(s) => Some(mangle(s, 0)),
        Term::Compound(f, args) => {
            if crate::prolog::library::supported(f,args.len()) || ((f == "call" && (1..=8).contains(&args.len())) || (f == "catch" && args.len() == 3) || (f == "throw" && args.len() == 1)) || is_builtin(f, args.len()) || CmpOp::from_symbol(f).is_some() || matches!(f.as_str(), "is" | "," | ";" | "->" | "\\+") {
                None
            } else {
                Some(mangle(f, args.len()))
            }
        },
        _ => None,
    }
}

/// Patch an instruction-local relative branch after its destination is known.
fn branch_to(block: &mut [Instruction], from: usize, to: usize) {
    let offset = to as isize - from as isize - 1;
    match &mut block[from] {
        Instruction::JumpRelative { offset: o } | Instruction::ChoiceRelative { offset: o } => *o = offset,
        _ => unreachable!("compiler branch patch"),
    }
}
fn compile_goal(block: &mut Vec<Instruction>, vars: &mut VarAllocator, goal: &Term) -> Result<(), Box<dyn Error>> {
    compile_scoped_goal(block, vars, goal, None)
}
/// A cut inside a condition or negation may prune only that goal's choices.
fn compile_condition(block: &mut Vec<Instruction>, vars: &mut VarAllocator, cond: &Term, yes: &Term, no: &Term, cut_scope: Option<usize>) -> Result<(), Box<dyn Error>> {
    let before = vars.id_for("_");
    let inner = vars.id_for("_");
    block.push(Instruction::SaveChoice { var_id: before });
    let alternative = block.len();
    block.push(Instruction::ChoiceRelative { offset: 0 });
    block.push(Instruction::SaveChoice { var_id: inner });
    compile_scoped_goal(block, vars, cond, Some(inner))?;
    block.push(Instruction::CutTo { var_id: before });
    compile_scoped_goal(block, vars, yes, cut_scope)?;
    let done = block.len();
    block.push(Instruction::JumpRelative { offset: 0 });
    let else_start = block.len();
    branch_to(block, alternative, else_start);
    compile_scoped_goal(block, vars, no, cut_scope)?;
    let end = block.len();
    branch_to(block, done, end);
    Ok(())
}
fn contains_cut(term: &Term) -> bool {
    match term {
        Term::Atom(s) => s == "!",
        Term::Compound(_, args) => args.iter().any(contains_cut),
        _ => false,
    }
}

/// Compiles one body goal into `block`.
fn compile_scoped_goal(
    block: &mut Vec<Instruction>,
    vars: &mut VarAllocator,
    goal: &Term,
    cut_scope: Option<usize>,
) -> Result<(), Box<dyn Error>> {
    match goal {
        Term::Compound(f, args) if f == "call" && (1..=8).contains(&args.len()) => {
            block.push(Instruction::MetaCall { args: args.iter().map(|a| to_machine_term(a, vars)).collect() });
        },
        Term::Compound(f, args) if (f == "catch" && args.len() == 3) || (f == "throw" && args.len() == 1) => {
            block.push(Instruction::MetaCall { args: vec![to_machine_term(goal, vars)].into() });
        },
        Term::Compound(f, args) if crate::prolog::library::supported(f, args.len()) => {
            block.push(Instruction::MetaCall { args: vec![to_machine_term(goal, vars)].into() });
        },
        // Control constructs.
        Term::Atom(s) if s == "true" => {},
        Term::Atom(s) if s == "fail" || s == "false" => block.push(Instruction::Fail),
        Term::Atom(s) if s == "!" => block.push(match cut_scope {
            Some(var_id) => Instruction::CutTo { var_id }, None => Instruction::Cut,
        }),
        Term::Atom(s) if s == "repeat" => block.push(Instruction::ChoiceRelative { offset: -1 }),
        Term::Compound(f, args) if f == "," && args.len() == 2 => {
            for arg in args { compile_scoped_goal(block, vars, arg, cut_scope)?; }
        },
        Term::Compound(f, args) if f == ";" && args.len() == 2 => {
            if let Term::Compound(if_op, condition) = &args[0] {
                if if_op == "->" && condition.len() == 2 {
                    return compile_condition(block, vars, &condition[0], &condition[1], &args[1], cut_scope);
                }
            }
            let alternative = block.len();
            block.push(Instruction::ChoiceRelative { offset: 0 });
            compile_scoped_goal(block, vars, &args[0], cut_scope)?;
            let done = block.len();
            block.push(Instruction::JumpRelative { offset: 0 });
            let else_start = block.len();
            branch_to(block, alternative, else_start);
            compile_scoped_goal(block, vars, &args[1], cut_scope)?;
            let end = block.len();
            branch_to(block, done, end);
        },
        Term::Compound(f, args) if f == "->" && args.len() == 2 => {
            compile_condition(block, vars, &args[0], &args[1], &Term::Atom("fail".into()), cut_scope)?;
        },
        Term::Compound(f, args) if f == "\\+" && args.len() == 1 => {
            // Negation is an opaque condition with inverted outcomes.
            compile_condition(block, vars, &args[0], &Term::Atom("fail".into()), &Term::Atom("true".into()), cut_scope)?;
        },
        Term::Atom(s) if crate::prolog::library::supported(s, 0) => {
            block.push(Instruction::MetaCall { args: vec![to_machine_term(goal, vars)].into() });
        },
        // Zero-arity goal: builtin or user predicate.
        Term::Atom(s) => block.push(Instruction::Call { predicate: call_target(s, 0) }),
        // `=` stays on the two-register builtin protocol via a fused call.
        // Arithmetic comparisons compile to a single Compare instruction
        // (no register traffic, no call dispatch).
        Term::Compound(functor, args)
            if args.len() == 2 && CmpOp::from_symbol(functor).is_some() =>
        {
            let op = CmpOp::from_symbol(functor).unwrap();
            let lhs = to_machine_term(&args[0], vars);
            let rhs = to_machine_term(&args[1], vars);
            block.push(Instruction::Compare { op, lhs, rhs });
        },
        // `is/2` compiles to a single IsTerm instruction.
        Term::Compound(functor, args) if functor == "is" && args.len() == 2 => {
            let target = to_machine_term(&args[0], vars);
            let expr = to_machine_term(&args[1], vars);
            block.push(Instruction::IsTerm { target, expr });
        },
        // Any compound goal compiles to one fused CallArgs instruction:
        // argument materialization and the call in a single dispatch. This
        // covers `=`/2 (registers 0 and 1 feed the builtin) and `write`/1
        // (register 0 feeds the builtin) with no special cases.
        Term::Compound(functor, args) => {
            let machine_args: Vec<MachineTerm> =
                args.iter().map(|a| to_machine_term(a, vars)).collect();
            block.push(Instruction::CallArgs {
                predicate: call_target(functor, args.len()),
                args: machine_args.into(),
            });
        },
        Term::Var(_) => block.push(Instruction::MetaCall { args: vec![to_machine_term(goal, vars)].into() }),
        Term::Number(_) | Term::Float(_) => return Err(Box::from("A number is not a callable goal")),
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
    compile_clauses(super::loader::load_text(program)?)
}

/// Compile a source file, resolving includes relative to each containing file.
pub fn compile_prolog_file(path: &std::path::Path) -> Result<(Vec<Instruction>, HashMap<String, Vec<usize>>), Box<dyn Error>> {
    compile_clauses(super::loader::load_file(path)?)
}

fn compile_clauses(clauses: Vec<Clause>) -> Result<(Vec<Instruction>, HashMap<String, Vec<usize>>), Box<dyn Error>> {
    let mut vars = VarAllocator::new();

    let has_main = clauses.iter().any(|clause| {
        let head = match clause {
            Clause::Fact { head } => head,
            Clause::Rule { head, .. } => head,
            Clause::Directive { .. } | Clause::Declaration { .. } => return false,
        };
        matches!(head, Term::Atom(s) if s == "main")
    });

    // ------------------------------------------------------------------
    // Entry block: all `?-` directives in source order (with binding
    // output), or `Call main/0` when the program defines main/0 instead.
    // Each query has its own names and fresh offsets (base 0 at runtime).
    // ------------------------------------------------------------------
    let mut declarations=Vec::new();
    let mut initializers=Vec::new();
    vars.enter_clause();
    for clause in &clauses {if let Clause::Declaration {goal}=clause {
        vars.scope.clear();vars.order.clear();
        let target=if matches!(goal,Term::Compound(f,a) if f=="initialization"&&a.len()==1){&mut initializers}else{&mut declarations};
        compile_goal(target,&mut vars,goal)?;
    }}
    declarations.extend(initializers);
    let mut entry = Vec::new();
    for clause in &clauses {
        if let Clause::Directive { goals } = clause {
            vars.scope.clear();
            vars.order.clear();
            let before = vars.order.len();
            for goal in goals {
                compile_goal(&mut entry, &mut vars, goal)?;
            }
            // Batch queries return their first answer independently. Do not
            // let a later query retry a previous query's alternatives.
            entry.push(Instruction::Cut);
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
    let mut sources=Vec::new();

    // Which predicates are defined here, and which contain cuts (those are
    // not safe tail-call targets; see module docs).
    let mut defined: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut has_cut: std::collections::HashSet<String> = std::collections::HashSet::new();
    for clause in &clauses {
        let (head, body): (&Term, &[Term]) = match clause {
            Clause::Fact { head } => (head, &[]),
            Clause::Rule { head, body } => (head, body.as_slice()),
            Clause::Directive { .. } | Clause::Declaration { .. } => continue,
        };
        let key = match head {
            Term::Atom(s) => mangle(s, 0),
            Term::Compound(f, args) => mangle(f, args.len()),
            _ => continue,
        };
        defined.insert(key.clone());
        if body.iter().any(contains_cut) {
            has_cut.insert(key);
        }
    }

    for clause in &clauses {
        let (head, body): (&Term, &[Term]) = match clause {
            Clause::Fact { head } => (head, &[]),
            Clause::Rule { head, body } => (head, body.as_slice()),
            Clause::Directive { .. } | Clause::Declaration { .. } => continue,
        };
        vars.enter_clause();
        let addr = body_code.len();

        let mut cblock = Vec::new();
        // Compile the head patterns (unified against the argument registers
        // by the fused ClauseHead instruction).
        let (key, patterns) = match head {
            Term::Atom(s) => (mangle(s, 0), Vec::new()),
            Term::Compound(functor, args) => {
                let patterns: Vec<MachineTerm> =
                    args.iter().map(|a| to_machine_term(a, &mut vars)).collect();
                (mangle(functor, args.len()), patterns)
            },
            _ => return Err(Box::from("Unsupported clause head type")),
        };
        // Compile the body goals; the last goal becomes a tail call when
        // its target is a cut-free predicate defined in this program.
        let mut tail_called = false;
        for (gi, goal) in body.iter().enumerate() {
            let is_last = gi + 1 == body.len();
            if is_last {
                if let Some(target) = user_call_target(goal) {
                    if defined.contains(&target) && !has_cut.contains(&target) {
                        let args: Vec<MachineTerm> = match goal {
                            Term::Compound(_, gargs) =>
                                gargs.iter().map(|a| to_machine_term(a, &mut vars)).collect(),
                            _ => Vec::new(),
                        };
                        cblock.push(Instruction::TailCallArgs { predicate: target, args: args.into() });
                        tail_called = true;
                        continue;
                    }
                }
            }
            compile_goal(&mut cblock, &mut vars, goal)?;
        }

        body_code.push(Instruction::ClauseHead { nvars: vars.nvars(), patterns: patterns.into() });
        body_code.extend(cblock);
        if !tail_called {
            body_code.push(Instruction::Proceed);
        }
        let source_head=to_machine_term(head,&mut vars);
        let body_term=body.iter().cloned().rev().reduce(|tail,g| Term::Compound(",".into(),vec![g,tail])).unwrap_or(Term::Atom("true".into()));
        let source_body=to_machine_term(&converted_clause_body(&body_term),&mut vars);
        sources.push((source_head,source_body));
        clause_entries.push((key, addr));
    }

    // ------------------------------------------------------------------
    // Assemble: asserts (self-registering predicate table), entry code,
    // Halt, then the clause code. Clause addresses are offset accordingly.
    // ------------------------------------------------------------------
    let preamble_len = 2*clause_entries.len() + declarations.len() + entry.len() + 1; // +1 for Halt
    let mut instructions = Vec::with_capacity(preamble_len + body_code.len());
    let mut predicate_table: HashMap<String, Vec<usize>> = HashMap::new();
    for ((key, rel_addr),(head,body)) in clause_entries.iter().zip(sources) {
        let address = preamble_len + rel_addr;
        instructions.push(Instruction::AssertClause { predicate: key.clone(), address });
        instructions.push(Instruction::ClauseInfo {address,head,body});
        predicate_table.entry(key.clone()).or_insert_with(Vec::new).push(address);
    }
    instructions.extend(declarations);
    instructions.extend(entry);
    instructions.push(Instruction::Halt);
    instructions.extend(body_code);

    Ok((instructions, predicate_table))
}

/// Compile a control skeleton whose leaves are parameters, not embedded data.
/// Runtime calls reuse the resulting code across bindings and literal values.
pub(crate) fn compile_meta_template(goal: &Term, leaves: usize) -> Result<Vec<Instruction>, Box<dyn Error>> {
    let mut vars = VarAllocator::new();
    let patterns: Vec<_> = (0..leaves)
        .map(|i| MachineTerm::Var(vars.id_for(&format!("Meta{i}"))))
        .collect();
    let mut body = Vec::new();
    compile_goal(&mut body, &mut vars, goal)?;
    let mut code = vec![Instruction::ClauseHead { nvars: vars.nvars(), patterns: patterns.into() }];
    code.extend(body);
    code.push(Instruction::Proceed);
    Ok(code)
}

// Clause inspection exposes the converted body, including variable goals as
// call/1. Arguments to ordinary predicates (including call/1) remain opaque.
fn converted_clause_body(term: &Term) -> Term {
    match term {
        Term::Var(_) => Term::Compound("call".into(), vec![term.clone()]),
        Term::Compound(f, args) if args.len() == 2 && matches!(f.as_str(), "," | ";" | "->") =>
            Term::Compound(f.clone(), args.iter().map(converted_clause_body).collect()),
        _ => term.clone(),
    }
}

pub(crate) fn compile_runtime_clause(head:&Term, body:&Term)->Result<(String,Vec<Instruction>,MachineTerm,MachineTerm),Box<dyn Error>> {
    let mut vars=VarAllocator::new();
    let (key,patterns)=match head {Term::Atom(s)=>(mangle(s,0),vec![]),Term::Compound(f,args)=>(mangle(f,args.len()),args.iter().map(|t|to_machine_term(t,&mut vars)).collect()),_=>return Err("Invalid clause head".into())};
    let source_head=to_machine_term(head,&mut vars);let source_body=to_machine_term(&converted_clause_body(body),&mut vars);
    let mut instructions=Vec::new();compile_goal(&mut instructions,&mut vars,body)?;
    instructions.insert(0,Instruction::ClauseHead{nvars:vars.nvars(),patterns:patterns.into()});instructions.push(Instruction::Proceed);
    Ok((key,instructions,source_head,source_body))
}
