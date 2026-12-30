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
//! General unification uses the same worklist as tagged instructions.
//! Host callbacks handle language services at explicit instruction boundaries.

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
use crate::machine::host::Host;
use crate::machine::unification::BindingStore;

/// The built–in predicate function type.
pub use crate::Machine;
pub type BuiltinPredicate<H = ()> = fn(&mut Vm<H>) -> Result<(), MachineError>;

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

/// Storage fixes the instruction, register and rollback formats at load
/// time. The execution state owns all live roots in either representation.
pub trait Storage {
    type Register;
    type Value;
    type Code;
    type Frame;
    type Choice;
    type Bindings;
    type Predicates;
}

#[derive(Debug)]
pub struct State<H: Host, S: Storage> {
    pub pc: usize,
    pub var_base: usize,
    pub next_var: usize,
    pub host: H,
    pub code: S::Code,
    pub registers: Vec<S::Register>,
    pub control_stack: Vec<S::Frame>,
    pub choice_stack: Vec<S::Choice>,
    pub predicate_table: S::Predicates,
    pub uf: S::Bindings,
    pub(crate) unify_stack: Vec<(S::Value, S::Value)>,
    pub(crate) storage: S,
}

/// Public, inspectable machine for register instructions and host callbacks.
pub type Vm<H> = State<H, General<H>>;

impl<H: Host> Storage for General<H> {
    type Register = Option<Term>;
    type Value = Term;
    type Code = Vec<Instruction>;
    type Frame = Frame;
    type Choice = Box<ChoicePoint<H::Retry>>;
    type Bindings = BindingStore;
    type Predicates = FxHashMap<String, PredEntry>;
}

// Preserve field access for embedders using the register API.
impl<H: Host> std::ops::Deref for Vm<H> {
    type Target = General<H>;
    fn deref(&self) -> &Self::Target { &self.storage }
}
impl<H: Host> std::ops::DerefMut for Vm<H> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.storage }
}

#[derive(Debug)]
pub struct General<H: Host> {
    pub environment_stack: Vec<Vec<Option<Term>>>,
    pub index_table: FxHashMap<String, FxHashMap<Vec<Term>, Vec<usize>>>,
    pub variable_names: FxHashMap<usize, String>,
    pub change_trail: Vec<Change>,
    pub(crate) arith_cache: Vec<Option<Box<ArithSlot>>>,
    pub(crate) call_cache: Vec<Option<Box<CallSlot<H>>>>,
    pub(crate) call_gen: u64,
    pub cp_pool: Vec<Box<ChoicePoint<H::Retry>>>,
    pub var_base_stack: Vec<usize>,
    pub verbose: bool,
    pub builtins: FxHashMap<String, BuiltinPredicate<H>>,
}

impl<H: Host> Vm<H> {
    /// Creates a new machine with the specified number of registers and program code.
    ///
    /// The register file is automatically enlarged to cover every register
    /// referenced by the program, so `num_registers` is a lower bound.
    pub fn new(num_registers: usize, code: Vec<Instruction>) -> Self {
        let mut machine = Self::allocate_state(num_registers, code);
        machine.storage.builtins.insert("var".into(), Self::builtin_var);
        machine.storage.builtins.insert("nonvar".into(), Self::builtin_nonvar);
        machine.storage.builtins.insert("integer".into(), Self::builtin_integer);
        machine.storage.builtins.insert("float".into(), Self::builtin_float);
        machine.storage.builtins.insert("number".into(), Self::builtin_number);
        machine.storage.builtins.insert("atom".into(), Self::builtin_atom);
        machine.storage.builtins.insert("atomic".into(), Self::builtin_atomic);
        machine.storage.builtins.insert("compound".into(), Self::builtin_compound);
        machine.storage.builtins.insert("callable".into(), Self::builtin_callable);
        // Register example built–in predicates.
        machine.storage.builtins.insert("print".to_string(), Self::builtin_print);
        machine.storage.builtins.insert("print_subst".to_string(), Self::builtin_print_subst);
        machine.storage.builtins.insert("write".to_string(), Self::builtin_write);
        machine.storage.builtins.insert("nl".to_string(), Self::builtin_nl);
        machine.storage.builtins.insert("halt".to_string(), Self::builtin_halt);
        // Register the equality built-in for unification.
        machine.storage.builtins.insert("=".to_string(), Self::builtin_eq);
        // Arithmetic evaluation and comparison built-ins.
        machine.storage.builtins.insert("is".to_string(), Self::builtin_is);
        machine.storage.builtins.insert("<".to_string(), Self::builtin_lt);
        machine.storage.builtins.insert(">".to_string(), Self::builtin_gt);
        machine.storage.builtins.insert("=<".to_string(), Self::builtin_le);
        machine.storage.builtins.insert(">=".to_string(), Self::builtin_ge);
        machine.storage.builtins.insert("=:=".to_string(), Self::builtin_arith_eq);
        machine.storage.builtins.insert("=\\=".to_string(), Self::builtin_arith_neq);
        machine
    }

