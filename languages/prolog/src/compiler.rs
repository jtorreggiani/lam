//! Lower source clauses into shared logic IR. User calls retain their
//! argument terms and opaque blocks preserve language-specific control.
//! ClauseHead matches positional registers with fresh clause-relative
//! variables. Each anonymous variable has its own offset.
//!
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
use crate::ast::{Clause, Term};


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
        Term::Atom(s) => MachineTerm::str(s.as_str()),
        Term::Number(n) => MachineTerm::Const(*n),
        Term::Float(n) => MachineTerm::Float(*n),
        Term::Var(name) => MachineTerm::Var(vars.id_for(name)),
        Term::Compound(f, args) => MachineTerm::Compound(
            f.as_str().into(),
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

/// Whether a compound goal has special meaning when lowering Prolog AST.
/// Other frontends can escape conflicting names before submitting clauses.
pub fn is_reserved_compound(name: &str, arity: usize) -> bool {
    crate::library::supported(name, arity)
        || (name == "call" && (1..=8).contains(&arity))
        || (name == "catch" && arity == 3)
        || (name == "throw" && arity == 1)
        || is_builtin(name, arity)
        || CmpOp::from_symbol(name).is_some()
        || matches!(name, "is" | "," | ";" | "->" | "\\+")
}

/// Returns the mangled target of a goal if it is a plain user-predicate
/// call (not a builtin, not a control construct, not arithmetic).
fn user_call_target(goal: &Term) -> Option<String> {
    match goal {
        Term::Atom(s) if s == "true" || s == "fail" || s == "false" || s == "!" || s == "repeat" => None,
        Term::Atom(s) if is_builtin(s, 0) || crate::library::supported(s, 0) => None,
        Term::Atom(s) => Some(mangle(s, 0)),
        Term::Compound(f, args) => {
            if is_reserved_compound(f, args.len()) {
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
        Term::Compound(f, args) if crate::library::supported(f, args.len()) => {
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
        Term::Atom(s) if crate::library::supported(s, 0) => {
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
    Ok(lam_compiler::assemble(compile_clauses(super::loader::load_text(program)?)?))
}

/// Compile a source file, resolving includes relative to each containing file.
pub fn compile_prolog_file(path: &std::path::Path) -> Result<(Vec<Instruction>, HashMap<String, Vec<usize>>), Box<dyn Error>> {
    Ok(lam_compiler::assemble(compile_clauses(super::loader::load_file(path)?)?))
}

/// Compile already-built AST clauses. Entry point for frontends (prolang)
/// that lower to the Prolog AST instead of Prolog source text.
pub fn compile_ast(clauses: Vec<Clause>) -> Result<(Vec<Instruction>, HashMap<String, Vec<usize>>), Box<dyn Error>> {
    Ok(lam_compiler::assemble(compile_clauses(clauses)?))
}

/// Compile AST clauses for immediate execution without a serialized image.
pub fn load_ast(clauses: Vec<Clause>) -> Result<crate::machine::Program<crate::Prolog>, Box<dyn Error>> {
    Ok(lam_compiler::load(compile_clauses(clauses)?))
}

/// Compile for immediate execution without retaining a serialized image.
pub fn load_prolog_file(path: &std::path::Path) -> Result<crate::machine::Program<crate::Prolog>, Box<dyn Error>> {
    let module = compile_clauses(super::loader::load_file(path)?)?;
    Ok(lam_compiler::load(module))
}

fn compile_clauses(clauses: Vec<Clause>) -> Result<lam_ir::Module, Box<dyn Error>> {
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
    // Clause blocks. Every clause starts with ClauseHead so its
    // variables are renamed apart per activation (recursion-safe).
    // ------------------------------------------------------------------
    use lam_ir::{Call, Goal, Module};
    declarations.extend(entry);
    let mut module = Module { entry: vec![Goal::Block(declarations)], clauses: Vec::with_capacity(clauses.len()) };
    let truth = MachineTerm::str("true");
    // Release parsed terms as their IR counterparts are built.
    for clause in clauses {
        let (head, body): (&Term, &[Term]) = match &clause {
            Clause::Fact { head } => (head, &[]),
            Clause::Rule { head, body } => (head, body.as_slice()),
            Clause::Directive { .. } | Clause::Declaration { .. } => continue,
        };
        vars.enter_clause();
        // Reflection and head matching share immutable patterns, including
        // the original offsets of anonymous variables.
        let source_head = to_machine_term(head, &mut vars);
        let (key, patterns) = match &source_head {
            MachineTerm::Str(name) => (mangle(name, 0), std::rc::Rc::from([])),
            MachineTerm::Compound(name, args) => (mangle(name, args.len()), args.clone()),
            _ => return Err(Box::from("Unsupported clause head type")),
        };
        let mut goals = Vec::with_capacity(body.len());
        for goal in body {
            if let Some(relation) = user_call_target(goal) {
                let args = match goal {
                    Term::Compound(_, args) => args.iter().map(|a| to_machine_term(a, &mut vars)).collect(),
                    _ => std::rc::Rc::from([]),
                };
                goals.push(Goal::Invoke(Call { relation, args }));
            } else {
                let mut block = Vec::new();
                compile_goal(&mut block, &mut vars, goal)?;
                goals.push(Goal::Block(block));
            }
        }
        let locals = vars.nvars();
        let source_body = if let Some(term) = body.iter().cloned().rev()
            .reduce(|tail,g| Term::Compound(",".into(),vec![g,tail])) {
            to_machine_term(&converted_clause_body(&term), &mut vars)
        } else {
            truth.clone()
        };
        module.clauses.push(lam_ir::Clause {
            head: Call { relation:key, args:patterns },
            locals, goals,
            needs_frame: body.iter().any(contains_cut),
            source: Some((source_head, source_body)),
        });
    }
    Ok(module)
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
