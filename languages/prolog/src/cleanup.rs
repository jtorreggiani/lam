//! A protected meta-call owns one retry marker below its alternatives.
//! Exhaustion restores the marker snapshot. Successful commitment keeps
//! current bindings. A throw restores the bindings at the end of setup.
use crate::machine::{error_handling::MachineError, instruction::Instruction, term::Term};
use crate::{ast::Term as Ast, host::Retry, runtime::RuntimeExt, solutions::import_term, Machine};
use std::rc::Rc;

type Result<T> = std::result::Result<T, MachineError>;

// Execute setup and cleanup once in private control stacks. The sentinel
// keeps the parent's binding trail intact even if the nested goal cuts.
pub(crate) fn once(m: &mut Machine, goal: &Term) -> Result<()> {
    m.with_isolated_search(|child, dest, next| {
        child.pc = child
            .code
            .iter()
            .position(|i| matches!(i, Instruction::Halt))
            .unwrap_or(child.code.len());
        child.push_choice_point(Rc::new(Vec::new()), 0, 0);
        let result = child
            .start_meta_template(&Ast::Var("Meta0".into()), vec![goal.clone()], None)
            .and_then(|()| child.run())
            .and_then(|()| discard(child, 0, false));
        match result {
            Ok(()) => {
                std::mem::swap(dest, &mut child.uf);
                *next = child.next_var;
                Ok(())
            }
            Err(MachineError::NoChoicePoint) => Err(MachineError::UnificationFailed(String::new())),
            Err(MachineError::Exception(ball)) => Err(MachineError::Exception(import_term(
                dest, next, &child.uf, &ball,
            ))),
            Err(e) => Err(e),
        }
    })
}

pub(crate) fn start(m: &mut Machine, args: &[Term]) -> Result<()> {
    once(m, &args[0])?;
    // Setup may instantiate Cleanup. Check it before the protected goal runs.
    match m.uf.resolve_ref(&args[2]) {
        Term::Var(_) => return Err(crate::library::instantiation()),
        Term::Str(_) | Term::Compound(_, _) => {}
        other => return Err(crate::library::type_error("callable", other)),
    }
    // Host retries resume through the VM's ordinary rollback machinery.
    m.push_choice_point(Rc::new(vec![m.pc]), 0, usize::MAX);
    m.choice_stack.last_mut().unwrap().host_retry =
        Some((m.pc, Rc::new(Retry::Cleanup(args[2].clone()))));
    m.start_meta_template(&Ast::Var("Meta0".into()), vec![args[1].clone()], None)
}

pub(crate) fn finalize(m: &mut Machine, goal: &Term) -> Result<()> {
    match once(m, goal) {
        Err(e) if e.is_failure() => Ok(()),
        other => other,
    }
}

fn marker(m: &Machine, index: usize) -> Option<Term> {
    match m.choice_stack[index].host_retry.as_ref()?.1.as_ref() {
        Retry::Cleanup(goal) => Some(goal.clone()),
        Retry::Database(_) => None,
    }
}

pub(crate) fn returned(m: &mut Machine) -> Result<()> {
    if let Some(cp) = m.choice_stack.last() {
        if cp.call_level == m.control_stack.len() {
            if let Some(goal) = marker(m, m.choice_stack.len() - 1) {
                m.choice_stack.pop();
                finalize(m, &goal)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn discard(m: &mut Machine, depth: usize, unwind: bool) -> Result<()> {
    // Uncaught exceptions may still reference bindings made by Goal.
    // Cleanup sees the setup snapshot, but the enclosing search must be
    // able to import the original exception graph after we return.
    let mut saved = None;
    let mut result = Ok(());
    for index in (depth..m.choice_stack.len()).rev() {
        if let Some(goal) = marker(m, index) {
            let trail = m.choice_stack[index].uf_trail_len;
            m.choice_stack.truncate(index);
            if unwind {
                saved.get_or_insert_with(|| (m.uf.clone(), m.next_var));
                m.uf.undo_trail(trail);
            }
            let cleanup = finalize(m, &goal);
            if !unwind && result.is_ok() {
                result = cleanup;
            }
        }
    }
    if let Some((bindings, next)) = saved {
        m.uf = bindings;
        m.next_var = next;
    }
    result
}
