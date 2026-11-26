// src/machine/core.rs
//! Core implementation of the LAM abstract machine.

use std::collections::HashMap;
use log::debug;

use crate::machine::choice_point::ChoicePoint;
use crate::machine::error_handling::MachineError;
use crate::machine::frame::Frame;
use crate::machine::instruction::Instruction;
use crate::machine::term::Term;
use crate::machine::unification::UnionFind;

/// The built–in predicate function type.
pub type BuiltinPredicate = fn(&mut Machine) -> Result<(), MachineError>;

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
    /// Predicate table mapping names to clause addresses.
    pub predicate_table: HashMap<String, Vec<usize>>,
    /// Choice stack for backtracking (each choice point is boxed).
    pub choice_stack: Vec<Box<ChoicePoint>>,
    /// Environment stack.
    pub environment_stack: Vec<Vec<Option<Term>>>,
    /// Index table for clause indexing.
    pub index_table: HashMap<String, HashMap<Vec<Term>, Vec<usize>>>,
    /// Mapping from variable IDs to names.
    pub variable_names: HashMap<usize, String>,
    /// Union–find structure for unification.
    pub uf: UnionFind,
    /// Current clause-activation variable base (0 at top level).
    pub var_base: usize,
    /// Saved variable bases of enclosing clause activations.
    pub var_base_stack: Vec<usize>,
    /// Next fresh variable id (advanced by EnterClause).
    pub next_var: usize,
    /// If true, the machine will trace execution.
    pub verbose: bool,
    /// Built–in predicates.
    pub builtins: HashMap<String, BuiltinPredicate>,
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
            predicate_table: HashMap::new(),
            choice_stack: Vec::new(),
            environment_stack: Vec::new(),
            index_table: HashMap::new(),
            variable_names: HashMap::new(),
            uf: UnionFind::new(),
            var_base: 0,
            var_base_stack: Vec::new(),
            next_var,
            verbose: false,
            builtins: HashMap::new(),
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
        self.registers[dst] = term;
        Ok(())
    }

    /// Registers an indexed clause.
    pub fn register_indexed_clause(&mut self, predicate: String, key: Vec<Term>, address: usize) {
        let entry = self.index_table.entry(predicate).or_insert_with(HashMap::new);
        entry.entry(key).or_insert_with(Vec::new).push(address);
    }

    /// Registers a clause for a given predicate.
    pub fn register_predicate(&mut self, name: String, address: usize) {
        self.predicate_table.entry(name).or_insert_with(Vec::new).push(address);
    }

    /// Unifies two terms.
    pub fn unify(&mut self, t1: &Term, t2: &Term) -> Result<(), MachineError> {
        debug!("Attempting to unify {:?} with {:?}", t1, t2);
        let resolved1 = self.uf.resolve(t1);
        let resolved2 = self.uf.resolve(t2);
    
        match (&resolved1, &resolved2) {
            (&Term::Const(a), &Term::Const(b)) => {
                if a == b {
                    debug!("Constants matched: {} == {}", a, b);
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(format!("Constants do not match: {} vs {}", a, b)))
                }
            },
            (&Term::Str(ref s1), &Term::Str(ref s2)) => {
                if s1 == s2 {
                    debug!("String constants matched: {} == {}", s1, s2);
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(format!("String constants do not match: {} vs {}", s1, s2)))
                }
            },
            (&Term::Var(v), other) => {
                debug!("Binding variable {} to {:?}", v, other);
                self.uf.bind(v, other)
            },
            (other, &Term::Var(v)) => {
                debug!("Binding variable {} to {:?}", v, other);
                self.uf.bind(v, other)
            },
            (&Term::Compound(ref f1, ref args1), &Term::Compound(ref f2, ref args2)) => {
                if f1 != f2 || args1.len() != args2.len() {
                    return Err(MachineError::UnificationFailed(format!("Compound term mismatch: {} vs {}", f1, f2)));
                }
                for (a, b) in args1.iter().zip(args2.iter()) {
                    self.unify(a, b)?;
                }
                Ok(())
            },
            (t1, t2) => Err(MachineError::UnificationFailed(format!("Failed to unify {:?} with {:?}", t1, t2))),
        }
    }

    /// Evaluates a ground arithmetic term (integers combined with the
    /// functors +, -, *, /, mod) to an integer.
    pub fn eval_arith_term(&mut self, term: &Term) -> Result<i32, MachineError> {
        let t = self.uf.resolve_deep(term);
        Self::eval_resolved_arith(&t)
    }

    fn eval_resolved_arith(t: &Term) -> Result<i32, MachineError> {
        match t {
            Term::Const(n) => Ok(*n),
            Term::Var(v) => Err(MachineError::ArithmeticError(
                format!("Arguments are not sufficiently instantiated (unbound variable _G{})", v))),
            Term::Compound(op, args) if args.len() == 2 => {
                let a = Self::eval_resolved_arith(&args[0])?;
                let b = Self::eval_resolved_arith(&args[1])?;
                match op.as_str() {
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
            Term::Compound(op, args) if args.len() == 1 && op == "-" => {
                Ok(-Self::eval_resolved_arith(&args[0])?)
            },
            other => Err(MachineError::ArithmeticError(
                format!("Not an arithmetic term: {:?}", other))),
        }
    }

    /// Built–in predicate: `is/2`. Register 0 holds the result term (usually a
    /// variable), register 1 holds the arithmetic expression to evaluate.
    pub fn builtin_is(&mut self) -> Result<(), MachineError> {
        let target = self.registers.get(0)
            .and_then(|opt| opt.clone())
            .ok_or(MachineError::UninitializedRegister(0))?;
        let expr = self.registers.get(1)
            .and_then(|opt| opt.clone())
            .ok_or(MachineError::UninitializedRegister(1))?;
        let value = self.eval_arith_term(&expr)?;
        self.unify(&target, &Term::Const(value))
    }

    fn compare_args(&mut self, op: &str) -> Result<(i32, i32), MachineError> {
        let left = self.registers.get(0)
            .and_then(|opt| opt.clone())
            .ok_or(MachineError::UninitializedRegister(0))?;
        let right = self.registers.get(1)
            .and_then(|opt| opt.clone())
            .ok_or(MachineError::UninitializedRegister(1))?;
        let a = self.eval_arith_term(&left)?;
        let b = self.eval_arith_term(&right)?;
        debug!("Comparison {} {} {}", a, op, b);
        Ok((a, b))
    }

    fn comparison(&mut self, op: &str, holds: impl Fn(i32, i32) -> bool) -> Result<(), MachineError> {
        let (a, b) = self.compare_args(op)?;
        if holds(a, b) {
            Ok(())
        } else {
            Err(MachineError::ComparisonFailed(format!("{} {} {}", a, op, b)))
        }
    }

    pub fn builtin_lt(&mut self) -> Result<(), MachineError> { self.comparison("<", |a, b| a < b) }
    pub fn builtin_gt(&mut self) -> Result<(), MachineError> { self.comparison(">", |a, b| a > b) }
    pub fn builtin_le(&mut self) -> Result<(), MachineError> { self.comparison("=<", |a, b| a <= b) }
    pub fn builtin_ge(&mut self) -> Result<(), MachineError> { self.comparison(">=", |a, b| a >= b) }
    pub fn builtin_arith_eq(&mut self) -> Result<(), MachineError> { self.comparison("=:=", |a, b| a == b) }
    pub fn builtin_arith_neq(&mut self) -> Result<(), MachineError> { self.comparison("=\\=", |a, b| a != b) }

    /// Formats a (deep-resolved) term in Prolog surface syntax: lists print as
    /// `[a, b|T]`, the binary `-` compound as `a-b`, unbound variables as `_Gn`.
    pub fn format_prolog_term(term: &Term) -> String {
        match term {
            Term::Const(n) => format!("{}", n),
            Term::Str(s) => s.clone(),
            Term::Var(id) => format!("_G{}", id),
            Term::Compound(f, args) if f == "." && args.len() == 2 => {
                let mut items = Vec::new();
                let mut tail = term;
                loop {
                    match tail {
                        Term::Compound(f, args) if f == "." && args.len() == 2 => {
                            items.push(Self::format_prolog_term(&args[0]));
                            tail = &args[1];
                        },
                        Term::Str(s) if s == "[]" => {
                            return format!("[{}]", items.join(", "));
                        },
                        other => {
                            return format!("[{}|{}]", items.join(", "), Self::format_prolog_term(other));
                        },
                    }
                }
            },
            Term::Compound(f, args) if f == "-" && args.len() == 2 => {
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
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        for (k, v) in &self.substitution {
            if !self.uf.bindings.contains_key(k) {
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
    pub fn step(&mut self) -> Result<(), MachineError> {
        let instr = self.code.get(self.pc)
            .ok_or(MachineError::NoMoreInstructions)?
            .clone();
        self.pc += 1;
        self.trace(&instr);
        instr.execute(self)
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
