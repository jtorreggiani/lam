//! Prolog-specific runtime lowering. The LAM's branch, frame, and binding
//! machinery remains shared; predicate naming and callable validation live here.
use crate::library::LibraryExt;
use crate::machine::{
    error_handling::MachineError,
    frame::{ExceptionHandler, Frame},
    instruction::Instruction,
    term::Term,
    unification::BindingStore,
};
use crate::Machine;
use crate::{
    ast::Term as Ast,
    compiler::{call_target, compile_meta_template},
};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

fn exception(formal: Term) -> MachineError {
    MachineError::Exception(Term::compound(
        "error",
        vec![formal, Term::Str("call".into())],
    ))
}
fn not_callable(term: &Term) -> MachineError {
    exception(Term::compound(
        "type_error",
        vec![Term::Str("callable".into()), term.clone()],
    ))
}

/// Convert using bindings at meta-call entry. Still-unbound subgoals become
/// opaque meta-calls; already-bound cuts participate in the enclosing scope.
fn skeleton(
    term: &Term,
    store: &BindingStore,
    leaves: &mut Vec<Term>,
    active: &mut HashSet<*const Term>,
) -> Result<Ast, MachineError> {
    let term = store.resolve_ref(term);
    match term {
        Term::Str(s) if matches!(s.as_ref(), "true" | "false" | "fail" | "!" | "repeat") => {
            Ok(Ast::Atom(s.to_string()))
        }
        Term::Compound(f, args)
            if (matches!(f.as_ref(), "," | ";" | "->") && args.len() == 2)
                || (f.as_ref() == "\\+" && args.len() == 1) =>
        {
            let identity = args.as_ptr();
            // Finite callable trees are supported. Reject a cyclic control
            // graph instead of recursing forever during conversion.
            if !active.insert(identity) {
                return Err(not_callable(term));
            }
            let children = args
                .iter()
                .map(|a| skeleton(a, store, leaves, active))
                .collect::<Result<_, _>>();
            active.remove(&identity);
            Ok(Ast::Compound(f.to_string(), children?))
        }
        Term::Const(_) | Term::Float(_) => Err(not_callable(term)),
        _ => {
            let name = format!("Meta{}", leaves.len());
            leaves.push(term.clone());
            Ok(Ast::Var(name))
        }
    }
}

pub(crate) trait RuntimeExt {
    fn execute_meta_call(&mut self, args: &[Term]) -> Result<(), MachineError>;
    fn invoke_prolog(&mut self, args: Vec<Term>) -> Result<(), MachineError>;
    fn start_meta_template(
        &mut self,
        ast: &Ast,
        leaves: Vec<Term>,
        handler: Option<Rc<ExceptionHandler>>,
    ) -> Result<(), MachineError>;
    fn copy_exception(&mut self, ball: &Term) -> (Term, Vec<(usize, Term)>);
    fn handle_exception(&mut self, ball: Term) -> Result<(), MachineError>;
}
impl RuntimeExt for Machine {
    fn execute_meta_call(&mut self, args: &[Term]) -> Result<(), MachineError> {
        if !(1..=8).contains(&args.len()) {
            return Err(MachineError::InvalidControlState(
                "META_CALL expects 1 to 8 terms".into(),
            ));
        }
        let args: Vec<_> = args.iter().map(|a| self.rename_term(a)).collect();
        self.invoke_prolog(args)
    }

    fn invoke_prolog(&mut self, mut args: Vec<Term>) -> Result<(), MachineError> {
        loop {
            let closure = self.uf.resolve_ref(&args[0]).clone();
            let (name, mut params) = match closure {
                Term::Var(_) => return Err(exception(Term::Str("instantiation_error".into()))),
                Term::Str(name) => (name, Vec::new()),
                Term::Compound(name, terms) => (name, terms.to_vec()),
                other => return Err(not_callable(&other)),
            };
            params.extend(args.into_iter().skip(1));
            if name.as_ref() == "call" && (1..=8).contains(&params.len()) {
                args = params;
                continue;
            }
            if name.as_ref() == "throw" && params.len() == 1 {
                let ball = self.uf.resolve_ref(&params[0]).clone();
                if matches!(ball, Term::Var(_)) {
                    return Err(exception(Term::Str("instantiation_error".into())));
                }
                return Err(MachineError::Exception(ball));
            }
            if name.as_ref() == "catch" && params.len() == 3 {
                let handler = Rc::new(ExceptionHandler {
                    return_pc: self.pc,
                    choice_depth: self.choice_stack.len(),
                    trail_len: self.change_trail.len(),
                    uf_trail_len: self.uf.trail.len(),
                    registers: self.registers.clone(),
                    frames: self.control_stack.clone(),
                    var_base_stack: self.var_base_stack.clone(),
                    var_base: self.var_base,
                    next_var: self.next_var,
                    catcher: params[1].clone(),
                    recovery: params[2].clone(),
                });
                return self.start_meta_template(
                    &Ast::Var("Meta0".into()),
                    vec![params[0].clone()],
                    Some(handler),
                );
            }
            let control = (params.is_empty()
                && matches!(name.as_ref(), "true" | "false" | "fail" | "!" | "repeat"))
                || (params.len() == 2 && matches!(name.as_ref(), "," | ";" | "->"))
                || (params.len() == 1 && name.as_ref() == "\\+");
            if control {
                let term = if params.is_empty() {
                    Term::Str(name)
                } else {
                    Term::Compound(name, params.into())
                };
                let mut leaves = Vec::new();
                let ast = skeleton(&term, &self.uf, &mut leaves, &mut HashSet::new())
                    .map_err(|_| not_callable(&term))?;
                return self.start_meta_template(&ast, leaves, None);
            }
            if super::library::supported(&name, params.len()) {
                return self.term_library(&name, &params);
            }
            let target = call_target(&name, params.len());
            self.registers
                .resize(self.registers.len().max(params.len()), None);
            for (i, term) in params.into_iter().enumerate() {
                self.set_register(i, Some(term))?;
            }
            return self
                .execute_call(target)
                .map_err(|e| self.host.normalize_prolog_error(e));
        }
    }

