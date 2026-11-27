// src/machine/core.rs
//! Core implementation of the LAM abstract machine.

use std::collections::HashMap;
use std::rc::Rc;
use log::debug;
use rustc_hash::FxBuildHasher;

/// Hash map with a fast non-cryptographic hasher for the machine's hot
/// lookup tables (predicate names, builtins, variable names).
pub type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;

use crate::machine::choice_point::ChoicePoint;
use crate::machine::instruction::CmpOp;
use crate::machine::error_handling::MachineError;
use crate::machine::frame::Frame;
use crate::machine::instruction::Instruction;
use crate::machine::term::Term;
use crate::machine::unification::UnionFind;

/// The built–in predicate function type.
pub type BuiltinPredicate = fn(&mut Machine) -> Result<(), MachineError>;

/// A compiled arithmetic expression: `Compare`/`IsTerm` operands are
/// translated into this form at load time so evaluation performs no functor
/// string matching and no term-tree walking.
#[derive(Debug, Clone)]
pub(crate) enum CExpr {
    Const(i32),
    /// Clause-relative variable offset.
    Var(usize),
    Add(Box<CExpr>, Box<CExpr>),
    Sub(Box<CExpr>, Box<CExpr>),
    Mul(Box<CExpr>, Box<CExpr>),
    Div(Box<CExpr>, Box<CExpr>),
    Mod(Box<CExpr>, Box<CExpr>),
    Neg(Box<CExpr>),
    /// Shape not recognized at load time: evaluate the original term.
    Opaque,
}

/// Per-pc compiled arithmetic for Compare / IsTerm instructions.
#[derive(Debug, Clone)]
pub(crate) enum ArithSlot {
    Cmp(CExpr, CExpr),
    Is(CExpr),
}

fn compile_cexpr(term: &Term) -> CExpr {
    match term {
        Term::Const(n) => CExpr::Const(*n),
        Term::Var(off) => CExpr::Var(*off),
        Term::Compound(op, args) if args.len() == 2 => {
            let a = Box::new(compile_cexpr(&args[0]));
            let b = Box::new(compile_cexpr(&args[1]));
            match &**op {
                "+" => CExpr::Add(a, b),
                "-" => CExpr::Sub(a, b),
                "*" => CExpr::Mul(a, b),
                "/" => CExpr::Div(a, b),
                "mod" => CExpr::Mod(a, b),
                _ => CExpr::Opaque,
            }
        },
        Term::Compound(op, args) if args.len() == 1 && &**op == "-" => {
            CExpr::Neg(Box::new(compile_cexpr(&args[0])))
        },
        _ => CExpr::Opaque,
    }
}

/// Resolved destination of a call instruction.
pub(crate) enum CallTarget {
    Builtin(BuiltinPredicate),
    Pred(Rc<Vec<usize>>, Rc<Vec<ClauseTag>>, usize),
    Err(MachineError),
}

/// Cached call resolution for one call site, valid while `call_gen` matches.
#[derive(Debug)]
pub(crate) struct CallSlot {
    pub gen: u64,
    pub builtin: Option<BuiltinPredicate>,
    pub clauses: Rc<Vec<usize>>,
    pub tags: Rc<Vec<ClauseTag>>,
    pub width: usize,
}

/// A predicate's clauses plus their first-argument index tags.
#[derive(Debug, Clone)]
pub struct PredEntry {
    /// Clause addresses in source order (shared with choice points).
    pub clauses: Rc<Vec<usize>>,
    /// First-argument tag per clause, aligned with `clauses`.
    pub tags: Rc<Vec<ClauseTag>>,
    /// Number of argument registers a retry needs restored: the maximum
    /// head arity across clauses (usize::MAX when a clause's head form is
    /// not a fused ClauseHead, i.e. unknown).
    pub width: usize,
}

/// Shape of a clause head's first argument, used for first-argument
/// indexing: a call whose first argument cannot match a clause's tag skips
/// that clause without attempting head unification. `Any` matches everything
/// (variable heads, zero-arity predicates, unrecognized layouts).
#[derive(Debug, Clone, PartialEq)]
pub enum ClauseTag {
    Any,
    Str(std::rc::Rc<str>),
    Const(i32),
    Struct(std::rc::Rc<str>, usize),
}

impl ClauseTag {
    /// Whether a clause with this tag can match the given (resolved) first
    /// call argument. `None` means the argument is unbound or absent.
    #[inline]
    pub fn matches(&self, arg: Option<&Term>) -> bool {
        match (self, arg) {
            (ClauseTag::Any, _) => true,
            (_, None) => true,
            (_, Some(Term::Var(_))) => true,
            (ClauseTag::Str(s), Some(Term::Str(t))) => s == t,
            (ClauseTag::Const(n), Some(Term::Const(m))) => n == m,
            (ClauseTag::Struct(f, a), Some(Term::Compound(g, args))) => f == g && *a == args.len(),
            _ => false,
        }
    }
}

/// A reversible mutation of machine state, recorded on the change trail while
/// at least one choice point exists. Backtracking undoes entries in reverse
/// order, which restores registers, the control stack, the environment stack,
/// and the variable-base bookkeeping without ever snapshotting them.
#[derive(Debug)]
pub enum Change {
    /// An environment was pushed.
    EnvPushed,
    /// An environment was popped (moved here).
    EnvPopped { env: Vec<Option<Term>> },
    /// A slot of the top environment was overwritten.
    LocalWrite { index: usize, old: Option<Term> },
}

/// The LAM abstract machine.
#[derive(Debug)]
pub struct Machine {
    /// Registers.
    pub registers: Vec<Option<Term>>,
    /// Program (list of instructions).
    pub code: Vec<Instruction>,
    /// Program counter.
    pub pc: usize,
    /// Current substitution.
    pub substitution: HashMap<usize, Term>,
    /// Control stack for call/return.
    pub control_stack: Vec<Frame>,
    /// Predicate table mapping names to clause addresses. The clause list is
    /// reference-counted so choice points can share it without allocating;
    /// first-argument tags are kept alongside, computed on registration.
    pub predicate_table: FxHashMap<String, PredEntry>,
    /// Choice stack for backtracking (each choice point is boxed).
    pub choice_stack: Vec<Box<ChoicePoint>>,
    /// Environment stack.
    pub environment_stack: Vec<Vec<Option<Term>>>,
    /// Index table for clause indexing.
    pub index_table: FxHashMap<String, FxHashMap<Vec<Term>, Vec<usize>>>,
    /// Mapping from variable IDs to names.
    pub variable_names: FxHashMap<usize, String>,
    /// Union–find structure for unification.
    pub uf: UnionFind,
    /// Change trail for backtracking (see [`Change`]). Only written while a
    /// choice point exists; cleared whenever the choice stack empties.
    pub change_trail: Vec<Change>,
    /// Compiled arithmetic per pc (see [`ArithSlot`]); built at load time.
    pub(crate) arith_cache: Vec<Option<ArithSlot>>,
    /// Lazily-filled per-pc call resolution cache (CallArgs/TailCallArgs).
    pub(crate) call_cache: Vec<Option<CallSlot>>,
    /// Bumped whenever the predicate table changes; invalidates `call_cache`.
    pub(crate) call_gen: u64,
    /// Recycled choice-point boxes. `clone_from` into a pooled box reuses
    /// its vector capacities, so steady-state choice point creation does not
    /// allocate.
    pub cp_pool: Vec<Box<ChoicePoint>>,
    /// Current clause-activation variable base (0 at top level).
    pub var_base: usize,
    /// Saved variable bases of enclosing clause activations.
    pub var_base_stack: Vec<usize>,
    /// Next fresh variable id (advanced by EnterClause).
    pub next_var: usize,
    /// If true, the machine will trace execution.
    pub verbose: bool,
    /// Built–in predicates.
    pub builtins: FxHashMap<String, BuiltinPredicate>,
}

