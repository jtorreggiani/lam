//! Clause-local storage allocation. The heap tier has straight-line clauses:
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
                    HOp::SplitList { .. }
                    | HOp::MatchListHead { .. }
                    | HOp::GetListPair { .. }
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
        Op::CompareInt { .. } | Op::Offset { .. } => unreachable!("allocate before lowering"),
        Op::PutAtom { .. }
        | Op::Assert { .. }
        | Op::Fact(_)
        | Op::Cut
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
            assign |=
                matches!(access, Access::UnifyResult) && *v & TEMP != 0 && life[i].first.is_some();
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
    // If no argument builder writes to a register we can leave an
    // incoming variable there for the entire interval.
    let out_width = match code.last() {
        Some(Op::Call { hops, .. } | Op::TailCall { hops, .. }) => hops
            .iter()
            .filter(|h| {
                matches!(
                    h,
                    HOp::PutVar { .. }
                        | HOp::PutInt { .. }
                        | HOp::PutAtom { .. }
                        | HOp::PutStruct {
                            loc: Loc::Reg(_),
                            ..
                        }
                        | HOp::PutList { loc: Loc::Reg(_) }
                )
            })
            .count(),
        _ => 0,
    };
    if let Op::Head { hops, .. } = &code[0] {
        for h in hops.iter() {
            if let HOp::GetVar {
                loc: Loc::Reg(r),
                off,
            } = *h
            {
                if off & TEMP != 0 && (r as usize) >= out_width && !occupied[r as usize] {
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

pub(super) fn allocate(ops: &mut [Op], args: u32) -> Option<usize> {
    // Query variables remain addressable for output and top-level bindings.
    let mut width = 0;
    let mut start = 0;
    while start < ops.len() {
        let Op::Head { nvars, .. } = ops[start] else {
            start += 1;
            continue;
        };
        let end = (start + 1..ops.len())
            .find(|&i| matches!(ops[i], Op::Head { .. }))
            .unwrap_or(ops.len());
        width = width.max(clause(&mut ops[start..end], nvars, args)?);
        start = end;
    }
    Some(width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prolog::compiler::compile_prolog;

    fn machine(source: &str) -> HeapMachine {
        let (code, _) = compile_prolog(source).unwrap();
        HeapMachine::try_new(&code).unwrap()
    }

    #[test]
    fn allocate_by_lifetime_across_unrelated_calls() {
        let m = machine("check(A,B) :- T is A*2, ok(T), U is B-3, ok(U). ok(_).");
        // Only B crosses a call. The second arithmetic result reuses
        // scratch space that ceased to be live at the first call.
        let sizes: Vec<_> = m
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Head { nvars, .. } => Some(*nvars),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, [1, 0]);
        assert_eq!(m.regs.len(), 8 + 2);
    }

    #[test]
    fn force_collection_after_materializing_escaping_variables() {
        let mut m = machine(
            "make(pair(X,X),wrap(Y),[Y|Z],Z).
           choose(bad). choose(good).
           check(P,Q,L,T) :- choose(X), P=pair(a,a), Q=wrap(b), L=[b,c], T=[c], X=good.
           main :- make(P,Q,L,T), check(P,Q,L,T).",
        );
        collect_on_calls(&mut m);
    }

    #[test]
    fn collect_escaping_list_fields_across_tail_transfer_and_retry() {
        let mut m = machine(
            "choose(bad). choose(good).
             link([X|T],[X|U],R) :- capture([U|T],R).
             capture([A|B],pair(A,B)).
             main :- choose(K), link(L,M,R), L=[K|left], M=[good|right], R=pair(right,left).",
        );
        collect_on_calls(&mut m);
    }

    fn collect_on_calls(m: &mut HeapMachine) {
        let ops = Rc::clone(&m.ops);
        while !m.halted && m.pc < ops.len() {
            let pc = m.pc;
            m.pc += 1;
            m.gc_threshold = 0;
            if let Err(e) = m.execute(&ops[pc]) {
                assert!(e.is_failure(), "{e:?}");
                m.backtrack().unwrap();
            }
        }
    }
}