    // Isolated searches borrow the parent's catalog, including builtins.
    fn allocate_state(num_registers: usize, code: Vec<Instruction>) -> Self {
        let needed = Self::max_register_used(&code).map_or(0, |r| r + 1);
        let num_registers = num_registers.max(needed);
        // Fresh variables allocated at runtime must not collide with any
        // variable id mentioned statically in the program.
        let next_var = Self::max_var_used(&code).map_or(0, |v| v + 1);
        // Canonicalize functor/string handles across the whole program so
        // structural comparisons hit the Rc pointer-equality fast paths.
        let mut code = code;
        Self::intern_code_terms(&mut code);
        let arith_cache: Vec<Option<Box<ArithSlot>>> = code.iter().map(|instr| match instr {
            Instruction::Compare { lhs, rhs, .. } => {
                Some(Box::new(ArithSlot::Cmp(compile_cexpr(lhs), compile_cexpr(rhs))))
            },
            Instruction::IsTerm { expr, .. } => Some(Box::new(ArithSlot::Is(compile_cexpr(expr)))),
            _ => None,
        }).collect();
        let call_cache: Vec<Option<Box<CallSlot<H>>>> = (0..code.len()).map(|_| None).collect();
        Self {
            registers: vec![None; num_registers],
            code,
            pc: 0,
            control_stack: Vec::new(),
            predicate_table: FxHashMap::default(),
            choice_stack: Vec::new(),
            uf: BindingStore::new(),
            unify_stack: Vec::new(),
            host: H::default(),
            var_base: 0,
            next_var,
            storage: General {
                environment_stack: Vec::new(),
                index_table: FxHashMap::default(),
                variable_names: FxHashMap::default(),
                change_trail: Vec::new(),
                arith_cache,
                call_cache,
                call_gen: 1,
                cp_pool: Vec::new(),
                var_base_stack: Vec::new(),
                verbose: false,
                builtins: FxHashMap::default(),
            },
        }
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
                | Instruction::PutTerm { register, .. }
                | Instruction::GetTerm { register, .. }
                | Instruction::GetLocal { register, .. } => note(*register),
                // Fused instructions address argument registers implicitly.
                Instruction::ClauseHead { patterns: args, .. }
                | Instruction::CallArgs { args, .. }
                | Instruction::TailCallArgs { args, .. } => {
                    if let Some(last) = args.len().checked_sub(1) {
                        note(last);
                    }
                },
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
        if self.storage.verbose {
            debug!("PC {}: Executing {:?}", self.pc - 1, instr);
            debug!("Registers: {:?}", self.registers);
            debug!("Bindings: {} live", self.uf.trail.len());
        }
    }

