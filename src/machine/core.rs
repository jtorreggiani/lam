// src/machine/core.rs
//! The LAM abstract machine: state, load-time analysis, and the
//! interpreter loop.
//!
//! # Architecture map
//!
//! | concern                                  | module        |
//! |------------------------------------------|---------------|
//! | machine state, trail, `step()`/`run()`   | `core.rs`     |
//! | per-instruction execution methods        | `execution.rs`|
//! | clause indexing, call & arith caches     | `dispatch.rs` |
//! | built-in predicates, term output         | `builtins.rs` |
//! | variable bindings (trailed store)        | `unification.rs` |
//! | term representation                      | `term.rs`     |
//!
//! # Execution model
//!
//! Arguments pass positionally in registers. A clause activation renames
//! its variables apart by adding `var_base` to the clause-relative offsets
//! baked into its instructions (`ClauseHead` advances the base; `Proceed`/
//! tail calls restore it). Backtracking restores state from a choice point:
//! registers and the control/var-base stacks come from shallow snapshots
//! (cheap — terms are `Rc`-shared), variable bindings and environments come
//! from unwinding trails. The trails are cleared whenever the choice stack
//! empties and no exception handler can request rollback.
//!
//! `step()` is the hot interpreter loop: it dispatches on `&self.code[pc]`
//! and copies out only what each arm needs, so no instruction payload is
//! cloned per step. `Instruction::execute` is the by-value compatibility
//! API that tests and embedders use.
//!
//! # Seams for a future tagged-word heap
//!
//! The term representation is isolated behind: [`Term`], the binding store
//! (`unification.rs`), the unifier family (`unify`, `unify_nonvar`,
//! `unify_pattern`), materialization (`rename_term`/`materialize_args`),
//! and output formatting (`format_prolog_term`). Replacing boxed terms with
//! tagged heap cells means re-implementing those seams; the dispatch,
//! indexing, and trail layers above them survive unchanged.

use std::collections::HashMap;
use std::rc::Rc;
use log::debug;
use rustc_hash::FxBuildHasher;

/// Hash map with a fast non-cryptographic hasher for the machine's hot
/// lookup tables (predicate names, builtins, variable names).
pub type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;

// Re-exported so existing `core::` paths keep working after the dispatch
// types moved to their own module.
pub use crate::machine::dispatch::{ClauseTag, PredEntry};
pub(crate) use crate::machine::dispatch::{ArithSlot, CallSlot, CallTarget, compile_cexpr};

use crate::machine::choice_point::ChoicePoint;
use crate::machine::error_handling::MachineError;
use crate::machine::frame::Frame;
use crate::machine::instruction::Instruction;
use crate::machine::term::Term;
use crate::machine::unification::BindingStore;