impl Machine {
    /// Creates a new machine with the specified number of registers and program code.
    ///
    /// The register file is automatically enlarged to cover every register
    /// referenced by the program, so `num_registers` is a lower bound.
    pub fn new(num_registers: usize, code: Vec<Instruction>) -> Self {
        let needed = Self::max_register_used(&code).map_or(0, |r| r + 1);
        let num_registers = num_registers.max(needed);
        // Fresh variables allocated at runtime must not collide with any
        // variable id mentioned statically in the program.
        let next_var = Self::max_var_used(&code).map_or(0, |v| v + 1);
        // Canonicalize functor/string handles across the whole program so
        // structural comparisons hit the Rc pointer-equality fast paths.
        let mut code = code;
        Self::intern_code_terms(&mut code);
        let arith_cache: Vec<Option<ArithSlot>> = code.iter().map(|instr| match instr {
            Instruction::Compare { lhs, rhs, .. } => {
                Some(ArithSlot::Cmp(compile_cexpr(lhs), compile_cexpr(rhs)))
            },
            Instruction::IsTerm { expr, .. } => Some(ArithSlot::Is(compile_cexpr(expr))),
            _ => None,
        }).collect();
        let call_cache: Vec<Option<CallSlot>> = (0..code.len()).map(|_| None).collect();
        let mut machine = Self {
            registers: vec![None; num_registers],
            code,
            pc: 0,
            substitution: HashMap::new(),
            control_stack: Vec::new(),
            predicate_table: FxHashMap::default(),
            choice_stack: Vec::new(),
            environment_stack: Vec::new(),
            index_table: FxHashMap::default(),
            variable_names: FxHashMap::default(),
            uf: UnionFind::new(),
            change_trail: Vec::new(),
            arith_cache,
            call_cache,
            call_gen: 1,
            cp_pool: Vec::new(),
            var_base: 0,
            var_base_stack: Vec::new(),
            next_var,
            verbose: false,
            builtins: FxHashMap::default(),
        };
        // Register example built–in predicates.
        machine.builtins.insert("print".to_string(), Machine::builtin_print);
        machine.builtins.insert("print_subst".to_string(), Machine::builtin_print_subst);
        machine.builtins.insert("write".to_string(), Machine::builtin_write);
        machine.builtins.insert("nl".to_string(), Machine::builtin_nl);
        machine.builtins.insert("halt".to_string(), Machine::builtin_halt);
        // Register the equality built-in for unification.
        machine.builtins.insert("=".to_string(), Machine::builtin_eq);
        // Arithmetic evaluation and comparison built-ins.
        machine.builtins.insert("is".to_string(), Machine::builtin_is);
        machine.builtins.insert("<".to_string(), Machine::builtin_lt);
        machine.builtins.insert(">".to_string(), Machine::builtin_gt);
        machine.builtins.insert("=<".to_string(), Machine::builtin_le);
        machine.builtins.insert(">=".to_string(), Machine::builtin_ge);
        machine.builtins.insert("=:=".to_string(), Machine::builtin_arith_eq);
        machine.builtins.insert("=\\=".to_string(), Machine::builtin_arith_neq);
        machine
    }

    /// Replaces every functor and string constant inside instruction-embedded
    /// terms with a canonical shared `Rc<str>`, so that patterns and the data
    /// built from them compare by pointer.
    fn intern_code_terms(code: &mut [Instruction]) {
        let mut pool: HashMap<Rc<str>, Rc<str>> = HashMap::new();
        fn canon(pool: &mut HashMap<Rc<str>, Rc<str>>, s: &Rc<str>) -> Rc<str> {
            if let Some(c) = pool.get(s) {
                return Rc::clone(c);
            }
            pool.insert(Rc::clone(s), Rc::clone(s));
            Rc::clone(s)
        }
        fn intern(pool: &mut HashMap<Rc<str>, Rc<str>>, t: &Term) -> Term {
            match t {
                Term::Compound(f, args) => Term::Compound(
                    canon(pool, f),
                    args.iter().map(|a| intern(pool, a)).collect(),
                ),
                Term::Str(s) => Term::Str(canon(pool, s)),
                other => other.clone(),
            }
        }
        for instr in code.iter_mut() {
            match instr {
                Instruction::PutTerm { term, .. }
                | Instruction::GetTerm { term, .. }
                | Instruction::SetLocal { value: term, .. } => {
                    *term = intern(&mut pool, term);
                },
                Instruction::Compare { lhs, rhs, .. } => {
                    *lhs = intern(&mut pool, lhs);
                    *rhs = intern(&mut pool, rhs);
                },
                Instruction::IsTerm { target, expr } => {
                    *target = intern(&mut pool, target);
                    *expr = intern(&mut pool, expr);
                },
                Instruction::ClauseHead { patterns, .. } => {
                    *patterns = patterns.iter().map(|p| intern(&mut pool, p)).collect();
                },
                Instruction::CallArgs { args, .. }
                | Instruction::TailCallArgs { args, .. } => {
                    *args = args.iter().map(|a| intern(&mut pool, a)).collect();
                },
                _ => {},
            }
        }
    }

    /// Returns the highest register index referenced anywhere in `code`, if any.
    pub fn max_register_used(code: &[Instruction]) -> Option<usize> {
        let mut max: Option<usize> = None;
        let mut note = |r: usize| {
            max = Some(max.map_or(r, |m: usize| m.max(r)));
        };
        for instr in code {
            match instr {
                Instruction::PutConst { register, .. }
                | Instruction::PutVar { register, .. }
                | Instruction::GetConst { register, .. }
                | Instruction::GetVar { register, .. }
                | Instruction::GetStructure { register, .. }
                | Instruction::PutStr { register, .. }
                | Instruction::GetStr { register, .. }
                | Instruction::GetLocal { register, .. } => note(*register),
                Instruction::ArithmeticIs { target, .. } => note(*target),
                Instruction::IndexedCall { index_register, .. } => note(*index_register),
                Instruction::MultiIndexedCall { index_registers, .. } => {
                    for r in index_registers { note(*r); }
                },
                Instruction::BuildCompound { target, arg_registers, .. } => {
                    note(*target);
                    for r in arg_registers { note(*r); }
                },
                Instruction::Move { src, dst } => { note(*src); note(*dst); },
                _ => {},
            }
        }
        max
    }

