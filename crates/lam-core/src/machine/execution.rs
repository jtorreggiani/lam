// src/machine/execution.rs
//! Execution methods for LAM instructions.
//!
//! # Unification
//!
//! General term unification is shared by all instruction forms. Compiled
//! head patterns can also match directly against a runtime value without
//! allocating a term for the head.
//!
//! # Backtracking model
//!
//! Reversible mutations either go through trailed helpers (`push_env`/
//! `pop_env`, local writes, variable bindings) or are covered by the
//! choice point's shallow snapshots (registers up to the predicate's
//! arity, control stack, var-base stack). `execute_fail` unwinds the
//! trails to the recorded positions and restores the snapshots; spent
//! choice points are recycled through a pool.

use std::rc::Rc;

use crate::machine::core::{CallTarget, Change, ClauseTag, Vm};
use crate::machine::frame::Frame;
use crate::machine::term::Term;
use crate::machine::host::Host;
use crate::machine::error_handling::MachineError;
use crate::machine::arithmetic;

impl<H: Host> Vm<H> {
    pub fn execute_put_const(&mut self, register: usize, value: i64) -> Result<(), MachineError> {
        self.set_register(register, Some(Term::Const(value)))
    }

    pub fn execute_put_var(&mut self, register: usize, var_id: usize, name: String) -> Result<(), MachineError> {
        let var_id = self.var_base + var_id;
        if register >= self.registers.len() {
            return Err(MachineError::RegisterOutOfBounds(register));
        }
        self.storage.variable_names.entry(var_id).or_insert(name);
        self.set_register(register, Some(Term::Var(var_id)))
    }

