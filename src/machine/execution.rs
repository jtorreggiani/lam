// src/machine/execution.rs
//! Execution methods for LAM instructions.
//!
//! This module implements the methods that execute each instruction on a Machine.

use crate::machine::core::Machine;
use crate::machine::frame::Frame;
use crate::machine::choice_point::ChoicePoint;
use crate::machine::term::Term;
use crate::machine::error_handling::MachineError;
use crate::machine::arithmetic;

impl Machine {
    pub fn execute_put_const(&mut self, register: usize, value: i32) -> Result<(), MachineError> {
        if let Some(slot) = self.registers.get_mut(register) {
            *slot = Some(Term::Const(value));
            Ok(())
        } else {
            Err(MachineError::RegisterOutOfBounds(register))
        }
    }

    pub fn execute_put_var(&mut self, register: usize, var_id: usize, name: String) -> Result<(), MachineError> {
        let var_id = self.var_base + var_id;
        if let Some(slot) = self.registers.get_mut(register) {
            *slot = Some(Term::Var(var_id));
            self.variable_names.insert(var_id, name);
            Ok(())
        } else {
            Err(MachineError::RegisterOutOfBounds(register))
        }
    }

    pub fn execute_get_const(&mut self, register: usize, value: i32) -> Result<(), MachineError> {
        match self.registers.get(register) {
            Some(Some(term)) => {
                let term_clone = term.clone();
                self.unify(&term_clone, &Term::Const(value))
                    .map_err(|_| MachineError::UnificationFailed(format!("Cannot unify {:?} with Const({})", term_clone, value)))
            },
            Some(None) => Err(MachineError::UninitializedRegister(register)),
            None => Err(MachineError::RegisterOutOfBounds(register)),
        }
    }

    pub fn execute_get_var(&mut self, register: usize, var_id: usize, name: String) -> Result<(), MachineError> {
        let var_id = self.var_base + var_id;
        if register >= self.registers.len() {
            return Err(MachineError::RegisterOutOfBounds(register));
        }
        self.variable_names.entry(var_id).or_insert(name);
        if let Some(term) = self.registers[register].clone() {
            let goal = Term::Var(var_id);
            self.unify(&goal, &term)
                .map_err(|_| MachineError::UnificationFailed(format!("Cannot unify {:?} with {:?}", goal, term)))?;
            let resolved = self.uf.resolve(&term);
            self.registers[register] = Some(resolved);
            Ok(())
        } else {
            self.registers[register] = Some(Term::Var(var_id));
            Ok(())
        }
    }

