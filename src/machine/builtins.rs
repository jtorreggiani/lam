// src/machine/builtins.rs
//! Built-in predicates and term output formatting.
//!
//! Builtins use a register-passing convention: a goal's arguments are
//! materialized into argument registers before the call (register 0 first),
//! and the builtin reads them from there. `=` unifies R0 with R1; `write`
//! prints R0; `is` unifies R0 with the evaluated R1; the comparison
//! builtins evaluate R0 and R1 arithmetically.
//!
//! Note: the compiler emits dedicated `Compare`/`IsTerm` instructions for
//! arithmetic goals (see `dispatch.rs`); the `is`/comparison builtins here
//! serve hand-written LAM code and the public API.

use crate::machine::core::Machine;
use crate::machine::error_handling::MachineError;
use crate::machine::term::Term;
use crate::machine::numeric::Number;

impl Machine {
    fn test_term_type(&mut self, test: impl FnOnce(&Term) -> bool) -> Result<(), MachineError> {
        let arg = self.registers.first().and_then(Option::as_ref).ok_or(MachineError::UninitializedRegister(0))?;
        if test(self.uf.resolve_ref(arg)) { Ok(()) } else { Err(MachineError::UnificationFailed(String::new())) }
    }
    pub fn builtin_var(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| matches!(t, Term::Var(_))) }
    pub fn builtin_nonvar(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| !matches!(t, Term::Var(_))) }
    pub fn builtin_integer(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| matches!(t, Term::Const(_))) }
    pub fn builtin_float(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| matches!(t, Term::Float(_))) }
    pub fn builtin_number(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| matches!(t, Term::Const(_) | Term::Float(_))) }
    pub fn builtin_atom(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| matches!(t, Term::Str(_))) }
    pub fn builtin_atomic(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| matches!(t, Term::Str(_) | Term::Const(_) | Term::Float(_))) }
    pub fn builtin_compound(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| matches!(t, Term::Compound(_, _))) }
    pub fn builtin_callable(&mut self) -> Result<(), MachineError> { self.test_term_type(|t| matches!(t, Term::Str(_) | Term::Compound(_, _))) }

    /// Built–in predicate: `is/2`. Register 0 holds the result term (usually a
    /// variable), register 1 holds the arithmetic expression to evaluate.
    pub fn builtin_is(&mut self) -> Result<(), MachineError> {
        let value = {
            let expr = self.registers.get(1)
                .and_then(|opt| opt.as_ref())
                .ok_or(MachineError::UninitializedRegister(1))?;
            // Register contents carry absolute variable ids.
            self.eval_arith_based(expr, false)?
        };
        let target = self.registers.get(0)
            .and_then(|opt| opt.clone())
            .ok_or(MachineError::UninitializedRegister(0))?;
        self.unify(&target, &value.term())
    }

    fn compare_args(&mut self) -> Result<(Number, Number), MachineError> {
        let left = self.registers.get(0)
            .and_then(|opt| opt.as_ref())
            .ok_or(MachineError::UninitializedRegister(0))?;
        let a = self.eval_arith_based(left, false)?;
        let right = self.registers.get(1)
            .and_then(|opt| opt.as_ref())
            .ok_or(MachineError::UninitializedRegister(1))?;
        let b = self.eval_arith_based(right, false)?;
        Ok((a, b))
    }

    fn comparison(&mut self, holds: impl Fn(Number, Number) -> bool) -> Result<(), MachineError> {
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

    /// Built–in predicate: prints the current variable bindings.
    pub fn builtin_print_subst(&mut self) -> Result<(), MachineError> {
        println!("--- Current Substitution ---");
        let mut bindings: Vec<(usize, Term)> = self.uf.bindings.iter()
            .enumerate()
            .filter_map(|(k, v)| v.as_ref().map(|t| (k, t.clone())))
            .collect();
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

}