    pub fn execute_get_const(&mut self, register: usize, value: i64) -> Result<(), MachineError> {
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
        self.storage.variable_names.entry(var_id).or_insert(name);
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

    /// Materializes call-argument terms into the argument registers
    /// (register `i` receives argument `i`). Variables rename against the
    /// current base; ground constants copy; compounds rebuild their spine.
    pub(crate) fn materialize_args(&mut self, args: &[Term]) -> Result<(), MachineError> {
        for (i, arg) in args.iter().enumerate() {
            let value = match arg {
                Term::Var(off) => Term::Var(self.var_base + off),
                Term::Compound(_, _) => self.rename_term(arg),
                other => other.clone(),
            };
            self.set_register(i, Some(value))?;
        }
        Ok(())
    }

    /// Transfers control to a resolved call target. `tail` selects the
    /// tail-call protocol (no control frame).
    pub(crate) fn dispatch_target(&mut self, target: CallTarget<H>, tail: bool) -> Result<(), MachineError> {
        match target {
            CallTarget::Builtin(b) => b(self),
            CallTarget::Pred(clauses, tags, width) => {
                if tail {
                    self.tail_transfer(clauses, tags, width)
                } else {
                    self.call_user_predicate(clauses, tags, width)
                }
            },
            CallTarget::Err(e) => Err(e),
        }
    }

    /// Picks the clauses of a predicate that can match the current first
    /// argument (first-argument indexing). Returns the clause to jump to and,
    /// if more than one candidate remains, the choice-point clause list.
    fn select_clauses(
        &mut self,
        clauses: Rc<Vec<usize>>,
        tags: Rc<Vec<ClauseTag>>,
    ) -> Result<(usize, Option<(Rc<Vec<usize>>, usize)>), MachineError> {
        if clauses.len() == 1 {
            return Ok((clauses[0], None));
        }
        let arg = self.registers.get(0)
            .and_then(|slot| slot.as_ref())
            .map(|t| self.uf.resolve_ref(t));
        let mut first: Option<usize> = None;
        let mut rest: Vec<usize> = Vec::new();
        let mut matched = 0usize;
        for (i, &addr) in clauses.iter().enumerate() {
            if tags[i].matches(arg) {
                matched += 1;
                if first.is_none() {
                    first = Some(addr);
                } else {
                    rest.push(addr);
                }
            }
        }
        match first {
            // No clause head can possibly match: the call fails outright.
            None => Err(MachineError::UnificationFailed(String::new())),
            Some(jump_to) => {
                if rest.is_empty() {
                    // Determinate call: no choice point, and therefore no
                    // trailing while none existed before.
                    Ok((jump_to, None))
                } else if matched == clauses.len() {
                    // Every clause is a candidate: share the table's list.
                    Ok((jump_to, Some((clauses, 1))))
                } else {
                    Ok((jump_to, Some((Rc::new(rest), 0))))
                }
            },
        }
    }

    /// Transfers control to a user predicate: pushes the return frame, picks
    /// candidate clauses by first-argument indexing, and creates a choice
    /// point only when more than one candidate remains.
    /// `width`: how many argument registers a retry must restore (see
    /// `push_choice_point`); `usize::MAX` when unknown.
    pub(crate) fn call_user_predicate(&mut self, clauses: Rc<Vec<usize>>, tags: Rc<Vec<ClauseTag>>, width: usize) -> Result<(), MachineError> {
        let (jump_to, choice) = self.select_clauses(clauses, tags)?;
        self.push_frame(Frame { return_pc: self.pc, cut_boundary: self.choice_stack.len(), handler: None });
        if let Some((alternatives, next_alternative)) = choice {
            self.push_choice_point(alternatives, next_alternative, width);
        }
        self.pc = jump_to;
        Ok(())
    }

    pub fn execute_call(&mut self, predicate: String) -> Result<(), MachineError> {
        if let Some(&builtin) = self.storage.builtins.get(&predicate) {
            builtin(self)
        } else if let Some(entry) = self.predicate_table.get(&predicate) {
            if entry.clauses.is_empty() {
                return Err(MachineError::PredicateClauseNotFound(predicate));
            }
            let clauses = Rc::clone(&entry.clauses);
            let tags = Rc::clone(&entry.tags);
            let width = entry.width;
            self.call_user_predicate(clauses, tags, width)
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
        H::returned(self)
    }

    pub fn execute_choice(&mut self, alternative: usize) -> Result<(), MachineError> {
        self.push_choice_point(Rc::new(vec![alternative]), 0, usize::MAX);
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
        if let Some(env) = self.storage.environment_stack.last_mut() {
            if let Some(slot) = env.get_mut(index) {
                let old = std::mem::replace(slot, Some(value));
                if trailing {
                    self.storage.change_trail.push(Change::LocalWrite { index, old });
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
        if let Some(env) = self.storage.environment_stack.last() {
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
                let retry = cp.host_retry.take().map(|query| {
                    (query, cp.alternatives.clone(), cp.next_alternative)
                });
                let next_addr = cp.alternatives[cp.next_alternative];
                cp.next_alternative += 1;
                self.var_base = cp.saved_var_base;
                self.next_var = cp.saved_next_var;
                if retry.is_none() && cp.next_alternative < cp.alternatives.len() {
                    // More alternatives remain: keep the choice point (its
                    // trail positions stay valid because we just rewound to
                    // them) and restore from shallow copies. Only the saved
                    // register prefix needs restoring.
                    self.registers[..cp.saved_registers.len()].clone_from_slice(&cp.saved_registers);
                    self.control_stack.clone_from(&cp.saved_control_stack);
                    self.storage.var_base_stack.clone_from(&cp.saved_var_base_stack);
                    self.choice_stack.push(cp);
                } else {
                    // Last alternative or host retry: restore registers, swap
                    // the stack snapshots in (the spent buffers go back to
                    // the pool with their capacity).
                    for (i, slot) in cp.saved_registers.drain(..).enumerate() {
                        self.registers[i] = slot;
                    }
                    std::mem::swap(&mut self.control_stack, &mut cp.saved_control_stack);
                    std::mem::swap(&mut self.storage.var_base_stack, &mut cp.saved_var_base_stack);
                    self.recycle_choice_point(cp);
                    if self.choice_stack.is_empty() {
                        self.clear_trails();
                    }
                }
                if let Some(((resume_pc, query), clauses, start)) = retry {
                    self.pc = resume_pc;
                    match H::retry(self, query, clauses, start) {
                        Err(e) if e.is_failure() => continue,
                        result => return result,
                    }
                }
                self.pc = next_addr;
                return Ok(());
            }
            self.recycle_choice_point(cp);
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
        if let Some(index_map) = self.storage.index_table.get(&predicate) {
            if let Some(clauses) = index_map.get(&key_vec) {
                if !clauses.is_empty() {
                    let jump_to = clauses[0];
                    let alternatives = Rc::new(clauses.clone());
                    self.push_choice_point(alternatives, 1, usize::MAX);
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
        if let Some(index_map) = self.storage.index_table.get(&predicate) {
            if let Some(clauses) = index_map.get(&key_vec) {
                if !clauses.is_empty() {
                    let jump_to = clauses[0];
                    let alternatives = Rc::new(clauses.clone());
                    self.push_choice_point(alternatives, 1, usize::MAX);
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
        if let Some(&builtin) = self.storage.builtins.get(&predicate) {
            builtin(self)
        } else if let Some(entry) = self.predicate_table.get(&predicate) {
            if entry.clauses.is_empty() {
                return Err(MachineError::PredicateClauseNotFound(predicate));
            }
            let clauses = Rc::clone(&entry.clauses);
            let tags = Rc::clone(&entry.tags);
            let (jump_to, choice) = self.select_clauses(clauses, tags)?;
            if let Some(frame) = self.control_stack.last_mut() { frame.cut_boundary = self.choice_stack.len(); }
            if let Some((alternatives, next_alternative)) = choice {
                self.push_choice_point(alternatives, next_alternative, usize::MAX);
            }
            self.pc = jump_to;
            Ok(())
        } else {
            Err(MachineError::PredicateNotFound(predicate))
        }
    }

    pub fn execute_assert_clause(&mut self, predicate: String, address: usize) -> Result<(), MachineError> {
        // Add the clause address (and its index tag) to the predicate table.
        self.register_predicate(predicate.clone(), address);
        // If the predicate is already indexed, update all keys in the index table.
        if let Some(index_map) = self.storage.index_table.get_mut(&predicate) {
             for (_key, clause_list) in index_map.iter_mut() {
                  clause_list.push(address);
             }
        }
        Ok(())
    }

    pub fn execute_retract_clause(&mut self, predicate: String, address: usize) -> Result<(), MachineError> {
        self.storage.call_gen += 1;
        if let Some(entry) = self.predicate_table.get_mut(&predicate) {
            if let Some(pos) = entry.clauses.iter().position(|&a| a == address) {
                Rc::make_mut(&mut entry.clauses).remove(pos);
                Rc::make_mut(&mut entry.tags).remove(pos);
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
        let boundary = self.control_stack.last().map_or(0, |f| f.cut_boundary);
        self.prune(boundary)
    }

    pub fn execute_enter_clause(&mut self, nvars: usize) -> Result<(), MachineError> {
        self.storage.var_base_stack.push(self.var_base);
        self.var_base = self.next_var;
        self.next_var += nvars;
        Ok(())
    }

    /// Renames clause-relative variable offsets in `term` against the current base.
    pub fn rename_term(&self, term: &Term) -> Term {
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
        self.get_term_pattern(register, &term)
    }

    /// Unifies an instruction-embedded pattern (variables are clause-relative
    /// offsets) directly against a runtime term, WITHOUT materializing a
    /// renamed copy of the pattern. Pattern variables bind to Rc-shared
    /// subterms of `against`; a renamed term is only built in construction
    /// mode (when `against` resolves to an unbound variable).
    pub(crate) fn unify_pattern(&mut self, pattern: &Term, against: &Term) -> Result<(), MachineError> {
        match pattern {
            Term::Var(off) => {
                let id = self.var_base + off;
                match self.uf.binding(id) {
                    None => {
                        let val = self.uf.resolve(against);
                        if let Term::Var(v) = val {
                            if v == id {
                                return Ok(());
                            }
                            return self.uf.bind_owned(id, Term::Var(v));
                        }
                        self.uf.bind_owned(id, val)
                    },
                    Some(bound) => {
                        let bound = bound.clone();
                        self.unify(&bound, against)
                    },
                }
            },
            Term::Const(n) => {
                match self.uf.resolve_ref(against) {
                    Term::Const(m) => {
                        if m == n {
                            Ok(())
                        } else {
                            Err(MachineError::UnificationFailed(String::new()))
                        }
                    },
                    Term::Var(v) => {
                        let v = *v;
                        self.uf.bind_owned(v, Term::Const(*n))
                    },
                    _ => Err(MachineError::UnificationFailed(String::new())),
                }
            },
            Term::Str(s) => {
                match self.uf.resolve_ref(against) {
                    Term::Str(t) => {
                        if t == s {
                            Ok(())
                        } else {
                            Err(MachineError::UnificationFailed(String::new()))
                        }
                    },
                    Term::Var(v) => {
                        let v = *v;
                        let s = s.clone();
                        self.uf.bind_owned(v, Term::Str(s))
                    },
                    _ => Err(MachineError::UnificationFailed(String::new())),
                }
            },
            Term::Compound(f, args) => {
                // Resolve the target; cloning is cheap (Rc handles) and
                // releases the borrow on the binding store.
                let target = if matches!(against, Term::Var(_)) {
                    self.uf.resolve(against)
                } else {
                    against.clone()
                };
                match target {
                    Term::Var(v) => {
                        // Construction mode: materialize the pattern once.
                        let built = self.rename_term(pattern);
                        self.uf.bind_owned(v, built)
                    },
                    Term::Compound(g, bargs) => {
                        if args.len() != bargs.len()
                            || !(Rc::ptr_eq(f, &g) || *f == g)
                        {
                            return Err(MachineError::UnificationFailed(String::new()));
                        }
                        for (p, b) in args.iter().zip(bargs.iter()) {
                            self.unify_pattern(p, b)?;
                        }
                        Ok(())
                    },
                    _ => Err(MachineError::UnificationFailed(String::new())),
                }
            },
            other => {
                let built = self.rename_term(other);
                self.unify(&built, against)
            },
        }
    }

    /// GetTerm against a register using in-place pattern unification.
    pub(crate) fn get_term_pattern(&mut self, register: usize, pattern: &Term) -> Result<(), MachineError> {
        match self.registers.get(register) {
            Some(Some(existing)) => {
                let existing = existing.clone();
                self.unify_pattern(pattern, &existing)
            },
            Some(None) => {
                let built = self.rename_term(pattern);
                self.set_register(register, Some(built))
            },
            None => Err(MachineError::RegisterOutOfBounds(register)),
        }
    }

    /// Fused clause head: begins the activation, then pattern-unifies every
    /// argument register in place.
    pub fn execute_clause_head(&mut self, nvars: usize, patterns: &[Term]) -> Result<(), MachineError> {
        self.storage.var_base_stack.push(self.var_base);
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
    }

    /// Fused call: materializes each argument into its register, then calls.
    /// (`step()` uses the same path with a per-call-site resolution cache.)
    pub fn execute_call_args(&mut self, predicate: &str, args: &[Term]) -> Result<(), MachineError> {
        let target = self.resolve_call_target(predicate);
        self.materialize_args(args)?;
        self.dispatch_target(target, false)
    }

    /// Clause selection + transfer without pushing a control frame
    /// (tail-call protocol).
    pub(crate) fn tail_transfer(&mut self, clauses: Rc<Vec<usize>>, tags: Rc<Vec<ClauseTag>>, width: usize) -> Result<(), MachineError> {
        let (jump_to, choice) = self.select_clauses(clauses, tags)?;
        if let Some(frame) = self.control_stack.last_mut() { frame.cut_boundary = self.choice_stack.len(); }
        if let Some((alternatives, next_alternative)) = choice {
            self.push_choice_point(alternatives, next_alternative, width);
        }
        self.pc = jump_to;
        Ok(())
    }

    /// Fused tail call: materializes arguments (against the CURRENT clause's
    /// base), ends this activation, then transfers control without pushing a
    /// frame. The callee returns through the caller's frame.
    pub fn execute_tail_call_args(&mut self, predicate: &str, args: &[Term]) -> Result<(), MachineError> {
        let target = self.resolve_call_target(predicate);
        self.materialize_args(args)?;
        // The current clause activation ends here.
        self.leave_clause();
        self.dispatch_target(target, true)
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

impl<H: Host> Vm<H> {
    fn relative_target(&self, offset: isize) -> Result<usize, MachineError> {
        self.pc.checked_add_signed(offset).filter(|pc| *pc <= self.code.len())
            .ok_or_else(|| MachineError::InvalidControlState("Relative branch is outside the program".into()))
    }
    pub fn execute_jump_relative(&mut self, offset: isize) -> Result<(), MachineError> {
        self.pc = self.relative_target(offset)?;
        Ok(())
    }
    pub fn execute_choice_relative(&mut self, offset: isize) -> Result<(), MachineError> {
        let target = self.relative_target(offset)?;
        self.execute_choice(target)
    }
    pub fn execute_save_choice(&mut self, var_id: usize) -> Result<(), MachineError> {
        // Compiler-reserved variables use the same scope and rollback rules
        // as ordinary clause variables; no separate mutable mark stack.
        self.uf.bind_owned(self.var_base + var_id, Term::Const(self.choice_stack.len() as i64))
    }
    pub fn execute_cut_to(&mut self, var_id: usize) -> Result<(), MachineError> {
        let mark = Term::Var(self.var_base + var_id);
        self.prune_mark(match self.uf.resolve_ref(&mark) {
            Term::Const(n) => Some(*n),
            _ => None,
        })
    }
}

impl<H: Host> super::driver::Prune for Vm<H> {
    fn before_prune(&mut self, depth: usize) -> Result<(), MachineError> {
        H::discard(self, depth, false)
    }
    fn after_prune(&mut self) {
        if self.choice_stack.is_empty() { self.clear_trails(); }
    }
}
