//! Clause-local storage allocation. For straight-line clauses,
//! a retry enters a new head or returns from a call. A value defined and
//! consumed between two calls can live in a scratch register. Anything
//! needed after a call (including a retry) needs a stable activation slot.
//! Registers hold cells, never addresses into the register bank itself.
use super::*;

// The high bit distinguishes register operands from compact heap offsets.
// Only the loader creates these operands. They are never encoded in a Cell.
pub(super) const TEMP: u32 = 1 << 31;

#[derive(Default)]
struct Lifetime {
    first: Option<usize>,
    last: usize,
    defined: bool,
}

#[derive(Clone, Copy)]
enum Access {
    Read,
    Define,
    UnifyResult,
}

fn expression(e: &mut AExpr, visit: &mut impl FnMut(&mut u32, Access)) {
    match e {
        AExpr::Var(v) => visit(v, Access::Read),
        AExpr::Int(_) => {}
        AExpr::Neg(a) => expression(a, visit),
        AExpr::Add(a, b)
        | AExpr::Sub(a, b)
        | AExpr::Mul(a, b)
        | AExpr::Div(a, b)
        | AExpr::Mod(a, b) => {
            expression(a, visit);
            expression(b, visit);
        }
    }
}

fn term(t: &mut CTerm, visit: &mut impl FnMut(&mut u32, Access)) {
    match t {
        CTerm::Var(v) => visit(v, Access::Read),
        CTerm::List(h, t) => {
            term(h, visit);
            term(t, visit);
        }
        CTerm::Struct(_, args) => {
            for arg in args {
                term(arg, visit);
            }
        }
        CTerm::Int(_) | CTerm::Atom(_) => {}
    }
}

// Shared by analysis and rewriting so both see exactly the same operands.
// This runs before instruction fusion and immediate arithmetic lowering.
fn operands(op: &mut Op, mut visit: impl FnMut(&mut u32, Access)) {
    use Access::*;
    match op {
        Op::Head { hops, .. } | Op::Call { hops, .. } | Op::TailCall { hops, .. } => {
            for h in Rc::make_mut(hops) {
                match h {
                    HOp::GetVar { loc, .. }
                    | HOp::GetVal { loc, .. }
                    | HOp::GetList { loc }
                    | HOp::GetAtom { loc, .. }
                    | HOp::GetStruct { loc, .. }
                    | HOp::GetInt { loc, .. } => {
                        if let Loc::Slot(v) = loc {
                            visit(v, Read);
                        }
                    }
                    HOp::PutStruct {
                        loc: Loc::Slot(v), ..
                    }
                    | HOp::PutList { loc: Loc::Slot(v) } => visit(v, Define),
                    _ => {}
                }
                match h {
                    HOp::GetVar { off, .. } | HOp::UVar { off } => visit(off, Define),
                    HOp::GetVal { off, .. } | HOp::UVal { off } | HOp::PutVar { off, .. } => {
                        visit(off, Read)
                    }
                    HOp::GetUnaryConstant { .. }
                    | HOp::GetUnaryVar { .. }
                    | HOp::GetUnaryValue { .. }
                    | HOp::GetBinaryConstant { .. }
                    | HOp::GetBinary { .. }
                    | HOp::GetTernary { .. }
                    | HOp::GetBinaryVars { .. }
                    | HOp::SplitList { .. }
                    | HOp::MatchListHead { .. }
                    | HOp::GetListPair { .. }
                    | HOp::PutSlots { .. }
                    | HOp::PutListPair { .. } => unreachable!("allocate before fusion"),
                    _ => {}
                }
            }
        }
        Op::Compare { lhs, rhs, .. } => {
            expression(lhs, &mut visit);
            expression(rhs, &mut visit);
        }
        Op::Is { expr, target, .. } => {
            expression(expr, &mut visit);
            if let CTerm::Var(v) = target {
                visit(v, UnifyResult);
            } else {
                term(target, &mut visit);
            }
        }
        Op::PutVar { off, .. } | Op::TypeTest { src: off, .. } => visit(off, Read),
        Op::CompareSlots { .. } | Op::CompareInt { .. } | Op::Offset { .. } => {
            unreachable!("allocate before lowering")
        }
        Op::Control(_)
        | Op::PutAtom { .. }
        | Op::Fact(_)
        | Op::Cut { .. }
        | Op::Fail
        | Op::Nop
        | Op::Halt
        | Op::Proceed => {}
    }
}

