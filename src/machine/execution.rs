// src/machine/execution.rs
//! Execution methods for LAM instructions.
//!
//! Backtracking model: all reversible mutations go through the trailed
//! helpers on `Machine` (`set_register`, `push_frame`/`pop_frame`,
//! `push_env`/`pop_env`, `leave_clause`, plus the union–find's own trail).
//! A choice point therefore only records trail positions; `execute_fail`
//! restores state by unwinding the trails instead of copying snapshots.

use std::rc::Rc;

use crate::machine::core::{Change, Machine};
use crate::machine::frame::Frame;
use crate::machine::choice_point::ChoicePoint;
use crate::machine::term::Term;
use crate::machine::error_handling::MachineError;
use crate::machine::arithmetic;

impl Machine {
    pub fn execute_put_const(&mut self, register: usize, value: i32) -> Result<(), MachineError> {
        self.set_register(register, Some(Term::Const(value)))
    }

    pub fn execute_put_var(&mut self, register: usize, var_id: usize, name: String) -> Result<(), MachineError> {
        let var_id = self.var_base + var_id;
        if register >= self.registers.len() {
            return Err(MachineError::RegisterOutOfBounds(register));
        }
        self.variable_names.entry(var_id).or_insert(name);
        self.set_register(register, Some(Term::Var(var_id)))
    }

    pub fn execute_get_const(&mut self, register: usize, value: i32) -> Result<(), MachineError> {
        match self.registers.get(register) {
            Some(Some(term)) => {
                // Fast path: the register holds a constant already.
                if let Term::Const(existing) = term {
                    return if *existing == value {
                        Ok(())
                    } else {
                        Err(MachineError::UnificationFailed(String::new()))
                    };
                }
                let term_clone = term.clone();
                self.unify(&term_clone, &Term::Const(value))
            },
            Some(None) => Err(MachineError::UninitializedRegister(register)),
            None => Err(MachineError::RegisterOutOfBounds(register)),
        }
    }

    pub fn execute_get_var(&mut self, register: usize, var_id: usize, name: String) -> Result<(), MachineError> {
        let var_id = self.var_base + var_id;
        self.variable_names.entry(var_id).or_insert(name);
        self.get_var_prenamed(register, var_id)
    }

    /// GetVar body once the effective variable id is known and named.
    pub(crate) fn get_var_prenamed(&mut self, register: usize, var_id: usize) -> Result<(), MachineError> {
        if register >= self.registers.len() {
            return Err(MachineError::RegisterOutOfBounds(register));
        }
        if let Some(term) = self.registers[register].clone() {
            let goal = Term::Var(var_id);
            self.unify(&goal, &term)?;
            // Only re-store when the register held a variable that may now
            // be bound; non-variable contents cannot have changed.
            if matches!(term, Term::Var(_)) {
                let resolved = self.uf.resolve(&term);
                self.set_register(register, Some(resolved))
            } else {
                Ok(())
            }
        } else {
            self.set_register(register, Some(Term::Var(var_id)))
        }
    }

    /// Transfers control to a user predicate: jumps to the first clause,
    /// pushes the return frame and, when further clauses exist, a choice
    /// point sharing the predicate's clause list.
    pub(crate) fn call_user_predicate(&mut self, clauses: Rc<Vec<usize>>) {
        let jump_to = clauses[0];
        self.push_frame(Frame { return_pc: self.pc });
        if clauses.len() > 1 {
            let cp = ChoicePoint {
                alternatives: clauses,
                next_alternative: 1,
                trail_len: self.change_trail.len(),
                uf_trail_len: self.uf.trail.len(),
                call_level: self.control_stack.len(),
            };
            self.choice_stack.push(Box::new(cp));
        }
        self.pc = jump_to;
    }

    pub fn execute_call(&mut self, predicate: String) -> Result<(), MachineError> {
        if let Some(&builtin) = self.builtins.get(&predicate) {
            builtin(self)
        } else if let Some(clauses) = self.predicate_table.get(&predicate) {
            if clauses.is_empty() {
                return Err(MachineError::PredicateClauseNotFound(predicate));
            }
            let clauses = Rc::clone(clauses);
            self.call_user_predicate(clauses);
            Ok(())
        } else {
            Err(MachineError::PredicateNotFound(predicate))
        }
    }