    /// Updates the index table upon clause retraction.
    pub fn update_index_table_on_retract(&mut self, predicate: &str, clause_address: usize) {
        if let Some(index_map) = self.storage.index_table.get_mut(predicate) {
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
        let entry = self.storage.index_table.entry(predicate).or_default();
        entry.entry(key).or_default().push(address);
    }

    /// Unifies two terms.
    pub fn unify(&mut self, t1: &Term, t2: &Term) -> Result<(), MachineError> {
        if super::unification::unify(self, t1.clone(), t2.clone()) {
            Ok(())
        } else {
            Err(MachineError::UnificationFailed(String::new()))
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
        self.storage.environment_stack.push(env);
        if self.trailing() {
            self.storage.change_trail.push(Change::EnvPushed);
        }
    }

    /// Pops an environment, trailing the pop. Returns whether one existed.
    pub fn pop_env(&mut self) -> bool {
        match self.storage.environment_stack.pop() {
            Some(env) => {
                if self.trailing() {
                    self.storage.change_trail.push(Change::EnvPopped { env });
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
        if let Some(base) = self.storage.var_base_stack.pop() {
            self.var_base = base;
        }
    }

    /// Unwinds the change trail to `target_len`, restoring machine state.
    pub fn undo_changes_to(&mut self, target_len: usize) {
        while self.storage.change_trail.len() > target_len {
            match self.storage.change_trail.pop().unwrap() {
                Change::EnvPushed => { self.storage.environment_stack.pop(); },
                Change::EnvPopped { env } => self.storage.environment_stack.push(env),
                Change::LocalWrite { index, old } => {
                    if let Some(env) = self.storage.environment_stack.last_mut() {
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
    pub fn push_choice_point(&mut self, alternatives: Rc<Vec<usize>>, next_alternative: usize, width: usize) {
        let width = width.min(self.registers.len());
        let cp = match self.storage.cp_pool.pop() {
            Some(mut cp) => {
                cp.alternatives = alternatives;
                cp.next_alternative = next_alternative;
                cp.saved_registers.clear();
                cp.saved_registers.extend_from_slice(&self.registers[..width]);
                cp.saved_control_stack.clone_from(&self.control_stack);
                cp.saved_var_base_stack.clone_from(&self.storage.var_base_stack);
                cp.saved_var_base = self.var_base;
                cp.saved_next_var = self.next_var;
                cp.trail_len = self.storage.change_trail.len();
                cp.uf_trail_len = self.uf.trail.len();
                cp.call_level = self.control_stack.len();
                cp
            },
            None => Box::new(ChoicePoint {
                alternatives,
                next_alternative,
                host_retry: None,
                saved_registers: self.registers[..width].to_vec(),
                saved_control_stack: self.control_stack.clone(),
                saved_var_base_stack: self.storage.var_base_stack.clone(),
                saved_var_base: self.var_base,
                saved_next_var: self.next_var,
                trail_len: self.storage.change_trail.len(),
                uf_trail_len: self.uf.trail.len(),
                call_level: self.control_stack.len(),
            }),
        };
        self.choice_stack.push(cp);
    }

    /// Returns a spent choice point's allocations to the pool.
    #[inline]
    pub(crate) fn recycle_choice_point(&mut self, mut cp: Box<ChoicePoint<H::Retry>>) {
        cp.host_retry = None;
        if self.storage.cp_pool.len() < 64 {
            self.storage.cp_pool.push(cp);
        }
    }

    /// Clears both trails once neither choices nor active exception handlers
    /// can demand a rewind.
    pub fn clear_trails(&mut self) {
        if self.control_stack.iter().any(|f| f.handler.is_some()) { return; }
        self.storage.change_trail.clear();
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
        if self.storage.verbose {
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
                self.storage.variable_names.entry(id).or_insert_with(|| name.clone());
                self.set_register(r, Some(Term::Var(id)))
            },
            Instruction::GetConst { register, value } => {
                let (r, v) = (*register, *value);
                self.execute_get_const(r, v)
            },
            Instruction::GetVar { register, var_id, name } => {
                let r = *register;
                let id = self.var_base + *var_id;
                self.storage.variable_names.entry(id).or_insert_with(|| name.clone());
                self.get_var_prenamed(r, id)
            },
            Instruction::GetStr { register, value } => {
                let (r, v) = (*register, value.clone());
                self.execute_get_str(r, v)
            },
            Instruction::Call { predicate } => {
                // Resolve the call target under the immutable borrow, then
                // act once the borrow has ended.
                if let Some(&builtin) = self.storage.builtins.get(predicate.as_str()) {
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
                self.host.clause(*address, head.clone(), body.clone()); Ok(())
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
                let (a, b) = match self.storage.arith_cache.get(pc).and_then(Option::as_deref) {
                    Some(ArithSlot::Cmp(cl, cr)) => {
                        (self.eval_cexpr(cl)?, self.eval_cexpr(cr)?)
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
                let value = match self.storage.arith_cache.get(pc).and_then(Option::as_deref) {
                    Some(ArithSlot::Is(ce)) => self.eval_cexpr(ce)?,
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
                H::meta_call(self, &args)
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

    /// Run a synchronous nested search with independent registers, bindings
    /// and continuations. The caller is suspended, so the child can borrow
    /// the whole program and host without cloning either. Only the caller's
    /// answer destination is exposed alongside the child.
    pub fn with_isolated_search<R>(
        &mut self,
        run: impl FnOnce(&mut Self, &mut BindingStore, &mut usize) -> R,
    ) -> R {
        struct Search<'a, H: Host> {
            parent: &'a mut Vm<H>,
            child: Vm<H>,
        }

        impl<H: Host> Search<'_, H> {
            fn exchange_program(&mut self) {
                use std::mem::swap;
                let (a, b) = (&mut self.parent, &mut self.child);
                swap(&mut a.code, &mut b.code);
                swap(&mut a.predicate_table, &mut b.predicate_table);
                swap(&mut a.storage.index_table, &mut b.storage.index_table);
                swap(&mut a.storage.builtins, &mut b.storage.builtins);
                swap(&mut a.storage.arith_cache, &mut b.storage.arith_cache);
                swap(&mut a.storage.call_cache, &mut b.storage.call_cache);
                swap(&mut a.storage.call_gen, &mut b.storage.call_gen);
                swap(&mut a.host, &mut b.host);
            }
        }

        impl<H: Host> Drop for Search<'_, H> {
            fn drop(&mut self) {
                // Program mutations survive exhaustion, errors and unwinding.
                self.exchange_program();
            }
        }

        let mut child = Self::allocate_state(self.registers.len(), Vec::new());
        child.uf = self.uf.clone();
        child.next_var = self.next_var;
        child.var_base = self.var_base;
        let mut search = Search { parent: self, child };
        search.exchange_program();
        run(&mut search.child, &mut search.parent.uf, &mut search.parent.next_var)
    }

    /// Invalidate cached calls when a host changes the relation catalog.
    pub fn invalidate_calls(&mut self) {
        self.storage.call_gen = self.storage.call_gen.wrapping_add(1);
    }

    /// Synchronize side tables after a host appends instructions.
    pub fn sync_code(&mut self) {
        self.storage.arith_cache.resize_with(self.code.len(), || None);
        self.storage.call_cache.resize_with(self.code.len(), || None);
    }

    /// Runs the machine until a Halt instruction or the end of the code.
    ///
    /// Any *logical failure* (see `MachineError::is_failure`) triggers
    /// backtracking via the choice stack; if no choice point is available the
    /// failure is returned to the caller. Hard errors are returned immediately.
    pub fn run(&mut self) -> Result<(), MachineError> {
        let result = super::driver::Dispatch::drive(self, &());
        if result.is_err() {
            let _ = H::discard(self, 0, true);
        }
        result
    }

    // Host retries can raise exceptions just like ordinary instructions.
    pub fn resume_search(&mut self) -> Result<(), MachineError> {
        loop {
            let result = self.execute_fail();
            match self.recover_result(result) {
                Err(e) if e.is_failure() => continue,
                result => return result,
            }
        }
    }

    fn recover_result(&mut self, result: Result<(), MachineError>) -> Result<(), MachineError> {
        let mut result = result.map_err(|e| self.host.normalize(e));
        // A recovery goal can throw again. Each recovery removes a handler.
        while let Err(MachineError::Exception(ball)) = result {
            if !self.control_stack.iter().any(|f| f.handler.is_some()) {
                return Err(MachineError::Exception(ball));
            }
            result = H::recover(self, ball).map_err(|e| self.host.normalize(e));
        }
        result
    }
}

impl<H: Host> super::driver::Dispatch<()> for Vm<H> {
    // The register API permits host instructions to extend code at runtime.
    fn finished(&self, _: &()) -> bool {
        matches!(self.code.get(self.pc), None | Some(Instruction::Halt))
    }
    fn retry(&mut self) -> Result<(), MachineError> {
        self.resume_search()
    }
    fn next_instruction(&mut self, _: &()) -> Result<(), MachineError> {
        if self.host.trace() {
            eprintln!("[lam debug pc={}] {}", self.pc, self.code[self.pc]);
        }
        let result = self.step();
        self.recover_result(result)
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