    /// Returns the highest variable id referenced statically in `code`, if any.
    pub fn max_var_used(code: &[Instruction]) -> Option<usize> {
        fn max_var_in_term(t: &Term) -> Option<usize> {
            match t {
                Term::Var(v) => Some(*v),
                Term::Compound(_, args) => args.iter().filter_map(max_var_in_term).max(),
                _ => None,
            }
        }
        let mut max: Option<usize> = None;
        let mut note = |v: Option<usize>| {
            if let Some(v) = v {
                max = Some(max.map_or(v, |m: usize| m.max(v)));
            }
        };
        for instr in code {
            match instr {
                Instruction::PutVar { var_id, .. }
                | Instruction::GetVar { var_id, .. } => note(Some(*var_id)),
                Instruction::PutTerm { term, .. }
                | Instruction::GetTerm { term, .. }
                | Instruction::SetLocal { value: term, .. } => note(max_var_in_term(term)),
                Instruction::Compare { lhs, rhs, .. } => {
                    note(max_var_in_term(lhs));
                    note(max_var_in_term(rhs));
                },
                Instruction::IsTerm { target, expr } => {
                    note(max_var_in_term(target));
                    note(max_var_in_term(expr));
                },
                Instruction::ClauseHead { patterns, .. } => {
                    for p in patterns.iter() { note(max_var_in_term(p)); }
                },
                Instruction::CallArgs { args, .. }
                | Instruction::TailCallArgs { args, .. } => {
                    for a in args.iter() { note(max_var_in_term(a)); }
                },
                _ => {},
            }
        }
        max
    }

    /// Logs the execution of an instruction if verbose mode is enabled.
    pub fn trace(&self, instr: &Instruction) {
        if self.verbose {
            debug!("PC {}: Executing {:?}", self.pc - 1, instr);
            debug!("Registers: {:?}", self.registers);
            debug!("Substitution: {:?}", self.substitution);
        }
    }

    /// Updates the index table upon clause retraction.
    pub fn update_index_table_on_retract(&mut self, predicate: &str, clause_address: usize) {
        if let Some(index_map) = self.index_table.get_mut(predicate) {
            for (_key, clauses) in index_map.iter_mut() {
                if let Some(pos) = clauses.iter().position(|&a| a == clause_address) {
                    clauses.remove(pos);
                }
            }
        }
    }

    // Executes a move: copies the term from register src into register dst.
    pub fn execute_move(&mut self, src: usize, dst: usize) -> Result<(), MachineError> {
        if src >= self.registers.len() {
            return Err(MachineError::RegisterOutOfBounds(src));
        }
        if dst >= self.registers.len() {
            return Err(MachineError::RegisterOutOfBounds(dst));
        }
        let term = self.registers[src].clone();
        self.set_register(dst, term)
    }

    /// Registers an indexed clause.
    pub fn register_indexed_clause(&mut self, predicate: String, key: Vec<Term>, address: usize) {
        let entry = self.index_table.entry(predicate).or_insert_with(FxHashMap::default);
        entry.entry(key).or_insert_with(Vec::new).push(address);
    }

    /// Registers a clause for a given predicate.
    pub fn register_predicate(&mut self, name: String, address: usize) {
        self.call_gen += 1;
        let tag = self.head_tag(address);
        let width = self.head_width(address);
        let entry = self.predicate_table.entry(name).or_insert_with(|| PredEntry {
            clauses: Rc::new(Vec::new()),
            tags: Rc::new(Vec::new()),
            width: 0,
        });
        Rc::make_mut(&mut entry.clauses).push(address);
        Rc::make_mut(&mut entry.tags).push(tag);
        entry.width = entry.width.max(width);
    }

    /// How many argument registers the clause at `addr` consumes, if its
    /// head is a fused ClauseHead (unknown head forms restore everything).
    fn head_width(&self, addr: usize) -> usize {
        match self.code.get(addr) {
            Some(Instruction::ClauseHead { patterns, .. }) => patterns.len(),
            _ => usize::MAX,
        }
    }

    /// Unifies two terms.
    pub fn unify(&mut self, t1: &Term, t2: &Term) -> Result<(), MachineError> {
        match (t1, t2) {
            // At least one side is a variable: resolve, then bind or recurse.
            // The resolved terms are owned, so bindings store them by move.
            (Term::Var(_), _) | (_, Term::Var(_)) => {
                let r1 = self.uf.resolve(t1);
                let r2 = self.uf.resolve(t2);
                match (r1, r2) {
                    (Term::Var(v1), Term::Var(v2)) if v1 == v2 => Ok(()),
                    (Term::Var(v), other) => self.uf.bind_owned(v, other),
                    (other, Term::Var(v)) => self.uf.bind_owned(v, other),
                    (a, b) => self.unify_nonvar(&a, &b),
                }
            },
            // Both sides are non-variables: no resolution needed.
            _ => self.unify_nonvar(t1, t2),
        }
    }

