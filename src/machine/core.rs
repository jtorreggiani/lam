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
use crate::machine::error_handling::MachineError;
use crate::machine::frame::Frame;
use crate::machine::instruction::Instruction;
use crate::machine::term::Term;
use crate::machine::unification::UnionFind;

/// The built–in predicate function type.
pub type BuiltinPredicate = fn(&mut Machine) -> Result<(), MachineError>;

/// A reversible mutation of machine state, recorded on the change trail while
/// at least one choice point exists. Backtracking undoes entries in reverse
/// order, which restores registers, the control stack, the environment stack,
/// and the variable-base bookkeeping without ever snapshotting them.
#[derive(Debug)]
pub enum Change {
    /// A register was overwritten (old contents moved here, not cloned).
    RegWrite { idx: usize, old: Option<Term> },
    /// A frame was pushed onto the control stack.
    FramePushed,
    /// A frame was popped off the control stack.
    FramePopped { frame: Frame },
    /// An environment was pushed.
    EnvPushed,
    /// An environment was popped (moved here).
    EnvPopped { env: Vec<Option<Term>> },
    /// A slot of the top environment was overwritten.
    LocalWrite { index: usize, old: Option<Term> },
    /// EnterClause ran: base pushed, var_base/next_var advanced.
    EnteredClause,
    /// A clause activation ended (Proceed/TailCall): base popped.
    LeftClause { old_var_base: usize },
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
    /// reference-counted so choice points can share it without allocating.
    pub predicate_table: FxHashMap<String, Rc<Vec<usize>>>,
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
        let entry = self.predicate_table.entry(name).or_insert_with(|| Rc::new(Vec::new()));
        Rc::make_mut(entry).push(address);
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
                if f1 != f2 || args1.len() != args2.len() {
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

    /// True while at least one choice point can still demand a rewind.
    #[inline]
    pub fn trailing(&self) -> bool {
        !self.choice_stack.is_empty()
    }

    /// Writes a register, trailing the old contents.
    #[inline]
    pub fn set_register(&mut self, idx: usize, val: Option<Term>) -> Result<(), MachineError> {
        let trailing = self.trailing();
        match self.registers.get_mut(idx) {
            Some(slot) => {
                let old = std::mem::replace(slot, val);
                if trailing {
                    self.change_trail.push(Change::RegWrite { idx, old });
                }
                Ok(())
            },
            None => Err(MachineError::RegisterOutOfBounds(idx)),
        }
    }

    /// Pushes a control frame, trailing the push.
    #[inline]
    pub fn push_frame(&mut self, frame: Frame) {
        self.control_stack.push(frame);
        if self.trailing() {
            self.change_trail.push(Change::FramePushed);
        }
    }

    /// Pops a control frame, trailing the pop.
    #[inline]
    pub fn pop_frame(&mut self) -> Option<Frame> {
        let frame = self.control_stack.pop();
        if let Some(f) = &frame {
            if self.trailing() {
                self.change_trail.push(Change::FramePopped { frame: f.clone() });
            }
        }
        frame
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
    pub fn leave_clause(&mut self) {
        if let Some(base) = self.var_base_stack.pop() {
            let old_var_base = self.var_base;
            self.var_base = base;
            if self.trailing() {
                self.change_trail.push(Change::LeftClause { old_var_base });
            }
        }
    }

    /// Unwinds the change trail to `target_len`, restoring machine state.
    pub fn undo_changes_to(&mut self, target_len: usize) {
        while self.change_trail.len() > target_len {
            match self.change_trail.pop().unwrap() {
                Change::RegWrite { idx, old } => {
                    if let Some(slot) = self.registers.get_mut(idx) {
                        *slot = old;
                    }
                },
                Change::FramePushed => { self.control_stack.pop(); },
                Change::FramePopped { frame } => self.control_stack.push(frame),
                Change::EnvPushed => { self.environment_stack.pop(); },
                Change::EnvPopped { env } => self.environment_stack.push(env),
                Change::LocalWrite { index, old } => {
                    if let Some(env) = self.environment_stack.last_mut() {
                        if let Some(slot) = env.get_mut(index) {
                            *slot = old;
                        }
                    }
                },
                Change::EnteredClause => {
                    self.next_var = self.var_base;
                    self.var_base = self.var_base_stack.pop().unwrap_or(0);
                },
                Change::LeftClause { old_var_base } => {
                    self.var_base_stack.push(self.var_base);
                    self.var_base = old_var_base;
                },
            }
        }
    }

    /// Clears both trails. Called when the choice stack empties: with no
    /// choice point left, nothing can demand a rewind, so the trails are
    /// garbage.
    pub fn clear_trails(&mut self) {
        self.change_trail.clear();
        self.uf.trail.clear();
    }

    /// Evaluates a ground arithmetic term (integers combined with the
    /// functors +, -, *, /, mod) to an integer. Resolution happens per node
    /// by reference; no intermediate term trees are built.
    pub fn eval_arith_term(&mut self, term: &Term) -> Result<i32, MachineError> {
        Self::eval_arith_ref(&self.uf, term)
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
                        Some(clauses) if !clauses.is_empty() => {
                            let clauses = Rc::clone(clauses);
                            self.call_user_predicate(clauses);
                            Ok(())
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
                let goal = self.rename_term(term);
                self.get_term_renamed(r, goal)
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