    fn start_meta_template(
        &mut self,
        ast: &Ast,
        leaves: Vec<Term>,
        handler: Option<Rc<ExceptionHandler>>,
    ) -> Result<(), MachineError> {
        let key = format!("{ast:?}");
        let address = if let Some(&address) = self.host.meta_templates.get(&key) {
            address
        } else {
            let code = compile_meta_template(ast, leaves.len())
                .map_err(|e| MachineError::InvalidControlState(e.to_string()))?;
            if self.host.meta_templates.is_empty() {
                // Preserve falling off the original program after appending code.
                self.code.push(Instruction::Halt);
            }
            let address = self.code.len();
            self.code.extend(code);
            self.sync_code();
            self.host.meta_templates.insert(key, address);
            address
        };
        self.registers
            .resize(self.registers.len().max(leaves.len()), None);
        for (i, term) in leaves.into_iter().enumerate() {
            self.set_register(i, Some(term))?;
        }
        self.push_frame(Frame {
            return_pc: self.pc,
            cut_boundary: self.choice_stack.len(),
            handler,
        });
        self.pc = address;
        Ok(())
    }

    /// Detach the exception's variable graph before unwinding the protected
    /// goal. Repeated and cyclic variables retain identity in the copy.
    fn copy_exception(&mut self, ball: &Term) -> (Term, Vec<(usize, Term)>) {
        fn copy(
            machine: &mut Machine,
            term: &Term,
            vars: &mut HashMap<usize, usize>,
            bindings: &mut Vec<(usize, Term)>,
        ) -> Term {
            match term {
                Term::Var(v) => {
                    if let Some(&fresh) = vars.get(v) {
                        return Term::Var(fresh);
                    }
                    let fresh = machine.next_var;
                    machine.next_var += 1;
                    vars.insert(*v, fresh);
                    if let Some(value) = machine.uf.binding(*v).cloned() {
                        let value = copy(machine, &value, vars, bindings);
                        bindings.push((fresh, value));
                    }
                    Term::Var(fresh)
                }
                Term::Compound(f, args) => Term::Compound(
                    f.clone(),
                    args.iter()
                        .map(|a| copy(machine, a, vars, bindings))
                        .collect(),
                ),
                other => other.clone(),
            }
        }
        let mut bindings = Vec::new();
        let result = copy(self, ball, &mut HashMap::new(), &mut bindings);
        (result, bindings)
    }

    fn handle_exception(&mut self, ball: Term) -> Result<(), MachineError> {
        let (ball, bindings) = self.copy_exception(&ball);
        let copied_end = self.next_var;
        loop {
            let handler = self
                .control_stack
                .iter()
                .rev()
                .find_map(|f| f.handler.clone());
            let Some(handler) = handler else {
                for (v, term) in &bindings {
                    self.uf.bind_owned(*v, term.clone())?;
                }
                return Err(MachineError::Exception(ball));
            };
            // Run scopes crossed by the throw before undoing setup bindings.
            super::cleanup::discard(self, handler.choice_depth, true)?;
            self.undo_changes_to(handler.trail_len);
            self.uf.undo_trail(handler.uf_trail_len);
            self.choice_stack.truncate(handler.choice_depth);
            self.registers[..handler.registers.len()].clone_from_slice(&handler.registers);
            self.control_stack.clone_from(&handler.frames);
            self.var_base_stack.clone_from(&handler.var_base_stack);
            self.var_base = handler.var_base;
            self.next_var = handler.next_var.max(copied_end);
            self.pc = handler.return_pc;
            for (v, term) in &bindings {
                self.uf.bind_owned(*v, term.clone())?;
            }
            match self.unify(&handler.catcher, &ball) {
                Ok(()) => return self.invoke_prolog(vec![handler.recovery.clone()]),
                Err(e) if e.is_failure() => {
                    self.uf.undo_trail(handler.uf_trail_len);
                }
                Err(e) => return Err(e),
            }
        }
    }
}