/// The built–in predicate function type.
pub type BuiltinPredicate = fn(&mut Machine) -> Result<(), MachineError>;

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
    pub uf: BindingStore,
    /// Change trail for backtracking (see [`Change`]). Only written while a
    /// choice point exists; cleared whenever the choice stack empties.
    pub change_trail: Vec<Change>,
    /// Compiled arithmetic per pc (see [`ArithSlot`]); built at load time.
    pub(crate) arith_cache: Vec<Option<ArithSlot>>,
    /// Lazily-filled per-pc call resolution cache (CallArgs/TailCallArgs).
    pub(crate) call_cache: Vec<Option<CallSlot>>,
    /// Bumped whenever the predicate table changes; invalidates `call_cache`.
    pub(crate) call_gen: u64,
    /// Non-backtrackable I/O state shared with Prolog answer collectors.
    pub(crate) prolog_streams: Rc<std::cell::RefCell<crate::prolog::streams::Streams>>,
    pub(crate) prolog_char_conversion: std::collections::BTreeMap<char, char>,
    pub(crate) prolog_debug: bool,
    pub(crate) prolog_flags: std::collections::BTreeMap<String,Term>,
    pub(crate) prolog_operators: crate::prolog::operators::Operators,
    pub(crate) clause_sources: HashMap<usize,(Term,Term)>,
    pub(crate) dynamic_predicates: std::collections::HashSet<String>,
    /// Compiled Prolog control skeletons, independent of runtime leaf values.
    pub(crate) meta_templates: HashMap<String, usize>,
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
            control_stack: Vec::new(),
            predicate_table: FxHashMap::default(),
            choice_stack: Vec::new(),
            environment_stack: Vec::new(),
            index_table: FxHashMap::default(),
            variable_names: FxHashMap::default(),
            uf: BindingStore::new(),
            change_trail: Vec::new(),
            arith_cache,
            call_cache,
            call_gen: 1,
            meta_templates: HashMap::new(),
            clause_sources: HashMap::new(),
            prolog_flags: crate::prolog::config::defaults(),
            prolog_debug: false,
            prolog_char_conversion: Default::default(),
            prolog_streams: Rc::new(std::cell::RefCell::new(Default::default())),
            prolog_operators: Default::default(),
            dynamic_predicates: std::collections::HashSet::new(),
            cp_pool: Vec::new(),
            var_base: 0,
            var_base_stack: Vec::new(),
            next_var,
            verbose: false,
            builtins: FxHashMap::default(),
        };
        machine.builtins.insert("var".into(), Machine::builtin_var);
        machine.builtins.insert("nonvar".into(), Machine::builtin_nonvar);
        machine.builtins.insert("integer".into(), Machine::builtin_integer);
        machine.builtins.insert("float".into(), Machine::builtin_float);
        machine.builtins.insert("number".into(), Machine::builtin_number);
        machine.builtins.insert("atom".into(), Machine::builtin_atom);
        machine.builtins.insert("atomic".into(), Machine::builtin_atomic);
        machine.builtins.insert("compound".into(), Machine::builtin_compound);
        machine.builtins.insert("callable".into(), Machine::builtin_callable);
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
                Instruction::MetaCall { args }
                | Instruction::CallArgs { args, .. }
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
                | Instruction::GetVar { var_id, .. }
                | Instruction::SaveChoice { var_id } | Instruction::CutTo { var_id } => note(Some(*var_id)),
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
                Instruction::MetaCall { args }
                | Instruction::CallArgs { args, .. }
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
            debug!("Bindings: {} live", self.uf.trail.len());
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
            (Term::Float(a), Term::Float(b)) if a == b => Ok(()),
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

    // -----------------------------------------------------------------
    // Trailed state mutation helpers. All reversible machine mutations go
    // through these so that backtracking can restore state by unwinding
    // the change trail.
    // -----------------------------------------------------------------

    /// True while a choice point or exception handler can demand a rewind.
    #[inline]
    pub fn trailing(&self) -> bool {
        !self.choice_stack.is_empty() || self.control_stack.iter().any(|f| f.handler.is_some())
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
    ///
    /// `width`: how many argument registers the retry needs restored (the
    /// retry clause reads only its argument registers, and compiled
    /// continuations write registers before reading them). Pass
    /// `usize::MAX` when the retry code is unknown (Choice instruction,
    /// hand-written callers).
    pub(crate) fn push_choice_point(&mut self, alternatives: Rc<Vec<usize>>, next_alternative: usize, width: usize) {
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

    /// Clears both trails once neither choices nor active exception handlers
    /// can demand a rewind.
    pub fn clear_trails(&mut self) {
        if self.control_stack.iter().any(|f| f.handler.is_some()) { return; }
        self.change_trail.clear();
        self.uf.trail.clear();
        self.uf.overwrites.clear();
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
                            let width = entry.width;
                            self.call_user_predicate(clauses, tags, width)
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
            Instruction::JumpRelative { offset } => { let offset = *offset; self.execute_jump_relative(offset) },
            Instruction::ChoiceRelative { offset } => { let offset = *offset; self.execute_choice_relative(offset) },
            Instruction::SaveChoice { var_id } => { let id = *var_id; self.execute_save_choice(id) },
            Instruction::CutTo { var_id } => { let id = *var_id; self.execute_cut_to(id) },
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
            Instruction::ClauseInfo { address, head, body } => {
                self.clause_sources.insert(*address,(head.clone(),body.clone())); Ok(())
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
                        None => self.uf.bind_owned(id, value.term()),
                        Some(bound) => {
                            let bound = bound.clone();
                            self.unify(&bound, &value.term())
                        },
                    }
                } else {
                    let renamed = self.rename_term(target);
                    self.unify(&renamed, &value.term())
                }
            },
            Instruction::ClauseHead { nvars, patterns } => {
                // One Rc bump shares the pattern list; the borrow on
                // self.code ends there.
                let nvars = *nvars;
                let patterns = Rc::clone(patterns);
                self.execute_clause_head(nvars, &patterns)
            },
            Instruction::MetaCall { args } => {
                let args = Rc::clone(args);
                self.execute_meta_call(&args)
            },
            Instruction::CallArgs { predicate, args } => {
                // Fused call, with per-call-site target caching.
                let args = Rc::clone(args);
                let target = match self.lookup_call_cache(pc) {
                    Some(t) => t,
                    None => {
                        let owned = predicate.clone();
                        self.resolve_call_fill(pc, &owned)
                    },
                };
                self.materialize_args(&args)?;
                self.dispatch_target(target, false)
            },
            Instruction::TailCallArgs { predicate, args } => {
                // As CallArgs, but ends this activation and pushes no frame.
                let args = Rc::clone(args);
                let target = match self.lookup_call_cache(pc) {
                    Some(t) => t,
                    None => {
                        let owned = predicate.clone();
                        self.resolve_call_fill(pc, &owned)
                    },
                };
                self.materialize_args(&args)?;
                self.leave_clause();
                self.dispatch_target(target, true)
            },
            Instruction::Halt => Ok(()),
        }
    }

    /// Runs the machine until a Halt instruction or the end of the code.
    ///
    /// Any *logical failure* (see `MachineError::is_failure`) triggers
    /// backtracking via the choice stack; if no choice point is available the
    /// failure is returned to the caller. Hard errors are returned immediately.
    pub fn run(&mut self) -> Result<(), MachineError> {
        while self.pc < self.code.len() {
            if self.prolog_debug {
                eprintln!("[lam debug pc={}] {}", self.pc, self.code[self.pc]);
            }
            if let Some(Instruction::Halt) = self.code.get(self.pc) {
                debug!("Halt: Stopping execution");
                break;
            }
            let mut result = self.step().map_err(|e|self.normalize_prolog_error(e));
            // Recovery itself may throw. Dispatch again without growing the
            // host stack; each caught throw removes its handler first.
            while let Err(MachineError::Exception(ball)) = result {
                if !self.control_stack.iter().any(|f| f.handler.is_some()) {
                    result = Err(MachineError::Exception(ball));
                    break;
                }
                result = self.handle_exception(ball).map_err(|e|self.normalize_prolog_error(e));
            }
            match result {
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
            | "var" | "nonvar" | "integer" | "float" | "number" | "atom" | "atomic" | "compound" | "callable"
            | "is" | "<" | ">" | "=<" | ">=" | "=:=" | "=\\="
    )
}

/// Simple ping function.
pub fn ping() -> &'static str {
    "pong"
}