    pub fn execute_proceed(&mut self) -> Result<(), MachineError> {
        if let Some(frame) = self.pop_frame() {
            self.pc = frame.return_pc;
        }
        // Leaving the clause activation: restore the caller's variable base
        // (no-op for code that does not use EnterClause).
        self.leave_clause();
        Ok(())
    }

    pub fn execute_choice(&mut self, alternative: usize) -> Result<(), MachineError> {
        let cp = ChoicePoint {
            alternatives: Rc::new(vec![alternative]),
            next_alternative: 0,
            trail_len: self.change_trail.len(),
            uf_trail_len: self.uf.trail.len(),
            call_level: self.control_stack.len(),
        };
        self.choice_stack.push(Box::new(cp));
        Ok(())
    }

    pub fn execute_allocate(&mut self, n: usize) -> Result<(), MachineError> {
        self.push_env(vec![None; n]);
        Ok(())
    }

    pub fn execute_deallocate(&mut self) -> Result<(), MachineError> {
        if self.pop_env() {
            Ok(())
        } else {
            Err(MachineError::EnvironmentMissing)
        }
    }

    pub fn execute_arithmetic_is(&mut self, target: usize, expression: arithmetic::Expression) -> Result<(), MachineError> {
        // Resolve register contents through the union-find so that registers
        // holding bound variables evaluate to their bound constants.
        let resolved: Vec<Option<Term>> = self.registers.iter()
            .map(|slot| slot.as_ref().map(|t| self.uf.resolve(t)))
            .collect();
        let result = arithmetic::evaluate(&expression, &resolved)?;
        self.set_register(target, Some(Term::Const(result)))
    }

    pub fn execute_set_local(&mut self, index: usize, value: Term) -> Result<(), MachineError> {
        let trailing = self.trailing();
        if let Some(env) = self.environment_stack.last_mut() {
            if let Some(slot) = env.get_mut(index) {
                let old = std::mem::replace(slot, Some(value));
                if trailing {
                    self.change_trail.push(Change::LocalWrite { index, old });
                }
                Ok(())
            } else {
                Err(MachineError::RegisterOutOfBounds(index))
            }
        } else {
            Err(MachineError::EnvironmentMissing)
        }
    }

    pub fn execute_get_local(&mut self, index: usize, register: usize) -> Result<(), MachineError> {
        if let Some(env) = self.environment_stack.last() {
            let term = env.get(index).and_then(|t| t.clone()).ok_or(MachineError::UninitializedRegister(index))?;
            match self.registers.get(register) {
                Some(Some(existing)) => {
                    let existing = existing.clone();
                    self.unify(&existing, &term)
                },
                Some(None) => self.set_register(register, Some(term)),
                None => Err(MachineError::RegisterOutOfBounds(register)),
            }
        } else {
            Err(MachineError::EnvironmentMissing)
        }
    }

    pub fn execute_fail(&mut self) -> Result<(), MachineError> {
        while let Some(mut cp) = self.choice_stack.pop() {
            // Rewind all state to the choice point's creation.
            self.undo_changes_to(cp.trail_len);
            self.uf.undo_trail(cp.uf_trail_len);
            if cp.next_alternative < cp.alternatives.len() {
                let next_addr = cp.alternatives[cp.next_alternative];
                cp.next_alternative += 1;
                if cp.next_alternative < cp.alternatives.len() {
                    // More alternatives remain: keep the choice point. Its
                    // trail positions stay valid because we just rewound to
                    // them.
                    self.choice_stack.push(cp);
                } else if self.choice_stack.is_empty() {
                    self.clear_trails();
                }
                self.pc = next_addr;
                return Ok(());
            }
            if self.choice_stack.is_empty() {
                self.clear_trails();
            }
        }
        self.clear_trails();
        Err(MachineError::NoChoicePoint)
    }

    pub fn execute_get_structure(&mut self, register: usize, functor: String, arity: usize) -> Result<(), MachineError> {
        let term = match self.registers.get(register) {
            Some(Some(t)) => Some(self.uf.resolve(t)),
            Some(None) => None,
            None => return Err(MachineError::RegisterOutOfBounds(register)),
        };
        match term {
            Some(Term::Compound(ref f, ref args)) => {
                if &**f == &functor && args.len() == arity {
                    Ok(())
                } else {
                    Err(MachineError::StructureMismatch {
                        expected_functor: functor,
                        expected_arity: arity,
                        found_functor: f.to_string(),
                        found_arity: args.len(),
                    })
                }
            },
            Some(_) => Err(MachineError::NotACompoundTerm(register)),
            None => Err(MachineError::UninitializedRegister(register)),
        }
    }