    /// Unifies two terms that are known not to be top-level variables.
    fn unify_nonvar(&mut self, t1: &Term, t2: &Term) -> Result<(), MachineError> {
        match (t1, t2) {
            // Unification failure is ordinary control flow in logic
            // programming (it drives backtracking), so the failure paths
            // must not pay for message formatting.
            (Term::Const(a), Term::Const(b)) => {
                if a == b {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            (Term::Str(s1), Term::Str(s2)) => {
                if s1 == s2 {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            (Term::Compound(f1, args1), Term::Compound(f2, args2)) => {
                // Pointer identity first: shared functor handles are common.
                if args1.len() != args2.len()
                    || !(Rc::ptr_eq(f1, f2) || f1 == f2)
                {
                    return Err(MachineError::UnificationFailed(String::new()));
                }
                for (a, b) in args1.iter().zip(args2.iter()) {
                    self.unify(a, b)?;
                }
                Ok(())
            },
            (_, _) => Err(MachineError::UnificationFailed(String::new())),
        }
    }

    /// Immutable call-cache lookup; returns the resolved target on a hit.
    #[inline]
    pub(crate) fn lookup_call_cache(&self, pc: usize) -> Option<CallTarget> {
        if let Some(Some(slot)) = self.call_cache.get(pc) {
            if slot.gen == self.call_gen {
                if let Some(b) = slot.builtin {
                    return Some(CallTarget::Builtin(b));
                }
                return Some(CallTarget::Pred(Rc::clone(&slot.clauses), Rc::clone(&slot.tags), slot.width));
            }
        }
        None
    }

    /// Cache-miss path: resolves and fills the call site's slot.
    pub(crate) fn resolve_call_fill(&mut self, pc: usize, predicate: &str) -> CallTarget {
        let target = self.resolve_call_target(predicate);
        if pc < self.call_cache.len() {
            match &target {
                CallTarget::Builtin(b) => {
                    self.call_cache[pc] = Some(CallSlot {
                        gen: self.call_gen,
                        builtin: Some(*b),
                        clauses: Rc::new(Vec::new()),
                        tags: Rc::new(Vec::new()),
                        width: 0,
                    });
                },
                CallTarget::Pred(clauses, tags, width) => {
                    self.call_cache[pc] = Some(CallSlot {
                        gen: self.call_gen,
                        builtin: None,
                        clauses: Rc::clone(clauses),
                        tags: Rc::clone(tags),
                        width: *width,
                    });
                },
                CallTarget::Err(_) => {},
            }
        }
        target
    }

    /// Resolves a predicate name to its call target (builtin, user
    /// predicate, or error) without mutating anything.
    #[inline]
    pub(crate) fn resolve_call_target(&self, predicate: &str) -> CallTarget {
        if let Some(&builtin) = self.builtins.get(predicate) {
            return CallTarget::Builtin(builtin);
        }
        match self.predicate_table.get(predicate) {
            Some(entry) if !entry.clauses.is_empty() => {
                CallTarget::Pred(Rc::clone(&entry.clauses), Rc::clone(&entry.tags), entry.width)
            },
            Some(_) => CallTarget::Err(MachineError::PredicateClauseNotFound(predicate.to_string())),
            None => CallTarget::Err(MachineError::PredicateNotFound(predicate.to_string())),
        }
    }

    /// Derives the first-argument tag of the clause starting at `addr` by
    /// peeking at its head code.
    pub(crate) fn head_tag(&self, addr: usize) -> ClauseTag {
        let mut i = addr;
        if let Some(Instruction::EnterClause { .. }) = self.code.get(i) {
            i += 1;
        }
        match self.code.get(i) {
            Some(Instruction::ClauseHead { patterns, .. }) => match patterns.first() {
                Some(Term::Compound(f, args)) => ClauseTag::Struct(f.clone(), args.len()),
                Some(Term::Str(s)) => ClauseTag::Str(s.clone()),
                Some(Term::Const(n)) => ClauseTag::Const(*n),
                _ => ClauseTag::Any,
            },
            Some(Instruction::GetStr { register: 0, value }) => ClauseTag::Str(Rc::from(value.as_str())),
            Some(Instruction::GetConst { register: 0, value }) => ClauseTag::Const(*value),
            Some(Instruction::GetTerm { register: 0, term }) => match term {
                Term::Compound(f, args) => ClauseTag::Struct(f.clone(), args.len()),
                Term::Str(s) => ClauseTag::Str(s.clone()),
                Term::Const(n) => ClauseTag::Const(*n),
                _ => ClauseTag::Any,
            },
            _ => ClauseTag::Any,
        }
    }


    // -----------------------------------------------------------------
    // Trailed state mutation helpers. All reversible machine mutations go
    // through these so that backtracking can restore state by unwinding
    // the change trail.
    // -----------------------------------------------------------------

    /// True while at least one choice point can still demand a rewind.
    #[inline]
    pub fn trailing(&self) -> bool {
        !self.choice_stack.is_empty()
    }

    /// Writes a register. Registers are restored on backtracking from the
    /// choice point's shallow snapshot, so writes are not trailed.
    #[inline]
    pub fn set_register(&mut self, idx: usize, val: Option<Term>) -> Result<(), MachineError> {
        match self.registers.get_mut(idx) {
            Some(slot) => {
                *slot = val;
                Ok(())
            },
            None => Err(MachineError::RegisterOutOfBounds(idx)),
        }
    }

    /// Pushes a control frame. Control-stack state is restored from choice
    /// point snapshots, so frame operations are not trailed.
    #[inline]
    pub fn push_frame(&mut self, frame: Frame) {
        self.control_stack.push(frame);
    }

    /// Pops a control frame.
    #[inline]
    pub fn pop_frame(&mut self) -> Option<Frame> {
        self.control_stack.pop()
    }

    /// Pushes an environment, trailing the push.
    pub fn push_env(&mut self, env: Vec<Option<Term>>) {
        self.environment_stack.push(env);
        if self.trailing() {
            self.change_trail.push(Change::EnvPushed);
        }
    }

    /// Pops an environment, trailing the pop. Returns whether one existed.
    pub fn pop_env(&mut self) -> bool {
        match self.environment_stack.pop() {
            Some(env) => {
                if self.trailing() {
                    self.change_trail.push(Change::EnvPopped { env });
                }
                true
            },
            None => false,
        }
    }

    /// Ends the current clause activation (Proceed/TailCall), restoring the
    /// caller's variable base. No-op for code that never ran EnterClause.
    /// Variable-base state is restored from choice point snapshots.
    #[inline]
    pub fn leave_clause(&mut self) {
        if let Some(base) = self.var_base_stack.pop() {
            self.var_base = base;
        }
    }

    /// Unwinds the change trail to `target_len`, restoring machine state.
    pub fn undo_changes_to(&mut self, target_len: usize) {
        while self.change_trail.len() > target_len {
            match self.change_trail.pop().unwrap() {
                Change::EnvPushed => { self.environment_stack.pop(); },
                Change::EnvPopped { env } => self.environment_stack.push(env),
                Change::LocalWrite { index, old } => {
                    if let Some(env) = self.environment_stack.last_mut() {
                        if let Some(slot) = env.get_mut(index) {
                            *slot = old;
                        }
                    }
                },
            }
        }
    }

    /// Creates (or recycles) a choice point capturing the current state and
    /// pushes it onto the choice stack.
    pub(crate) fn push_choice_point(&mut self, alternatives: Rc<Vec<usize>>, next_alternative: usize) {
        self.push_choice_point_width(alternatives, next_alternative, usize::MAX)
    }

    /// `width`-limited variant: only the first `width` registers need to be
    /// restored on retry (the retry clause reads only its argument
    /// registers; compiled continuations write registers before reading).
    pub(crate) fn push_choice_point_width(&mut self, alternatives: Rc<Vec<usize>>, next_alternative: usize, width: usize) {
        let width = width.min(self.registers.len());
        let cp = match self.cp_pool.pop() {
            Some(mut cp) => {
                cp.alternatives = alternatives;
                cp.next_alternative = next_alternative;
                cp.saved_registers.clear();
                cp.saved_registers.extend_from_slice(&self.registers[..width]);
                cp.saved_control_stack.clone_from(&self.control_stack);
                cp.saved_var_base_stack.clone_from(&self.var_base_stack);
                cp.saved_var_base = self.var_base;
                cp.saved_next_var = self.next_var;
                cp.trail_len = self.change_trail.len();
                cp.uf_trail_len = self.uf.trail.len();
                cp.call_level = self.control_stack.len();
                cp
            },
            None => Box::new(ChoicePoint {
                alternatives,
                next_alternative,
                saved_registers: self.registers[..width].to_vec(),
                saved_control_stack: self.control_stack.clone(),
                saved_var_base_stack: self.var_base_stack.clone(),
                saved_var_base: self.var_base,
                saved_next_var: self.next_var,
                trail_len: self.change_trail.len(),
                uf_trail_len: self.uf.trail.len(),
                call_level: self.control_stack.len(),
            }),
        };
        self.choice_stack.push(cp);
    }

    /// Returns a spent choice point's allocations to the pool.
    #[inline]
    pub(crate) fn recycle_choice_point(&mut self, cp: Box<ChoicePoint>) {
        if self.cp_pool.len() < 64 {
            self.cp_pool.push(cp);
        }
    }

    /// Clears both trails. Called when the choice stack empties: with no
    /// choice point left, nothing can demand a rewind, so the trails are
    /// garbage.
    pub fn clear_trails(&mut self) {
        self.change_trail.clear();
        self.uf.trail.clear();
        self.uf.overwrites.clear();
    }

    /// Evaluates a ground arithmetic term (integers combined with the
    /// functors +, -, *, /, mod) to an integer. Resolution happens per node
    /// by reference; no intermediate term trees are built.
    pub fn eval_arith_term(&mut self, term: &Term) -> Result<i32, MachineError> {
        Self::eval_arith_ref(&self.uf, term)
    }

    /// Evaluates a compiled arithmetic expression.
    fn eval_cexpr(&self, e: &CExpr, fallback: &Term) -> Result<i32, MachineError> {
        match e {
            CExpr::Const(n) => Ok(*n),
            CExpr::Var(off) => {
                let id = self.var_base + off;
                match self.uf.binding(id) {
                    Some(bound) => {
                        let resolved = self.uf.resolve_ref(bound);
                        match resolved {
                            Term::Const(n) => Ok(*n),
                            other => self.eval_arith_based(other, false),
                        }
                    },
                    None => Err(MachineError::ArithmeticError(
                        format!("Arguments are not sufficiently instantiated (unbound variable _G{})", id))),
                }
            },
            CExpr::Add(a, b) => Ok(self.eval_cexpr(a, fallback)?.wrapping_add(self.eval_cexpr(b, fallback)?)),
            CExpr::Sub(a, b) => Ok(self.eval_cexpr(a, fallback)?.wrapping_sub(self.eval_cexpr(b, fallback)?)),
            CExpr::Mul(a, b) => Ok(self.eval_cexpr(a, fallback)?.wrapping_mul(self.eval_cexpr(b, fallback)?)),
            CExpr::Div(a, b) => {
                let d = self.eval_cexpr(b, fallback)?;
                if d == 0 {
                    Err(MachineError::ArithmeticError("Division by zero".to_string()))
                } else {
                    Ok(self.eval_cexpr(a, fallback)? / d)
                }
            },
            CExpr::Mod(a, b) => {
                let d = self.eval_cexpr(b, fallback)?;
                if d == 0 {
                    Err(MachineError::ArithmeticError("Division by zero".to_string()))
                } else {
                    Ok(self.eval_cexpr(a, fallback)?.rem_euclid(d))
                }
            },
            CExpr::Neg(a) => Ok(-self.eval_cexpr(a, fallback)?),
            CExpr::Opaque => self.eval_arith_based(fallback, true),
        }
    }

    /// Evaluates an arithmetic term whose variables are clause-relative
    /// offsets (as embedded in Compare/IsTerm instructions). `offsets` is
    /// true while walking instruction terms; once evaluation descends into a
    /// binding, variable ids are absolute runtime ids.
    pub(crate) fn eval_arith_based(&self, term: &Term, offsets: bool) -> Result<i32, MachineError> {
        match term {
            Term::Const(n) => Ok(*n),
            Term::Var(v) => {
                let id = if offsets { self.var_base + v } else { *v };
                match self.uf.binding(id) {
                    Some(bound) => {
                        let resolved = self.uf.resolve_ref(bound);
                        self.eval_arith_based(resolved, false)
                    },
                    None => Err(MachineError::ArithmeticError(
                        format!("Arguments are not sufficiently instantiated (unbound variable _G{})", id))),
                }
            },
            Term::Compound(op, args) if args.len() == 2 => {
                let a = self.eval_arith_based(&args[0], offsets)?;
                let b = self.eval_arith_based(&args[1], offsets)?;
                match &**op {
                    "+" => Ok(a + b),
                    "-" => Ok(a - b),
                    "*" => Ok(a * b),
                    "/" => {
                        if b == 0 {
                            Err(MachineError::ArithmeticError("Division by zero".to_string()))
                        } else {
                            Ok(a / b)
                        }
                    },
                    "mod" => {
                        if b == 0 {
                            Err(MachineError::ArithmeticError("Division by zero".to_string()))
                        } else {
                            Ok(a.rem_euclid(b))
                        }
                    },
                    other => Err(MachineError::ArithmeticError(
                        format!("Unknown arithmetic functor: {}", other))),
                }
            },
            Term::Compound(op, args) if args.len() == 1 && &**op == "-" => {
                Ok(-self.eval_arith_based(&args[0], offsets)?)
            },
            other => Err(MachineError::ArithmeticError(
                format!("Not an arithmetic term: {:?}", other))),
        }
    }

    /// Executes a Compare instruction: zero-allocation arithmetic comparison.
    pub fn execute_compare(&mut self, op: CmpOp, lhs: &Term, rhs: &Term) -> Result<(), MachineError> {
        let a = self.eval_arith_based(lhs, true)?;
        let b = self.eval_arith_based(rhs, true)?;
        if op.holds(a, b) {
            Ok(())
        } else {
            Err(MachineError::ComparisonFailed(String::new()))
        }
    }

    /// Executes an IsTerm instruction: evaluates `expr` and unifies `target`
    /// with the resulting constant.
    pub fn execute_is_term(&mut self, target: &Term, expr: &Term) -> Result<(), MachineError> {
        let value = self.eval_arith_based(expr, true)?;
        // The common target is a clause variable: bind it directly.
        if let Term::Var(off) = target {
            let id = self.var_base + off;
            match self.uf.binding(id) {
                None => return self.uf.bind_owned(id, Term::Const(value)),
                Some(bound) => {
                    let bound = bound.clone();
                    return self.unify(&bound, &Term::Const(value));
                },
            }
        }
        let renamed = self.rename_term(target);
        self.unify(&renamed, &Term::Const(value))
    }

    fn eval_arith_ref(uf: &UnionFind, term: &Term) -> Result<i32, MachineError> {
        let t = uf.resolve_ref(term);
        match t {
            Term::Const(n) => Ok(*n),
            Term::Var(v) => Err(MachineError::ArithmeticError(
                format!("Arguments are not sufficiently instantiated (unbound variable _G{})", v))),
            Term::Compound(op, args) if args.len() == 2 => {
                let a = Self::eval_arith_ref(uf, &args[0])?;
                let b = Self::eval_arith_ref(uf, &args[1])?;
                match &**op {
                    "+" => Ok(a + b),
                    "-" => Ok(a - b),
                    "*" => Ok(a * b),
                    "/" => {
                        if b == 0 {
                            Err(MachineError::ArithmeticError("Division by zero".to_string()))
                        } else {
                            Ok(a / b)
                        }
                    },
                    "mod" => {
                        if b == 0 {
                            Err(MachineError::ArithmeticError("Division by zero".to_string()))
                        } else {
                            Ok(a.rem_euclid(b))
                        }
                    },
                    other => Err(MachineError::ArithmeticError(
                        format!("Unknown arithmetic functor: {}", other))),
                }
            },
            Term::Compound(op, args) if args.len() == 1 && &**op == "-" => {
                Ok(-Self::eval_arith_ref(uf, &args[0])?)
            },
            other => Err(MachineError::ArithmeticError(
                format!("Not an arithmetic term: {:?}", other))),
        }
    }

    /// Built–in predicate: `is/2`. Register 0 holds the result term (usually a
    /// variable), register 1 holds the arithmetic expression to evaluate.
    pub fn builtin_is(&mut self) -> Result<(), MachineError> {
        let value = {
            let expr = self.registers.get(1)
                .and_then(|opt| opt.as_ref())
                .ok_or(MachineError::UninitializedRegister(1))?;
            Self::eval_arith_ref(&self.uf, expr)?
        };
        let target = self.registers.get(0)
            .and_then(|opt| opt.clone())
            .ok_or(MachineError::UninitializedRegister(0))?;
        self.unify(&target, &Term::Const(value))
    }

    fn compare_args(&mut self) -> Result<(i32, i32), MachineError> {
        let left = self.registers.get(0)
            .and_then(|opt| opt.as_ref())
            .ok_or(MachineError::UninitializedRegister(0))?;
        let a = Self::eval_arith_ref(&self.uf, left)?;
        let right = self.registers.get(1)
            .and_then(|opt| opt.as_ref())
            .ok_or(MachineError::UninitializedRegister(1))?;
        let b = Self::eval_arith_ref(&self.uf, right)?;
        Ok((a, b))
    }

    fn comparison(&mut self, holds: impl Fn(i32, i32) -> bool) -> Result<(), MachineError> {
        let (a, b) = self.compare_args()?;
        if holds(a, b) {
            Ok(())
        } else {
            // Comparison failure is control flow; keep it allocation-free.
            Err(MachineError::ComparisonFailed(String::new()))
        }
    }

    pub fn builtin_lt(&mut self) -> Result<(), MachineError> { self.comparison(|a, b| a < b) }
    pub fn builtin_gt(&mut self) -> Result<(), MachineError> { self.comparison(|a, b| a > b) }
    pub fn builtin_le(&mut self) -> Result<(), MachineError> { self.comparison(|a, b| a <= b) }
    pub fn builtin_ge(&mut self) -> Result<(), MachineError> { self.comparison(|a, b| a >= b) }
    pub fn builtin_arith_eq(&mut self) -> Result<(), MachineError> { self.comparison(|a, b| a == b) }
    pub fn builtin_arith_neq(&mut self) -> Result<(), MachineError> { self.comparison(|a, b| a != b) }

    /// Formats a (deep-resolved) term in Prolog surface syntax: lists print as
    /// `[a, b|T]`, the binary `-` compound as `a-b`, unbound variables as `_Gn`.
    pub fn format_prolog_term(term: &Term) -> String {
        match term {
            Term::Const(n) => format!("{}", n),
            Term::Str(s) => s.to_string(),
            Term::Var(id) => format!("_G{}", id),
            Term::Compound(f, args) if &**f == "." && args.len() == 2 => {
                let mut items = Vec::new();
                let mut tail = term;
                loop {
                    match tail {
                        Term::Compound(f, args) if &**f == "." && args.len() == 2 => {
                            items.push(Self::format_prolog_term(&args[0]));
                            tail = &args[1];
                        },
                        Term::Str(s) if &**s == "[]" => {
                            return format!("[{}]", items.join(", "));
                        },
                        other => {
                            return format!("[{}|{}]", items.join(", "), Self::format_prolog_term(other));
                        },
                    }
                }
            },
            Term::Compound(f, args) if &**f == "-" && args.len() == 2 => {
                format!("{}-{}",
                    Self::format_prolog_term(&args[0]),
                    Self::format_prolog_term(&args[1]))
            },
            Term::Compound(f, args) => {
                let rendered: Vec<String> = args.iter().map(Self::format_prolog_term).collect();
                format!("{}({})", f, rendered.join(", "))
            },
            other => format!("{}", other),
        }
    }

    /// Built–in predicate: halt.
    /// When called, it stops execution by setting the program counter
    /// to the end of the code.
    pub fn builtin_halt(&mut self) -> Result<(), MachineError> {
        self.pc = self.code.len();
        Ok(())
    }

    /// Built–in predicate: prints the machine registers.
    pub fn builtin_print(&mut self) -> Result<(), MachineError> {
        println!("--- Machine Registers ---");
        for (i, reg) in self.registers.iter().enumerate() {
            if let Some(term) = reg {
                match term {
                    Term::Var(id) => {
                        let name = self.variable_names.get(id).cloned().unwrap_or_default();
                        println!("Reg {:>3}: Var({}) \"{}\"", i, id, name);
                    }
                    _ => println!("Reg {:>3}: {:?}", i, term),
                }
            }
        }
        println!("-------------------------");
        Ok(())
    }

    /// Built–in predicate: prints the current substitution (the union–find
    /// bindings, falling back to the legacy substitution map).
    pub fn builtin_print_subst(&mut self) -> Result<(), MachineError> {
        println!("--- Current Substitution ---");
        let mut bindings: Vec<(usize, Term)> = self.uf.bindings.iter()
            .enumerate()
            .filter_map(|(k, v)| v.as_ref().map(|t| (k, t.clone())))
            .collect();
        for (k, v) in &self.substitution {
            if self.uf.binding(*k).is_none() {
                bindings.push((*k, v.clone()));
            }
        }
        bindings.sort_by_key(|(k, _)| *k);
        if bindings.is_empty() {
            println!("(no bindings)");
        } else {
            for (var_id, term) in &bindings {
                let var_name = self.variable_names.get(var_id).cloned().unwrap_or_default();
                println!("Variable {} (id {}) = {:?}", 
                    if var_name.is_empty() { format!("_{}", var_id) } else { var_name },
                    var_id,
                    term);
            }
        }
        println!("----------------------------");
        Ok(())
    }

    /// Built–in predicate: writes a term from register 0.
    /// **Changed:** If the term is a compound with functor "-" and two arguments,
    /// print it in the format "arg0-arg1".
    pub fn builtin_write(&mut self) -> Result<(), MachineError> {
        if let Some(Some(term)) = self.registers.get(0) {
            // Deep-resolve so variables nested inside compound terms (e.g.
            // list elements) print as their bound values.
            let term = term.clone();
            let resolved = self.uf.resolve_deep(&term);
            print!("{}", Self::format_prolog_term(&resolved));
            use std::io::{self, Write};
            io::stdout().flush().unwrap();
        }
        Ok(())
    }

    /// Built–in predicate: outputs a newline.
    pub fn builtin_nl(&mut self) -> Result<(), MachineError> {
        println!();
        Ok(())
    }

    /// Built–in predicate for equality (unification).
    /// Assumes that the left argument is in register 0 and the right argument is in register 1.
    pub fn builtin_eq(&mut self) -> Result<(), MachineError> {
        let term1 = self.registers.get(0)
            .and_then(|opt| opt.clone())
            .ok_or(MachineError::UninitializedRegister(0))?;
        let term2 = self.registers.get(1)
            .and_then(|opt| opt.clone())
            .ok_or(MachineError::UninitializedRegister(1))?;
        self.unify(&term1, &term2)
    }

    /// Executes one instruction.
    ///
    /// This is the interpreter's hot loop: instructions are dispatched by
    /// reference, copying out only the small fields each arm needs, so no
    /// instruction (or its embedded strings/terms) is cloned per step.
    pub fn step(&mut self) -> Result<(), MachineError> {
        let pc = self.pc;
        if pc >= self.code.len() {
            return Err(MachineError::NoMoreInstructions);
        }
        self.pc += 1;
        if self.verbose {
            let instr = self.code[pc].clone();
            self.trace(&instr);
        }
        match &self.code[pc] {
            Instruction::PutConst { register, value } => {
                let (r, v) = (*register, *value);
                self.set_register(r, Some(Term::Const(v)))
            },
            Instruction::PutStr { register, value } => {
                let (r, v) = (*register, value.clone());
                self.set_register(r, Some(Term::Str(v.into())))
            },
            Instruction::PutVar { register, var_id, name } => {
                let r = *register;
                let id = self.var_base + *var_id;
                // Record the variable's name only on first sight (one cheap
                // usize hash per execution, one String clone ever).
                if !self.variable_names.contains_key(&id) {
                    let n = name.clone();
                    self.variable_names.insert(id, n);
                }
                self.set_register(r, Some(Term::Var(id)))
            },
            Instruction::GetConst { register, value } => {
                let (r, v) = (*register, *value);
                self.execute_get_const(r, v)
            },
            Instruction::GetVar { register, var_id, name } => {
                let r = *register;
                let id = self.var_base + *var_id;
                if !self.variable_names.contains_key(&id) {
                    let n = name.clone();
                    self.variable_names.insert(id, n);
                }
                self.get_var_prenamed(r, id)
            },
            Instruction::GetStr { register, value } => {
                let (r, v) = (*register, value.clone());
                self.execute_get_str(r, v)
            },
            Instruction::Call { predicate } => {
                // Resolve the call target under the immutable borrow, then
                // act once the borrow has ended.
                if let Some(&builtin) = self.builtins.get(predicate.as_str()) {
                    builtin(self)
                } else {
                    match self.predicate_table.get(predicate.as_str()) {
                        Some(entry) if !entry.clauses.is_empty() => {
                            let clauses = Rc::clone(&entry.clauses);
                            let tags = Rc::clone(&entry.tags);
                            self.call_user_predicate(clauses, tags)
                        },
                        Some(_) => Err(MachineError::PredicateClauseNotFound(predicate.clone())),
                        None => Err(MachineError::PredicateNotFound(predicate.clone())),
                    }
                }
            },
            Instruction::Proceed => self.execute_proceed(),
            Instruction::Choice { alternative } => {
                let alt = *alternative;
                self.execute_choice(alt)
            },
            Instruction::Allocate { n } => {
                let n = *n;
                self.execute_allocate(n)
            },
            Instruction::Deallocate => self.execute_deallocate(),
            Instruction::ArithmeticIs { target, expression } => {
                let t = *target;
                let result = self.eval_register_expr(expression)?;
                self.set_register(t, Some(Term::Const(result)))
            },
            Instruction::SetLocal { index, value } => {
                let (i, v) = (*index, value.clone());
                self.execute_set_local(i, v)
            },
            Instruction::GetLocal { index, register } => {
                let (i, r) = (*index, *register);
                self.execute_get_local(i, r)
            },
            Instruction::Fail => self.execute_fail(),
            Instruction::GetStructure { register, functor, arity } => {
                let (r, f, a) = (*register, functor.clone(), *arity);
                self.execute_get_structure(r, f, a)
            },
            Instruction::IndexedCall { predicate, index_register } => {
                let (p, r) = (predicate.clone(), *index_register);
                self.execute_indexed_call(p, r)
            },
            Instruction::MultiIndexedCall { predicate, index_registers } => {
                let (p, rs) = (predicate.clone(), index_registers.clone());
                self.execute_multi_indexed_call(p, rs)
            },
            Instruction::TailCall { predicate } => {
                let p = predicate.clone();
                self.execute_tail_call(p)
            },
            Instruction::AssertClause { predicate, address } => {
                let (p, a) = (predicate.clone(), *address);
                self.execute_assert_clause(p, a)
            },
            Instruction::RetractClause { predicate, address } => {
                let (p, a) = (predicate.clone(), *address);
                self.execute_retract_clause(p, a)
            },
            Instruction::Cut => self.execute_cut(),
            Instruction::BuildCompound { target, functor, arg_registers } => {
                let (t, f, rs) = (*target, functor.clone(), arg_registers.clone());
                self.execute_build_compound(t, f, rs)
            },
            Instruction::Move { src, dst } => {
                let (s, d) = (*src, *dst);
                self.execute_move(s, d)
            },
            Instruction::EnterClause { nvars } => {
                let n = *nvars;
                self.execute_enter_clause(n)
            },
            Instruction::PutTerm { register, term } => {
                let r = *register;
                // rename_term reads var_base under the same immutable borrow
                // region as `term`; the owned result lets the borrow end.
                let renamed = self.rename_term(term);
                self.set_register(r, Some(renamed))
            },
            Instruction::GetTerm { register, term } => {
                let r = *register;
                // Pattern-unify in place; two-phase borrow: clone the small
                // register handle first, then mutate.
                match self.registers.get(r) {
                    Some(Some(existing)) => {
                        let existing = existing.clone();
                        // SAFETY of borrows: `term` borrows self.code, and
                        // unify_pattern needs &mut self — clone the pattern
                        // handle (Rc bumps only) to end the code borrow.
                        let pattern = term.clone();
                        self.unify_pattern(&pattern, &existing)
                    },
                    Some(None) => {
                        let built = self.rename_term(term);
                        self.set_register(r, Some(built))
                    },
                    None => Err(MachineError::RegisterOutOfBounds(r)),
                }
            },
            Instruction::Compare { op, lhs, rhs } => {
                // Evaluate in place via the load-time compiled form.
                let op = *op;
                let (a, b) = match self.arith_cache.get(pc) {
                    Some(Some(ArithSlot::Cmp(cl, cr))) => {
                        (self.eval_cexpr(cl, lhs)?, self.eval_cexpr(cr, rhs)?)
                    },
                    _ => (self.eval_arith_based(lhs, true)?, self.eval_arith_based(rhs, true)?),
                };
                if op.holds(a, b) {
                    Ok(())
                } else {
                    Err(MachineError::ComparisonFailed(String::new()))
                }
            },
            Instruction::IsTerm { target, expr } => {
                let value = match self.arith_cache.get(pc) {
                    Some(Some(ArithSlot::Is(ce))) => self.eval_cexpr(ce, expr)?,
                    _ => self.eval_arith_based(expr, true)?,
                };
                if let Term::Var(off) = target {
                    let id = self.var_base + off;
                    match self.uf.binding(id) {
                        None => self.uf.bind_owned(id, Term::Const(value)),
                        Some(bound) => {
                            let bound = bound.clone();
                            self.unify(&bound, &Term::Const(value))
                        },
                    }
                } else {
                    let renamed = self.rename_term(target);
                    self.unify(&renamed, &Term::Const(value))
                }
            },
            Instruction::ClauseHead { nvars, patterns } => {
                // Fused head: enter the activation, then pattern-unify each
                // argument register. One Rc bump shares the pattern list.
                let nvars = *nvars;
                let patterns = Rc::clone(patterns);
                self.var_base_stack.push(self.var_base);
                self.var_base = self.next_var;
                self.next_var += nvars;
                for (i, pattern) in patterns.iter().enumerate() {
                    match self.registers.get(i) {
                        Some(Some(existing)) => {
                            let existing = existing.clone();
                            self.unify_pattern(pattern, &existing)?;
                        },
                        Some(None) => {
                            let built = self.rename_term(pattern);
                            self.set_register(i, Some(built))?;
                        },
                        None => return Err(MachineError::RegisterOutOfBounds(i)),
                    }
                }
                Ok(())
            },
            Instruction::CallArgs { predicate, args } => {
                // Fused call: resolve the target (cached per call site) and
                // share the args, then materialize and dispatch.
                let args = Rc::clone(args);
                let target = match self.lookup_call_cache(pc) {
                    Some(t) => t,
                    None => {
                        let owned = predicate.clone();
                        self.resolve_call_fill(pc, &owned)
                    },
                };
                for (i, arg) in args.iter().enumerate() {
                    let value = match arg {
                        Term::Var(off) => Term::Var(self.var_base + off),
                        arg @ Term::Compound(_, _) => self.rename_term(arg),
                        other => other.clone(),
                    };
                    self.set_register(i, Some(value))?;
                }
                match target {
                    CallTarget::Builtin(b) => b(self),
                    CallTarget::Pred(clauses, tags, width) => self.call_user_predicate_width(clauses, tags, width),
                    CallTarget::Err(e) => Err(e),
                }
            },
            Instruction::TailCallArgs { predicate, args } => {
                let args = Rc::clone(args);
                let target = match self.lookup_call_cache(pc) {
                    Some(t) => t,
                    None => {
                        let owned = predicate.clone();
                        self.resolve_call_fill(pc, &owned)
                    },
                };
                for (i, arg) in args.iter().enumerate() {
                    let value = match arg {
                        Term::Var(off) => Term::Var(self.var_base + off),
                        arg @ Term::Compound(_, _) => self.rename_term(arg),
                        other => other.clone(),
                    };
                    self.set_register(i, Some(value))?;
                }
                self.leave_clause();
                match target {
                    CallTarget::Builtin(b) => b(self),
                    CallTarget::Pred(clauses, tags, width) => self.tail_transfer_width(clauses, tags, width),
                    CallTarget::Err(e) => Err(e),
                }
            },
            Instruction::Halt => Ok(()),
        }
    }

    /// Evaluates an arithmetic expression over the registers, resolving
    /// bound variables through the union–find.
    fn eval_register_expr(&self, expr: &crate::machine::arithmetic::Expression) -> Result<i32, MachineError> {
        use crate::machine::arithmetic::Expression;
        match expr {
            Expression::Const(n) => Ok(*n),
            Expression::Var(idx) => {
                let term = self.registers.get(*idx)
                    .and_then(|opt| opt.as_ref())
                    .ok_or(MachineError::UninitializedRegister(*idx))?;
                match self.uf.resolve_ref(term) {
                    Term::Const(v) => Ok(*v),
                    _ => Err(MachineError::UninitializedRegister(*idx)),
                }
            },
            Expression::Add(a, b) => Ok(self.eval_register_expr(a)? + self.eval_register_expr(b)?),
            Expression::Sub(a, b) => Ok(self.eval_register_expr(a)? - self.eval_register_expr(b)?),
            Expression::Mul(a, b) => Ok(self.eval_register_expr(a)? * self.eval_register_expr(b)?),
            Expression::Div(a, b) => {
                let d = self.eval_register_expr(b)?;
                if d == 0 {
                    return Err(MachineError::ArithmeticError("Division by zero".to_string()));
                }
                Ok(self.eval_register_expr(a)? / d)
            },
        }
    }

    /// Runs the machine until a Halt instruction or the end of the code.
    ///
    /// Any *logical failure* (see `MachineError::is_failure`) triggers
    /// backtracking via the choice stack; if no choice point is available the
    /// failure is returned to the caller. Hard errors are returned immediately.
    pub fn run(&mut self) -> Result<(), MachineError> {
        while self.pc < self.code.len() {
            if let Some(Instruction::Halt) = self.code.get(self.pc) {
                debug!("Halt: Stopping execution");
                break;
            }
            match self.step() {
                Ok(()) => {},
                Err(e) if e.is_failure() => {
                    if self.choice_stack.is_empty() {
                        return Err(e);
                    } else {
                        self.execute_fail()?;
                    }
                },
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// Returns true if `name` is one of the machine's built-in predicates.
/// Keep in sync with the registrations in `Machine::new`.
pub fn is_builtin_name(name: &str) -> bool {
    matches!(
        name,
        "print" | "print_subst" | "write" | "nl" | "halt" | "="
            | "is" | "<" | ">" | "=<" | ">=" | "=:=" | "=\\="
    )
}

/// Simple ping function.
pub fn ping() -> &'static str {
    "pong"
}