fn clause(code: &mut [Op], count: u32, args: u32) -> Option<usize> {
    if count >= TEMP {
        return None;
    }
    let mut life: Vec<_> = (0..count).map(|_| Lifetime::default()).collect();
    let mut chunk = 0;
    let mut valid = true;
    for op in &mut *code {
        operands(op, |v, access| {
            let Some(l) = life.get_mut(*v as usize) else {
                valid = false;
                return;
            };
            if l.first.is_none() {
                l.first = Some(chunk);
                l.defined = matches!(access, Access::Define | Access::UnifyResult);
            }
            l.last = chunk;
        });
        if matches!(op, Op::Call { .. } | Op::TailCall { .. }) {
            chunk += 1;
        }
    }
    if !valid {
        return None;
    }
    let mut permanent = 0;
    let mut widths = vec![0; chunk + 1];
    let mut slots = Vec::with_capacity(life.len());
    for l in &life {
        if l.defined && l.first == Some(l.last) {
            let width = &mut widths[l.last];
            slots.push(TEMP | *width);
            *width += 1;
        } else {
            slots.push(permanent);
            permanent += 1;
        }
    }
    for op in &mut *code {
        let mut assign = false;
        operands(op, |v, access| {
            let i = *v as usize;
            *v = slots[i];
            // A repeated is/2 must unify, even in a register. Read the
            // expression first, so X is X+1 still observes the old X.
            // A first write before any call is younger than every
            // choice point. Later permanent slots can be revisited by a
            // call retry and must still use trailed unification.
            assign |= matches!(access, Access::UnifyResult)
                && life[i]
                    .first
                    .is_some_and(|chunk| chunk == 0 || *v & TEMP != 0);
            life[i].first = None;
        });
        if let Op::Is { fresh, .. } = op {
            *fresh = assign;
        }
    }
    if let Op::Head { nvars, .. } = &mut code[0] {
        *nvars = permanent;
    }
    let width = widths.iter().copied().max().unwrap_or(0);
    if args.checked_add(width)? >= TEMP {
        return None;
    }
    let mut start = 0;
    for (i, w) in widths.into_iter().enumerate() {
        if start == code.len() {
            break;
        }
        let end = code[start..]
            .iter()
            .position(|op| matches!(op, Op::Call { .. } | Op::TailCall { .. }))
            .map_or(code.len(), |j| start + j + 1);
        debug_assert!(i == 0 || !matches!(code[start], Op::Head { .. }));
        coalesce(&mut code[start..end], w as usize, args);
        start = end;
    }
    Some(width as usize)
}