    pub fn execute_indexed_call(&mut self, predicate: String, index_register: usize) -> Result<(), MachineError> {
        let key_term = self.registers.get(index_register)
            .ok_or(MachineError::RegisterOutOfBounds(index_register))?
            .clone()
            .ok_or(MachineError::UninitializedRegister(index_register))?;
        let key_vec = vec![key_term];
        if let Some(index_map) = self.index_table.get(&predicate) {
            if let Some(clauses) = index_map.get(&key_vec) {
                if !clauses.is_empty() {
                    let jump_to = clauses[0];
                    let alternatives = Rc::new(clauses.clone());
                    let cp = ChoicePoint {
                        alternatives,
                        next_alternative: 1,
                        trail_len: self.change_trail.len(),
                        uf_trail_len: self.uf.trail.len(),
                        call_level: self.control_stack.len(),
                    };
                    self.choice_stack.push(Box::new(cp));
                    self.pc = jump_to;
                    Ok(())
                } else {
                    Err(MachineError::NoIndexedClause(predicate, key_vec.into_iter().next().unwrap()))
                }
            } else {
                Err(MachineError::NoIndexEntry(predicate, key_vec.into_iter().next().unwrap()))
            }
        } else {
            Err(MachineError::PredicateNotInIndex(predicate))
        }
    }

    pub fn execute_put_str(&mut self, register: usize, value: String) -> Result<(), MachineError> {
        self.set_register(register, Some(Term::Str(value.into())))
    }

    pub fn execute_get_str(&mut self, register: usize, value: String) -> Result<(), MachineError> {
        match self.registers.get(register) {
            Some(Some(term)) => {
                // Fast path: the register holds a string constant already.
                if let Term::Str(existing) = term {
                    return if *existing == value.into() {
                        Ok(())
                    } else {
                        Err(MachineError::UnificationFailed(String::new()))
                    };
                }
                let term_clone = term.clone();
                let goal = Term::Str(value.into());
                self.unify(&term_clone, &goal)?;
                if matches!(term_clone, Term::Var(_)) {
                    let resolved = self.uf.resolve(&term_clone);
                    self.set_register(register, Some(resolved))
                } else {
                    Ok(())
                }
            },
            Some(None) => Err(MachineError::UninitializedRegister(register)),
            None => Err(MachineError::RegisterOutOfBounds(register)),
        }
    }

    pub fn execute_multi_indexed_call(&mut self, predicate: String, index_registers: Vec<usize>) -> Result<(), MachineError> {
        let mut key_vec = Vec::new();
        for reg in index_registers {
            let term = self.registers.get(reg)
                .ok_or(MachineError::RegisterOutOfBounds(reg))?
                .clone()
                .ok_or(MachineError::UninitializedRegister(reg))?;
            key_vec.push(term);
        }
        if let Some(index_map) = self.index_table.get(&predicate) {
            if let Some(clauses) = index_map.get(&key_vec) {
                if !clauses.is_empty() {
                    let jump_to = clauses[0];
                    let alternatives = Rc::new(clauses.clone());
                    let cp = ChoicePoint {
                        alternatives,
                        next_alternative: 1,
                        trail_len: self.change_trail.len(),
                        uf_trail_len: self.uf.trail.len(),
                        call_level: self.control_stack.len(),
                    };
                    self.choice_stack.push(Box::new(cp));
                    self.pc = jump_to;
                    Ok(())
                } else {
                    Err(MachineError::NoIndexedClause(predicate, key_vec.into_iter().next().unwrap()))
                }
            } else {
                Err(MachineError::NoIndexEntry(predicate, key_vec.into_iter().next().unwrap()))
            }
        } else {
            Err(MachineError::PredicateNotInIndex(predicate))
        }
    }

    pub fn execute_tail_call(&mut self, predicate: String) -> Result<(), MachineError> {
        // For a tail call, the current environment frame (if any) is no longer
        // needed; discard it. Tail calls from a clause that never allocated an
        // environment are legal.
        self.pop_env();
        // The current clause activation is also over: restore the caller's
        // variable base so the tail-called clause stacks on top of it.
        self.leave_clause();

        // Tail call does not push a new control frame.
        if let Some(&builtin) = self.builtins.get(&predicate) {
            builtin(self)
        } else if let Some(clauses) = self.predicate_table.get(&predicate) {
            if clauses.is_empty() {
                return Err(MachineError::PredicateClauseNotFound(predicate));
            }
            let clauses = Rc::clone(clauses);
            let jump_to = clauses[0];
            if clauses.len() > 1 {
                let cp = ChoicePoint {
                    alternatives: clauses,
                    next_alternative: 1,
                    trail_len: self.change_trail.len(),
                    uf_trail_len: self.uf.trail.len(),
                    call_level: self.control_stack.len(),
                };
                self.choice_stack.push(Box::new(cp));
            }
            self.pc = jump_to;
            Ok(())
        } else {
            Err(MachineError::PredicateNotFound(predicate))
        }
    }