    pub fn execute_call(&mut self, predicate: String) -> Result<(), MachineError> {
        if let Some(builtin) = self.builtins.get(&predicate) {
            builtin(self)
        } else if let Some(clauses) = self.predicate_table.get(&predicate) {
            if clauses.is_empty() {
                return Err(MachineError::PredicateClauseNotFound(predicate));
            }
            self.control_stack.push(Frame { return_pc: self.pc });
            let mut alternatives = clauses.clone();
            let jump_to = alternatives.remove(0);
            // Only create a choice point when there are actual alternatives to
            // retry; a choice point without alternatives is dead weight.
            if !alternatives.is_empty() {
                let cp = ChoicePoint {
                    saved_pc: self.pc,
                    saved_registers: self.registers.clone(),
                    saved_substitution: self.substitution.clone(),
                    saved_control_stack: self.control_stack.clone(),
                    saved_environment_stack: self.environment_stack.clone(),
                    alternative_clauses: Some(alternatives),
                    uf_trail_len: self.uf.trail.len(),
                    saved_var_base: self.var_base,
                    saved_var_base_stack: self.var_base_stack.clone(),
                    saved_next_var: self.next_var,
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

    pub fn execute_proceed(&mut self) -> Result<(), MachineError> {
        if let Some(frame) = self.control_stack.pop() {
            self.pc = frame.return_pc;
        }
        // Leaving the clause activation: restore the caller's variable base
        // (no-op for code that does not use EnterClause).
        if let Some(base) = self.var_base_stack.pop() {
            self.var_base = base;
        }
        Ok(())
    }

    pub fn execute_choice(&mut self, alternative: usize) -> Result<(), MachineError> {
        let cp = ChoicePoint {
            saved_pc: self.pc,
            saved_registers: self.registers.clone(),
            saved_substitution: self.substitution.clone(),
            saved_control_stack: self.control_stack.clone(),
            saved_environment_stack: self.environment_stack.clone(),
            alternative_clauses: Some(vec![alternative]),
            uf_trail_len: self.uf.trail.len(),
            saved_var_base: self.var_base,
            saved_var_base_stack: self.var_base_stack.clone(),
            saved_next_var: self.next_var,
            call_level: self.control_stack.len(),
        };
        self.choice_stack.push(Box::new(cp));
        Ok(())
    }

    pub fn execute_allocate(&mut self, n: usize) -> Result<(), MachineError> {
        self.environment_stack.push(vec![None; n]);
        Ok(())
    }

    pub fn execute_deallocate(&mut self) -> Result<(), MachineError> {
        if self.environment_stack.pop().is_some() {
            Ok(())
        } else {
            Err(MachineError::EnvironmentMissing)
        }
    }

    pub fn execute_arithmetic_is(&mut self, target: usize, expression: arithmetic::Expression) -> Result<(), MachineError> {
        // Resolve register contents through the union-find so that registers
        // holding bound variables evaluate to their bound constants.
        let resolved: Vec<Option<Term>> = self.registers.clone()
            .into_iter()
            .map(|slot| slot.map(|t| self.uf.resolve(&t)))
            .collect();
        let result = arithmetic::evaluate(&expression, &resolved)?;
        if let Some(slot) = self.registers.get_mut(target) {
            *slot = Some(Term::Const(result));
            Ok(())
        } else {
            Err(MachineError::RegisterOutOfBounds(target))
        }
    }

    pub fn execute_set_local(&mut self, index: usize, value: Term) -> Result<(), MachineError> {
        if let Some(env) = self.environment_stack.last_mut() {
            if let Some(slot) = env.get_mut(index) {
                *slot = Some(value.clone());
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
            if let Some(reg_slot) = self.registers.get_mut(register) {
                if let Some(existing_term) = reg_slot {
                    let cloned = existing_term.clone();
                    self.unify(&cloned, &term)
                        .map_err(|_| MachineError::UnificationFailed(format!("Cannot unify {:?} with {:?}", cloned, term)))
                } else {
                    *reg_slot = Some(term);
                    Ok(())
                }
            } else {
                Err(MachineError::RegisterOutOfBounds(register))
            }
        } else {
            Err(MachineError::EnvironmentMissing)
        }
    }

    pub fn execute_fail(&mut self) -> Result<(), MachineError> {
        while let Some(cp_box) = self.choice_stack.pop() {
            let cp = *cp_box;
            self.registers = cp.saved_registers;
            self.substitution = cp.saved_substitution;
            self.control_stack = cp.saved_control_stack;
            self.environment_stack = cp.saved_environment_stack;
            self.var_base = cp.saved_var_base;
            self.var_base_stack = cp.saved_var_base_stack;
            self.next_var = cp.saved_next_var;
            // Roll back union–find bindings to the saved trail length.
            self.uf.undo_trail(cp.uf_trail_len);
            if let Some(mut alternatives) = cp.alternative_clauses {
                if !alternatives.is_empty() {
                    // Try alternatives in their original (source) order.
                    let next_addr = alternatives.remove(0);
                    if !alternatives.is_empty() {
                        let new_cp = ChoicePoint {
                            saved_pc: cp.saved_pc,
                            saved_registers: self.registers.clone(),
                            saved_substitution: self.substitution.clone(),
                            saved_control_stack: self.control_stack.clone(),
                            saved_environment_stack: self.environment_stack.clone(),
                            alternative_clauses: Some(alternatives),
                            uf_trail_len: self.uf.trail.len(),
                            saved_var_base: self.var_base,
                            saved_var_base_stack: self.var_base_stack.clone(),
                            saved_next_var: self.next_var,
                            call_level: cp.call_level,
                        };
                        self.choice_stack.push(Box::new(new_cp));
                    }
                    self.pc = next_addr;
                    return Ok(());
                }
            }
        }
        Err(MachineError::NoChoicePoint)
    }

    pub fn execute_get_structure(&mut self, register: usize, functor: String, arity: usize) -> Result<(), MachineError> {
        let term = match self.registers.get(register) {
            Some(Some(t)) => Some(self.uf.resolve(&t.clone())),
            Some(None) => None,
            None => return Err(MachineError::RegisterOutOfBounds(register)),
        };
        match term {
            Some(Term::Compound(ref f, ref args)) => {
                if f == &functor && args.len() == arity {
                    Ok(())
                } else {
                    Err(MachineError::StructureMismatch {
                        expected_functor: functor,
                        expected_arity: arity,
                        found_functor: f.clone(),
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
                    let mut alternatives = clauses.clone();
                    let jump_to = alternatives.remove(0);
                    let alternative_clauses = if alternatives.is_empty() { None } else { Some(alternatives) };
                    let cp = ChoicePoint {
                        saved_pc: self.pc,
                        saved_registers: self.registers.clone(),
                        saved_substitution: self.substitution.clone(),
                        saved_control_stack: self.control_stack.clone(),
                        saved_environment_stack: self.environment_stack.clone(),
                        alternative_clauses,
                        uf_trail_len: self.uf.trail.len(),
                        saved_var_base: self.var_base,
                        saved_var_base_stack: self.var_base_stack.clone(),
                        saved_next_var: self.next_var,
                        call_level: self.control_stack.len(),
                    };
                    self.choice_stack.push(Box::new(cp));
                    self.pc = jump_to;
                    return Ok(());
                } else {
                    return Err(MachineError::NoIndexedClause(predicate, key_vec[0].clone()));
                }
            } else {
                return Err(MachineError::NoIndexEntry(predicate, key_vec[0].clone()));
            }
        } else {
            Err(MachineError::PredicateNotInIndex(predicate))
        }
    }

    pub fn execute_put_str(&mut self, register: usize, value: String) -> Result<(), MachineError> {
        if let Some(slot) = self.registers.get_mut(register) {
            *slot = Some(Term::Str(value));
            Ok(())
        } else {
            Err(MachineError::RegisterOutOfBounds(register))
        }
    }

    pub fn execute_get_str(&mut self, register: usize, value: String) -> Result<(), MachineError> {
        let term_option = self.registers.get(register).cloned()
            .ok_or(MachineError::RegisterOutOfBounds(register))?;
        match term_option {
            Some(term) => {
                let term_clone = term.clone();
                self.unify(&term_clone, &Term::Str(value.clone()))
                    .map_err(|_| MachineError::UnificationFailed(format!("Cannot unify {:?} with Str({})", term_clone, value)))?;
                let resolved = self.uf.resolve(&term);
                self.registers[register] = Some(resolved);
                Ok(())
            },
            None => Err(MachineError::UninitializedRegister(register)),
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
                    let mut alternatives = clauses.clone();
                    let jump_to = alternatives.remove(0);
                    let alternative_clauses = if alternatives.is_empty() { None } else { Some(alternatives) };
                    let cp = ChoicePoint {
                        saved_pc: self.pc,
                        saved_registers: self.registers.clone(),
                        saved_substitution: self.substitution.clone(),
                        saved_control_stack: self.control_stack.clone(),
                        saved_environment_stack: self.environment_stack.clone(),
                        alternative_clauses,
                        uf_trail_len: self.uf.trail.len(),
                        saved_var_base: self.var_base,
                        saved_var_base_stack: self.var_base_stack.clone(),
                        saved_next_var: self.next_var,
                        call_level: self.control_stack.len(),
                    };
                    self.choice_stack.push(Box::new(cp));
                    self.pc = jump_to;
                    return Ok(());
                } else {
                    return Err(MachineError::NoIndexedClause(predicate, key_vec[0].clone()));
                }
            } else {
                return Err(MachineError::NoIndexEntry(predicate, key_vec[0].clone()));
            }
        } else {
            Err(MachineError::PredicateNotInIndex(predicate))
        }
    }

    pub fn execute_tail_call(&mut self, predicate: String) -> Result<(), MachineError> {
        // For a tail call, the current environment frame (if any) is no longer
        // needed; discard it. Tail calls from a clause that never allocated an
        // environment are legal.
        self.environment_stack.pop();
        // The current clause activation is also over: restore the caller's
        // variable base so the tail-called clause stacks on top of it.
        if let Some(base) = self.var_base_stack.pop() {
            self.var_base = base;
        }

        // Tail call does not push a new control frame.
        // Instead, we simply update the program counter.
        if let Some(builtin) = self.builtins.get(&predicate) {
            builtin(self)
        } else if let Some(clauses) = self.predicate_table.get(&predicate) {
            if clauses.is_empty() {
                return Err(MachineError::PredicateClauseNotFound(predicate));
            }
            let mut alternatives = clauses.clone();
            let jump_to = alternatives.remove(0);
            // Only if there are alternative clauses, we push a choice point.
            if !alternatives.is_empty() {
                let cp = crate::machine::choice_point::ChoicePoint {
                    saved_pc: self.pc,
                    saved_registers: self.registers.clone(),
                    saved_substitution: self.substitution.clone(),
                    saved_control_stack: self.control_stack.clone(),
                    saved_environment_stack: self.environment_stack.clone(),
                    alternative_clauses: Some(alternatives),
                    uf_trail_len: self.uf.trail.len(),
                    saved_var_base: self.var_base,
                    saved_var_base_stack: self.var_base_stack.clone(),
                    saved_next_var: self.next_var,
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
        self.predicate_table.entry(predicate.clone()).or_insert_with(Vec::new).push(address);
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
                clauses.remove(pos);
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
        Ok(())
    }

    pub fn execute_enter_clause(&mut self, nvars: usize) -> Result<(), MachineError> {
        self.var_base_stack.push(self.var_base);
        self.var_base = self.next_var;
        self.next_var += nvars;
        Ok(())
    }

    /// Renames clause-relative variable offsets in `term` against the current base.
    fn rename_term(&self, term: &Term) -> Term {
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
        if let Some(slot) = self.registers.get_mut(register) {
            *slot = Some(renamed);
            Ok(())
        } else {
            Err(MachineError::RegisterOutOfBounds(register))
        }
    }

    pub fn execute_get_term(&mut self, register: usize, term: Term) -> Result<(), MachineError> {
        let goal = self.rename_term(&term);
        match self.registers.get(register) {
            Some(Some(existing)) => {
                let existing = existing.clone();
                self.unify(&existing, &goal)
                    .map_err(|_| MachineError::UnificationFailed(
                        format!("Cannot unify {:?} with {:?}", existing, goal)))?;
                let resolved = self.uf.resolve(&existing);
                self.registers[register] = Some(resolved);
                Ok(())
            },
            Some(None) => {
                self.registers[register] = Some(goal);
                Ok(())
            },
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
        if let Some(slot) = self.registers.get_mut(target) {
            *slot = Some(Term::Compound(functor, args));
            Ok(())
        } else {
            Err(MachineError::RegisterOutOfBounds(target))
        }
    }
}