// Assign a temporary directly to an argument register if its lifetime
// fits between the last incoming read and the first outgoing write.
// Equal endpoints are allowed only for the copy being eliminated. Keep
// cycles (e.g. swapping arguments) in scratch space. All decisions are
// local to a straight-line interval, independent of the callee.
fn coalesce(code: &mut [Op], width: usize, args: u32) {
    if width == 0 {
        return;
    }
    // Bare register instructions do not describe their full argument
    // dependencies. Retain distinct scratch slots for such intervals.
    if code
        .iter()
        .any(|op| matches!(op, Op::PutAtom { .. } | Op::PutVar { .. }))
    {
        for op in code {
            operands(op, |v, _| {
                if *v & TEMP != 0 {
                    *v += args;
                }
            });
        }
        return;
    }
    let mut homes = vec![None; width];
    let mut occupied = vec![false; args as usize];
    let mut consumed = vec![0usize; args as usize];
    let mut defined = vec![0usize; width];
    if let Op::Head { hops, .. } = &code[0] {
        for (i, hop) in hops.iter().enumerate() {
            let pos = i + 1;
            match *hop {
                HOp::GetVar {
                    loc: Loc::Reg(r), ..
                }
                | HOp::GetVal {
                    loc: Loc::Reg(r), ..
                }
                | HOp::GetLiteral { reg: r, .. }
                | HOp::GetList { loc: Loc::Reg(r) }
                | HOp::GetInt {
                    loc: Loc::Reg(r), ..
                }
                | HOp::GetAtom {
                    loc: Loc::Reg(r), ..
                }
                | HOp::GetStruct {
                    loc: Loc::Reg(r), ..
                } => consumed[r as usize] = pos,
                _ => {}
            }
            if let HOp::GetVar { off, .. } | HOp::UVar { off } = *hop {
                if off & TEMP != 0 {
                    defined[(off ^ TEMP) as usize] = pos;
                }
            }
        }
    }
    // Only head definitions have a known start here. A later outgoing
    // write cannot clobber a value since each register is set once.
    if let Some(Op::Call { hops, .. } | Op::TailCall { hops, .. }) = code.last() {
        for hop in hops.iter() {
            if let HOp::PutVar { off, reg } = *hop {
                if off & TEMP == 0 {
                    continue;
                }
                let i = (off ^ TEMP) as usize;
                if defined[i] != 0 && defined[i] >= consumed[reg as usize] && homes[i].is_none() {
                    homes[i] = Some(reg);
                    occupied[reg as usize] = true;
                }
            }
        }
    }
    // An incoming register stays usable until its outgoing write. The
    // builder runs left to right, including nested argument fields.
    // Use strict inequality here so swaps cannot destroy a live input.
    let mut written = vec![usize::MAX; args as usize];
    let mut last_read = vec![0; width];
    if let Some(Op::Call { hops, .. } | Op::TailCall { hops, .. }) = code.last() {
        for (i, hop) in hops.iter().enumerate() {
            if let HOp::PutVar { off, .. } | HOp::UVal { off } = *hop {
                if off & TEMP != 0 {
                    last_read[(off ^ TEMP) as usize] = i + 1;
                }
            }
            match *hop {
                HOp::PutVar { reg, .. }
                | HOp::PutInt { reg, .. }
                | HOp::PutLiteral { reg, .. }
                | HOp::PutAtom { reg, .. }
                | HOp::PutStruct {
                    loc: Loc::Reg(reg), ..
                }
                | HOp::PutList { loc: Loc::Reg(reg) } => written[reg as usize] = i + 1,
                _ => {}
            }
        }
    }
    if let Op::Head { hops, .. } = &code[0] {
        for h in hops.iter() {
            if let HOp::GetVar {
                loc: Loc::Reg(r),
                off,
            } = *h
            {
                if off & TEMP != 0
                    && last_read[(off ^ TEMP) as usize] < written[r as usize]
                    && !occupied[r as usize]
                {
                    homes[(off ^ TEMP) as usize].get_or_insert(r);
                }
            }
        }
    }
    for op in code {
        operands(op, |v, _| {
            if *v & TEMP != 0 {
                let i = *v ^ TEMP;
                *v = TEMP | homes[i as usize].unwrap_or(args + i);
            }
        });
        if let Op::Head { hops, .. } | Op::Call { hops, .. } | Op::TailCall { hops, .. } = op {
            let keep = |h: &HOp| {
                !matches!(*h,
                HOp::GetVar {loc:Loc::Reg(reg),off}|HOp::PutVar {reg,off} if off==(TEMP|reg))
            };
            if !hops.iter().all(keep) {
                *hops = hops.iter().copied().filter(keep).collect();
            }
        }
    }
}

/// Local branches cross instruction boundaries, so using straight-line
/// lifetime analysis would reuse live slots. Keep the entire activation.
/// Marks must be private, single-assignment slots. Only a choice can loop
/// back to itself (repeat), after restoring its original trail.
fn control_block(block: &mut [Op], start: usize, count: u32) -> Option<()> {
    use std::collections::HashSet;
    let end = start + block.len();
    let mut marks = HashSet::new();
    for (i, op) in block.iter().enumerate() {
        match op {
            Op::Control(Control::Jump(pc) | Control::Choice(pc)) => {
                let target = *pc as usize;
                if target < start + i
                    || target >= end
                    || (target == start + i && matches!(op, Op::Control(Control::Jump(_))))
                {
                    return None;
                }
            }
            Op::Control(Control::Save(off)) if *off >= count || !marks.insert(*off) => return None,
            Op::Control(Control::Prune(off)) if *off >= count => return None,
            _ => {}
        }
    }
    for op in block {
        let mut valid = true;
        operands(op, |slot, _| {
            valid &= *slot < count && !marks.contains(slot)
        });
        if !valid {
            return None;
        }
    }
    Some(())
}