    pub fn execute_assert_clause(&mut self, predicate: String, address: usize) -> Result<(), MachineError> {
        // Add the clause address to the predicate table.
        let entry = self.predicate_table.entry(predicate.clone()).or_insert_with(|| Rc::new(Vec::new()));
        Rc::make_mut(entry).push(address);
        // If the predicate is already indexed, update all keys in the index table.
        if let Some(index_map) = self.index_table.get_mut(&predicate) {
             for (_key, clause_list) in index_map.iter_mut() {
                  clause_list.push(address);
             }
        }
        Ok(())
    }

    pub fn execute_retract_clause(&mut self, predicate: String, address: usize) -> Result<(), MachineError> {
        if let Some(clauses) = self.predicate_table.get_mut(&predicate) {
            if let Some(pos) = clauses.iter().position(|&a| a == address) {
                Rc::make_mut(clauses).remove(pos);
                self.update_index_table_on_retract(&predicate, address);
                Ok(())
            } else {
                Err(MachineError::PredicateClauseNotFound(predicate))
            }
        } else {
            Err(MachineError::PredicateNotFound(predicate))
        }
    }

    pub fn execute_cut(&mut self) -> Result<(), MachineError> {
        let current_call_level = self.control_stack.len();
        self.choice_stack.retain(|cp| cp.call_level < current_call_level);
        if self.choice_stack.is_empty() {
            self.clear_trails();
        }
        Ok(())
    }

    pub fn execute_enter_clause(&mut self, nvars: usize) -> Result<(), MachineError> {
        self.var_base_stack.push(self.var_base);
        self.var_base = self.next_var;
        self.next_var += nvars;
        if self.trailing() {
            self.change_trail.push(Change::EnteredClause);
        }
        Ok(())
    }

    /// Renames clause-relative variable offsets in `term` against the current base.
    pub(crate) fn rename_term(&self, term: &Term) -> Term {
        match term {
            Term::Var(offset) => Term::Var(self.var_base + offset),
            Term::Compound(f, args) => Term::Compound(
                f.clone(),
                args.iter().map(|a| self.rename_term(a)).collect(),
            ),
            other => other.clone(),
        }
    }

    pub fn execute_put_term(&mut self, register: usize, term: Term) -> Result<(), MachineError> {
        let renamed = self.rename_term(&term);
        self.set_register(register, Some(renamed))
    }

    pub fn execute_get_term(&mut self, register: usize, term: Term) -> Result<(), MachineError> {
        let goal = self.rename_term(&term);
        self.get_term_renamed(register, goal)
    }

    /// GetTerm body once the goal term has been renamed to runtime var ids.
    pub(crate) fn get_term_renamed(&mut self, register: usize, goal: Term) -> Result<(), MachineError> {
        match self.registers.get(register) {
            Some(Some(existing)) => {
                let existing_is_var = matches!(existing, Term::Var(_));
                let existing = existing.clone();
                self.unify(&existing, &goal)?;
                // Only re-store when the register held a variable; otherwise
                // its (structural) contents are unchanged by unification.
                if existing_is_var {
                    let resolved = self.uf.resolve(&existing);
                    self.set_register(register, Some(resolved))
                } else {
                    Ok(())
                }
            },
            Some(None) => self.set_register(register, Some(goal)),
            None => Err(MachineError::RegisterOutOfBounds(register)),
        }
    }

    pub fn execute_build_compound(&mut self, target: usize, functor: String, arg_registers: Vec<usize>) -> Result<(), MachineError> {
        let mut args = Vec::new();
        for &reg in &arg_registers {
            let term = self.registers.get(reg)
                .ok_or(MachineError::RegisterOutOfBounds(reg))?
                .clone()
                .ok_or(MachineError::UninitializedRegister(reg))?;
            args.push(term);
        }
        self.set_register(target, Some(Term::compound(functor, args)))
    }
}