pub(super) fn allocate(ops: &mut [Op], args: u32, entry_vars: usize) -> Option<usize> {
    // Query variables remain addressable for output and top-level bindings.
    let mut width = 0;
    let mut start = ops
        .iter()
        .position(|op| matches!(op, Op::Head { .. } | Op::Fact(_)))
        .unwrap_or(ops.len());
    if ops[..start].iter().any(|op| matches!(op, Op::Control(_))) {
        control_block(&mut ops[..start], 0, entry_vars.try_into().ok()?)?;
    }
    while start < ops.len() {
        let nvars = match ops[start] {
            Op::Head { nvars, .. } => nvars,
            Op::Fact(_) => 0,
            _ => unreachable!("expected a clause boundary"),
        };
        let end = (start + 1..ops.len())
            .find(|&i| matches!(ops[i], Op::Head { .. } | Op::Fact(_)))
            .unwrap_or(ops.len());
        // A standalone immediate fact has no operands or scratch
        // registers. Still validate any trailing code after its return.
        if matches!(&ops[start..end], [Op::Fact(_), Op::Proceed]) {
            start = end;
            continue;
        }
        if ops[start..end]
            .iter()
            .any(|op| matches!(op, Op::Control(_)))
        {
            control_block(&mut ops[start..end], start, nvars)?;
        } else {
            width = width.max(clause(&mut ops[start..end], nvars, args)?);
        }
        start = end;
    }
    Some(width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::instruction_parser::parse_instructions;

    fn machine(source: &str) -> Tagged<()> {
        let code = parse_instructions(source).unwrap();
        Tagged::lower(&code).unwrap()
    }

    #[test]
    fn allocate_by_lifetime_across_unrelated_calls() {
        let m = machine(include_str!(
            "fixtures/allocate_by_lifetime_across_unrelated_calls.lam"
        ));
        // Only B crosses a call. The second arithmetic result reuses
        // scratch space that ceased to be live at the first call.
        let sizes: Vec<_> = m
            .code
            .0
            .iter()
            .filter_map(|op| match op {
                Op::Head { nvars, .. } => Some(*nvars),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, [1, 0]);
        assert_eq!(m.registers.len(), 8 + 2);
    }

    #[test]
    fn force_collection_after_materializing_escaping_variables() {
        let mut m = machine(include_str!(
            "fixtures/force_collection_after_materializing_escaping_variables.lam"
        ));
        collect_on_calls(&mut m);
    }

    #[test]
    fn collect_escaping_list_fields_across_tail_transfer_and_retry() {
        let mut m = machine(include_str!(
            "fixtures/collect_escaping_list_fields_across_tail_transfer_and_retry.lam"
        ));
        collect_on_calls(&mut m);
    }

    #[test]
    fn collect_nested_compounds_with_suspended_alternatives() {
        let mut m = machine(include_str!(
            "fixtures/collect_nested_compounds_with_suspended_alternatives.lam"
        ));
        collect_on_calls(&mut m);
    }

    #[test]
    fn literals_move_with_collections_and_survive_retries() {
        let mut m = machine(include_str!(
            "fixtures/literals_move_with_collections_and_survive_retries.lam"
        ));
        assert!(!m.storage.literals.is_empty());
        collect_on_calls(&mut m);
    }

    #[test]
    fn tail_recursion_into_a_cut_does_not_accumulate_frames() {
        let mut m = machine(include_str!(
            "fixtures/tail_recursion_into_a_cut_does_not_accumulate_frames.lam"
        ));
        let initial = m.control_stack.capacity();
        m.run().unwrap();
        assert_eq!(m.control_stack.capacity(), initial);
    }

    #[test]
    fn collect_with_local_branch_and_escaping_binding() {
        let mut m = machine(
            r#"
CALL_ARGS "=", V0, "pair"(V1, V1)
CHOICE_REL 2
CALL_ARGS "=", V1, "lost"
FAIL
CALL_ARGS "=", V0, "pair"("kept", "kept")
PUT_VAR R0, 1, "X"
HALT"#,
        );
        collect_on_calls(&mut m);
        assert_eq!(m.column(0).unwrap(), Term::str("kept"));
    }

    fn collect_on_calls(m: &mut Tagged<()>) {
        let ops = Rc::clone(&m.code.0);
        while !m.storage.halted && m.pc < ops.len() {
            let pc = m.pc;
            m.pc += 1;
            m.storage.gc_threshold = 0;
            if let Err(e) = m.execute(&ops[pc]) {
                assert!(e.is_failure(), "{e:?}");
                m.backtrack().unwrap();
            }
        }
    }
}
