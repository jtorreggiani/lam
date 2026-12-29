// src/machine/heap.rs
//! The tagged-word heap engine: a WAM-style execution core.
//!
//! This is LAM's fast engine. It executes the fused instruction tier the
//! Prolog compiler emits, translated at load time into integer-indexed ops.
//! The legacy boxed-`Term` machine (`core.rs`) remains the reference
//! implementation and serves hand-written `.lam` programs and the public
//! API; `main.rs` runs compiled Prolog here and falls back to the legacy
//! machine if a program uses instructions this engine does not know.
//!
//! # Representation
//!
//! Everything lives in flat vectors of small `Copy` values:
//!
//! - **Cells** are single 64-bit words: a 3-bit tag plus a payload
//!   (heap address, atom id, or immediate integer). A term is a cell;
//!   copying a term is copying a word.
//! - **The heap** is a `Vec<Cell>`. A fresh variable is a cell pointing at
//!   itself (`REF(a)` stored at address `a`); binding writes the cell.
//!   Structures and list cells are contiguous runs of cells.
//! - **The trail** records only addresses (4-byte entries): the machine
//!   binds only unbound cells, so undoing a binding is `heap[a] = REF(a)`.
//!   Bindings above the newest choice point's heap boundary are not trailed
//!   at all — truncation will reclaim them.
//! - **Backtracking truncates the heap**: every structure and variable
//!   created since the choice point is reclaimed in O(1).
//!
//! Atoms and predicate names are interned to integer ids at load time, so
//! the interpreter loop performs no string hashing or comparison.

mod index;
mod allocate;
use allocate::TEMP;
use index::{Candidates, Index};
use std::rc::Rc;
use crate::machine::arithmetic::{binary, negate, checked_integer};

/// Heap cells before the first collection is considered (64K cells = 512KB).
const GC_INITIAL_THRESHOLD: usize = 1 << 16;

use crate::machine::core::FxHashMap;
use crate::machine::error_handling::MachineError;
use crate::machine::instruction::{CmpOp, Instruction};
use crate::machine::term::Term;

// ---------------------------------------------------------------------------
// Cells
// ---------------------------------------------------------------------------

const TAG_BITS: u64 = 3;
const TAG_MASK: u64 = 0b111;

const TAG_REF: u64 = 0; // payload: heap address; unbound iff heap[a] == REF(a)
const TAG_STR: u64 = 1; // payload: address of a FUN cell, args follow it
const TAG_LIS: u64 = 2; // payload: address of [head, tail] cell pair
const TAG_ATM: u64 = 3; // payload: atom id
const TAG_INT: u64 = 4; // payload: 61-bit signed immediate
const TAG_FUN: u64 = 5; // payload: atom id << 16 | arity (heap-only)
const TAG_EMPTY: u64 = 6; // uninitialized register
const TAG_FWD: u64 = 7; // GC forwarding pointer (only during collection)

/// One tagged machine word.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Cell(u64);

impl Cell {
    #[inline(always)]
    fn tag(self) -> u64 {
        self.0 & TAG_MASK
    }
    #[inline(always)]
    fn addr(self) -> usize {
        (self.0 >> TAG_BITS) as usize
    }
    #[inline(always)]
    fn int(self) -> i64 {
        (self.0 as i64) >> TAG_BITS
    }
    #[inline(always)]
    fn r#ref(a: usize) -> Cell {
        Cell(((a as u64) << TAG_BITS) | TAG_REF)
    }
    #[inline(always)]
    fn str(a: usize) -> Cell {
        Cell(((a as u64) << TAG_BITS) | TAG_STR)
    }
    #[inline(always)]
    fn lis(a: usize) -> Cell {
        Cell(((a as u64) << TAG_BITS) | TAG_LIS)
    }
    #[inline(always)]
    fn atm(id: u32) -> Cell {
        Cell(((id as u64) << TAG_BITS) | TAG_ATM)
    }
    #[inline(always)]
    fn immediate(v: i64) -> Cell {
        Cell(((v as u64) << TAG_BITS) | TAG_INT)
    }
    #[inline(always)]
    fn fun(atom: u32, arity: usize) -> Cell {
        Cell(((((atom as u64) << 16) | arity as u64) << TAG_BITS) | TAG_FUN)
    }
    #[inline(always)]
    fn fun_atom(self) -> u32 {
        (self.0 >> (TAG_BITS + 16)) as u32
    }
    #[inline(always)]
    fn fun_arity(self) -> usize {
        ((self.0 >> TAG_BITS) & 0xFFFF) as usize
    }
    #[inline(always)]
    fn fwd(a: usize) -> Cell {
        Cell(((a as u64) << TAG_BITS) | TAG_FWD)
    }
    const EMPTY: Cell = Cell(TAG_EMPTY);
}

// ---------------------------------------------------------------------------
// Compiled (load-time) forms
// ---------------------------------------------------------------------------

/// A term template with atoms resolved to ids. `Var` offsets are relative to
/// the running clause's variable base.
#[derive(Debug, Clone)]
enum CTerm {
    Var(u32),
    Int(i64),
    Atom(u32),
    /// Cons cell: compiled from '.'/2 so lists use the 2-cell LIS layout.
    List(Box<CTerm>, Box<CTerm>),
    Struct(u32, Box<[CTerm]>),
}

/// Compiled arithmetic expression (mirror of dispatch::CExpr over CTerm).
#[derive(Debug, Clone)]
enum AExpr {
    Int(i64),
    Var(u32),
    Add(Box<AExpr>, Box<AExpr>),
    Sub(Box<AExpr>, Box<AExpr>),
    Mul(Box<AExpr>, Box<AExpr>),
    Div(Box<AExpr>, Box<AExpr>),
    Mod(Box<AExpr>, Box<AExpr>),
    Neg(Box<AExpr>),
}

/// Source/target location for a flattened term micro-op.
#[derive(Debug, Clone, Copy)]
enum Loc {
    Reg(u32),
    /// Clause-relative variable slot (used for nested compounds, which are
    /// lifted into hidden slots at flatten time).
    Slot(u32),
}

/// One micro-op of a flattened head-match or argument-build stream.
///
/// Patterns and call arguments are compiled into flat `Copy` arrays of
/// these (classic WAM get/unify/put/set instructions): matching and
/// building run as a single linear loop with an explicit read/write mode —
/// no recursion, no pointer-chasing through pattern trees.
#[derive(Debug, Clone, Copy)]
enum HOp {
    // --- head: match a location against a pattern component ---
    /// First occurrence of a variable: store the cell directly.
    GetVar { off: u32, loc: Loc },
    /// Repeat occurrence: full unification.
    GetVal { off: u32, loc: Loc },
    GetAtom { atom: u32, loc: Loc },
    GetInt { val: i64, loc: Loc },
    /// Enter list mode (read if bound, write if unbound); 2 U-ops follow.
    GetList { loc: Loc },
    /// Both fields define registers. A fresh variable that escapes through
    /// a list still needs its own heap cell outside the two list fields.
    SplitList { reg: u32, head: u32, tail: u32 },
    /// Unify a live register with the head and define the tail register.
    MatchListHead { reg: u32, head: u32, tail: u32 },
    GetListPair { loc: Loc, head: u32, tail: u32, fresh_head: bool, fresh_tail: bool },
    /// Enter structure mode; `arity` U-ops follow.
    GetStruct { fun: u32, arity: u32, loc: Loc },
    // --- body: write a call-argument register ---
    PutVar { off: u32, reg: u32 },
    PutAtom { atom: u32, reg: u32 },
    PutInt { val: i64, reg: u32 },
    /// Build a list cell into `loc`; 2 U-ops follow in write mode.
    PutList { loc: Loc },
    PutListPair { loc: Loc, head: u32, tail: u32 },
    PutStruct { fun: u32, arity: u32, loc: Loc },
    // --- subterm ops under the active mode ---
    /// read: store the next cell into the slot; write: emit a slot handle.
    UVar { off: u32 },
    /// read: unify the next cell with the slot; write: emit the slot's value.
    UVal { off: u32 },
    UAtom { atom: u32 },
    UInt { val: i64 },
}

/// First-argument index keys: one u64 per clause, compared against the
/// classified first call argument with a single equality test.
///
/// - `ANY_KEY` (all ones) matches every argument.
/// - Atom/integer clauses use the argument cell's exact bit pattern.
/// - Structure clauses use the FUN cell's bit pattern — precise
///   functor/arity indexing for free.
/// - List clauses use a reserved key that no real cell can produce.
const ANY_KEY: u64 = u64::MAX;
const LIS_KEY: u64 = (1 << TAG_BITS) | TAG_FWD; // FWD-tagged: never a value

/// Classifies a dereferenced first argument. `None` (unbound or absent)
/// matches every clause.
#[inline(always)]
fn arg_key(heap: &[Cell], d: Cell) -> Option<u64> {
    match d.tag() {
        TAG_ATM | TAG_INT => Some(d.0),
        TAG_LIS => Some(LIS_KEY),
        TAG_STR => Some(heap[d.addr()].0),
        _ => None, // REF (unbound) or EMPTY
    }
}

#[inline(always)]
fn key_matches(tag: u64, key: Option<u64>) -> bool {
    tag == ANY_KEY || key.map_or(true, |k| tag == k)
}

/// Call destination, resolved at load time.
#[derive(Debug, Clone, Copy)]
enum Target {
    Builtin(Builtin),
    Pred(u32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Builtin {
    Write,
    Nl,
    Halt,
    Unify, // '='
    Is,
    Cmp(CmpOp),
    Type(u8),
    Print,      // debug: ignore quietly
    PrintSubst, // debug: ignore quietly
}

/// A successful match may also prepare the arguments of the immediately
/// following tail call. Failures always go through ordinary backtracking.
#[derive(Debug, Clone, Copy)]
enum HeadExit {
    Next,
    Return,
    Tail { pred: u32, by_tag: [u32; 5] },
}

// Only immediate arguments in register order can bypass location decoding.
// Repeated variables, compounds and non-facts retain the normal match stream.
fn fact_row(hops: &[HOp], arity: u32) -> Option<Rc<[Cell]>> {
    if hops.len() != arity as usize { return None; }
    hops.iter().enumerate().map(|(i, h)| match *h {
        HOp::GetAtom { atom, loc: Loc::Reg(r) } if r as usize == i => Some(Cell::atm(atom)),
        HOp::GetInt { val, loc: Loc::Reg(r) } if r as usize == i => Some(Cell::immediate(val)),
        _ => None,
    }).collect()
}

// A known outer tag can rule out every clause but one. The target still
// executes its complete head (including constant and functor checks).
// References, overlapping keys and unclassified arguments use normal entry.
fn tag_targets(pred: &Pred) -> [u32; 5] {
    let mut targets = [u32::MAX; 5];
    if pred.width == 0 { return targets; }
    for tag in [TAG_STR, TAG_LIS, TAG_ATM, TAG_INT] {
        let mut choices = pred.tags.iter().zip(&pred.clauses).filter(|(&key, _)| {
            key == ANY_KEY || match tag {
                TAG_STR => Cell(key).tag() == TAG_FUN,
                TAG_LIS => key == LIS_KEY,
                _ => Cell(key).tag() == tag,
            }
        });
        if let Some((_, &addr)) = choices.next() {
            if choices.next().is_none() { targets[tag as usize] = addr; }
        }
    }
    targets
}

/// One executable op. Translation is 1:1 with the source instructions, so
/// clause addresses carry over unchanged.
#[derive(Debug, Clone)]
enum Op {
    /// Allocate `nvars` permanent slots and run the match stream. `arity` is the number
    /// of argument registers the head consumes.
    Head { nvars: u32, arity: u32, prefix: u32, exit: HeadExit, hops: Rc<[HOp]> },
    /// A fact consisting solely of immediate argument values.
    Fact(Rc<[Cell]>),
    /// Fused call: run the flattened argument-build stream, then transfer.
    Call { target: Target, hops: Rc<[HOp]> },
    /// Fused last call: like Call but pushes no frame.
    TailCall { target: Target, hops: Rc<[HOp]> },
    Compare { op: CmpOp, lhs: AExpr, rhs: AExpr },
    Is { target: CTerm, expr: AExpr, fresh: bool },
    Offset { dst: u32, src: u32, delta: i64, fresh: bool },
    CompareInt { op: CmpOp, src: u32, value: i64 },
    TypeTest { mask: u8, src: u32 },
    /// Register a clause (preamble). Tag key and width are precomputed.
    Assert { pred: u32, addr: u32 },
    /// Query-output helpers.
    PutAtom { reg: u32, atom: u32 },
    PutVar { reg: u32, off: u32 },
    Proceed,
    Cut,
    Fail,
    Nop,
    Halt,
}

#[derive(Debug, Default)]
struct Pred {
    name: Rc<str>,
    clauses: Vec<u32>,
    /// First-argument index key per clause (see `ANY_KEY`).
    tags: Vec<u64>,
    indexes: Box<[Index]>,
    /// Argument registers a retry must restore (max head arity).
    width: u32,
}

// ---------------------------------------------------------------------------
// Runtime structures
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Frame {
    parent: u32,
    ret_pc: u32,
    cut_boundary: usize,
    var_base: u32,
    /// Variable-block length of the suspended activation (GC root info).
    nvars: u32,
}

#[derive(Debug, Clone, Copy)]
struct ChoicePoint {
    pred: u32,
    /// Next clause index to try in the predicate's clause list.
    next: u32,
    remaining: Candidates,
    /// Restoration points.
    heap_len: u32,
    trail_len: u32,
    frame_len: u32,
    var_base: u32,
    /// Variable-block length of the activation that made the call (GC root).
    var_nvars: u32,
    /// Saved argument registers live in `arg_bank[arg_start..arg_start+arg_count]`.
    arg_start: u32,
    arg_count: u32,
    frame: u32,
    cut_boundary: usize,
}

/// The tagged-heap machine.
pub struct HeapMachine {
    /// Immutable after load; Rc so the run loop can borrow ops while the
    /// machine mutates (no per-step op clone).
    ops: Rc<[Op]>,
    pc: usize,
    halted: bool,

    heap: Vec<Cell>,
    regs: Vec<Cell>,
    frames: Vec<Frame>,
    cps: Vec<ChoicePoint>,
    /// Flat bank of saved argument registers for the choice points.
    arg_bank: Vec<Cell>,
    /// One-based top of the active continuation chain. Returned frames
    /// remain in the arena while a choice point can still resume them.
    frame: u32,
    cut_boundary: usize,
    /// Trailed binding addresses (old value is always `REF(addr)`).
    trail: Vec<u32>,
    /// Heap boundary of the newest choice point; bindings below it are
    /// trailed, bindings above will be reclaimed by truncation. 0 when no
    /// choice point exists (nothing needs trailing).
    hb: usize,
    var_base: usize,
    /// Variable-block length of the current activation (GC root info).
    cur_nvars: usize,
    /// GC trigger: collect at the next call once the heap
    /// reaches this many cells. Grows with the live set.
    gc_threshold: usize,
    /// Retired semispace, kept to reuse its capacity next collection.
    spare_heap: Vec<Cell>,

    preds: Vec<Pred>,
    atoms: Vec<Rc<str>>,
    /// Reused scratch for iterative unification.
    unify_stack: Vec<(Cell, Cell)>,
    /// stdout buffer for `write`/`nl` (flushed on drop/halt via print).
    out: String,
    output_operators: crate::prolog::operators::Operators,
}

// ---------------------------------------------------------------------------
// Load-time translation
// ---------------------------------------------------------------------------

struct Loader {
    atoms: Vec<Rc<str>>,
    atom_ids: FxHashMap<Rc<str>, u32>,
    preds: Vec<Pred>,
    pred_ids: FxHashMap<Rc<str>, u32>,
}

impl Loader {
    fn atom(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.atom_ids.get(s) {
            return id;
        }
        let rc: Rc<str> = Rc::from(s);
        let id = self.atoms.len() as u32;
        self.atoms.push(Rc::clone(&rc));
        self.atom_ids.insert(rc, id);
        id
    }

    fn pred(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.pred_ids.get(name) {
            return id;
        }
        let rc: Rc<str> = Rc::from(name);
        let id = self.preds.len() as u32;
        self.preds.push(Pred { name: Rc::clone(&rc), ..Pred::default() });
        self.pred_ids.insert(rc, id);
        id
    }

    fn cterm(&mut self, t: &Term) -> Option<CTerm> {
        Some(match t {
            Term::Var(off) => CTerm::Var(*off as u32),
            Term::Const(n) => CTerm::Int(checked_integer(*n).ok()?),
            Term::Str(s) if &**s == "pi" => return None,
            Term::Str(s) => CTerm::Atom(self.atom(s)),
            Term::Compound(f, args) if &**f == "." && args.len() == 2 => CTerm::List(
                Box::new(self.cterm(&args[0])?),
                Box::new(self.cterm(&args[1])?),
            ),
            Term::Compound(f, _) if matches!(&**f, "/" | "div" | "rem" | "**" | "^" | "abs" | "sign" | "float" | "floor" | "ceiling" | "round" | "truncate" | "float_integer_part" | "float_fractional_part" | "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2" | "exp" | "log" | "min" | "max" | "xor" | "<<" | ">>" | "/\\" | "\\/" | "\\") => return None,
            Term::Compound(f, args) if &**f == "+" && args.len() == 1 => return None,
            Term::Compound(f, args) => {
                let fun = self.atom(f);
                let cargs: Option<Box<[CTerm]>> = args.iter().map(|a| self.cterm(a)).collect();
                CTerm::Struct(fun, cargs?)
            },
            // Lambda/exotic variants are not executable here.
            _ => return None,
        })
    }

    fn aexpr(&mut self, t: &Term) -> Option<AExpr> {
        Some(match t {
            Term::Const(n) => AExpr::Int(checked_integer(*n).ok()?),
            Term::Var(off) => AExpr::Var(*off as u32),
            Term::Compound(op, args) if args.len() == 2 => {
                let a = Box::new(self.aexpr(&args[0])?);
                let b = Box::new(self.aexpr(&args[1])?);
                match &**op {
                    "+" => AExpr::Add(a, b),
                    "-" => AExpr::Sub(a, b),
                    "*" => AExpr::Mul(a, b),
                    "//" => AExpr::Div(a, b),
                    "mod" => AExpr::Mod(a, b),
                    _ => return None,
                }
            },
            Term::Compound(op, args) if args.len() == 1 && &**op == "-" => {
                AExpr::Neg(Box::new(self.aexpr(&args[0])?))
            },
            _ => return None,
        })
    }

    fn target(&mut self, name: &str) -> Target {
        match name {
            "var" => Target::Builtin(Builtin::Type(1 << TAG_REF)),
            "nonvar" => Target::Builtin(Builtin::Type(!(1 << TAG_REF))),
            "integer" | "number" => Target::Builtin(Builtin::Type(1 << TAG_INT)),
            // Programs containing float cells fall back at load time.
            "float" => Target::Builtin(Builtin::Type(0)),
            "atom" => Target::Builtin(Builtin::Type(1 << TAG_ATM)),
            "atomic" => Target::Builtin(Builtin::Type((1 << TAG_ATM) | (1 << TAG_INT))),
            "compound" => Target::Builtin(Builtin::Type((1 << TAG_LIS) | (1 << TAG_STR))),
            "callable" => Target::Builtin(Builtin::Type((1 << TAG_LIS) | (1 << TAG_STR) | (1 << TAG_ATM))),
            "write" => Target::Builtin(Builtin::Write),
            "nl" => Target::Builtin(Builtin::Nl),
            "halt" => Target::Builtin(Builtin::Halt),
            "=" => Target::Builtin(Builtin::Unify),
            "is" => Target::Builtin(Builtin::Is),
            "print" => Target::Builtin(Builtin::Print),
            "print_subst" => Target::Builtin(Builtin::PrintSubst),
            _ => {
                if let Some(op) = CmpOp::from_symbol(name) {
                    Target::Builtin(Builtin::Cmp(op))
                } else {
                    Target::Pred(self.pred(name))
                }
            },
        }
    }
}

/// Per-clause flattening state: which variable offsets have occurred (for
/// the first-occurrence GetVar/UVar fast path) and the next hidden slot.
struct ClauseCtx {
    seen: Vec<bool>,
    hidden_next: u32,
}

impl ClauseCtx {
    fn new(natural_nvars: u32) -> ClauseCtx {
        ClauseCtx { seen: vec![false; natural_nvars as usize], hidden_next: natural_nvars }
    }

    fn first_occurrence(&mut self, off: u32) -> bool {
        let i = off as usize;
        if i >= self.seen.len() {
            self.seen.resize(i + 1, false);
        }
        let first = !self.seen[i];
        self.seen[i] = true;
        first
    }

    fn hidden(&mut self) -> u32 {
        let h = self.hidden_next;
        self.hidden_next += 1;
        if (h as usize) >= self.seen.len() {
            self.seen.resize(h as usize + 1, false);
        }
        self.seen[h as usize] = true;
        h
    }
}

/// Flattens a head pattern matched against `loc` into `out`.
fn flatten_match(ct: &CTerm, loc: Loc, out: &mut Vec<HOp>, ctx: &mut ClauseCtx) {
    match ct {
        CTerm::Var(off) => {
            if ctx.first_occurrence(*off) {
                out.push(HOp::GetVar { off: *off, loc });
            } else {
                out.push(HOp::GetVal { off: *off, loc });
            }
        },
        CTerm::Int(n) => out.push(HOp::GetInt { val: *n, loc }),
        CTerm::Atom(a) => out.push(HOp::GetAtom { atom: *a, loc }),
        CTerm::List(h, t) => {
            out.push(HOp::GetList { loc });
            let mut pending: Vec<(u32, &CTerm)> = Vec::new();
            flatten_sub(h, out, &mut pending, ctx);
            flatten_sub(t, out, &mut pending, ctx);
            for (hid, sub) in pending {
                flatten_match(sub, Loc::Slot(hid), out, ctx);
            }
        },
        CTerm::Struct(f, args) => {
            out.push(HOp::GetStruct { fun: *f, arity: args.len() as u32, loc });
            let mut pending: Vec<(u32, &CTerm)> = Vec::new();
            for a in args.iter() {
                flatten_sub(a, out, &mut pending, ctx);
            }
            for (hid, sub) in pending {
                flatten_match(sub, Loc::Slot(hid), out, ctx);
            }
        },
    }
}

/// Emits the subterm op for one component of a list/structure group.
/// Nested compounds are captured into a hidden slot and matched afterwards.
fn flatten_sub<'a>(
    ct: &'a CTerm,
    out: &mut Vec<HOp>,
    pending: &mut Vec<(u32, &'a CTerm)>,
    ctx: &mut ClauseCtx,
) {
    match ct {
        CTerm::Var(off) => {
            if ctx.first_occurrence(*off) {
                out.push(HOp::UVar { off: *off });
            } else {
                out.push(HOp::UVal { off: *off });
            }
        },
        CTerm::Int(n) => out.push(HOp::UInt { val: *n }),
        CTerm::Atom(a) => out.push(HOp::UAtom { atom: *a }),
        _ => {
            let hid = ctx.hidden();
            out.push(HOp::UVar { off: hid });
            pending.push((hid, ct));
        },
    }
}

/// Flattens a call argument built into register `reg`. Nested compounds are
/// built bottom-up into hidden slots.
fn flatten_build(ct: &CTerm, reg: u32, out: &mut Vec<HOp>, ctx: &mut ClauseCtx) {
    match ct {
        CTerm::Var(off) => out.push(HOp::PutVar { off: *off, reg }),
        CTerm::Int(n) => out.push(HOp::PutInt { val: *n, reg }),
        CTerm::Atom(a) => out.push(HOp::PutAtom { atom: *a, reg }),
        _ => flatten_build_into(ct, Loc::Reg(reg), out, ctx),
    }
}

fn flatten_build_into(ct: &CTerm, loc: Loc, out: &mut Vec<HOp>, ctx: &mut ClauseCtx) {
    // Children first (bottom-up), so their slots are ready when emitted.
    let subs: Vec<&CTerm> = match ct {
        CTerm::List(h, t) => vec![h, t],
        CTerm::Struct(_, args) => args.iter().collect(),
        _ => unreachable!("flatten_build_into is only called for compounds"),
    };
    let mut sub_ops: Vec<HOp> = Vec::with_capacity(subs.len());
    for sub in subs {
        match sub {
            CTerm::Var(off) => sub_ops.push(HOp::UVal { off: *off }),
            CTerm::Int(n) => sub_ops.push(HOp::UInt { val: *n }),
            CTerm::Atom(a) => sub_ops.push(HOp::UAtom { atom: *a }),
            _ => {
                let hid = ctx.hidden();
                flatten_build_into(sub, Loc::Slot(hid), out, ctx);
                sub_ops.push(HOp::UVal { off: hid });
            },
        }
    }
    match ct {
        CTerm::List(..) => out.push(HOp::PutList { loc }),
        CTerm::Struct(f, args) => {
            out.push(HOp::PutStruct { fun: *f, arity: args.len() as u32, loc })
        },
        _ => unreachable!(),
    }
    out.extend_from_slice(&sub_ops);
}

fn offset(expr: &AExpr) -> Option<(u32, i64)> {
    let (a, b, sign) = match expr {
        AExpr::Add(a, b) => (a, b, 1),
        AExpr::Sub(a, b) => (a, b, -1),
        _ => return None,
    };
    match (&**a, &**b) {
        (AExpr::Var(x), AExpr::Int(k)) => Some((*x, k * sign)),
        _ => None,
    }
}

fn head_key(op: &Op, arg: u32) -> u64 {
    let Op::Head { hops, .. } = op else { return ANY_KEY };
    for hop in hops.iter() {
        match *hop {
            HOp::GetInt { val, loc: Loc::Reg(r) } if r == arg => return Cell::immediate(val).0,
            HOp::GetAtom { atom, loc: Loc::Reg(r) } if r == arg => return Cell::atm(atom).0,
            HOp::GetList { loc: Loc::Reg(r) } if r == arg => return LIS_KEY,
            HOp::GetStruct { fun, arity, loc: Loc::Reg(r) } if r == arg =>
                return Cell::fun(fun, arity as usize).0,
            _ => {}
        }
    }
    ANY_KEY
}

impl HeapMachine {
    /// Translates a compiled program. Returns `None` if it uses instructions
    /// outside the fused tier (the caller falls back to the legacy engine).
    pub fn try_new(code: &[Instruction]) -> Option<HeapMachine> {
        let mut ld = Loader {
            atoms: Vec::new(),
            atom_ids: FxHashMap::default(),
            preds: Vec::new(),
            pred_ids: FxHashMap::default(),
        };

        // Pass 1: translate instructions into term templates (1:1, so clause
        // addresses carry over).
        enum Pre {
            Head { nvars: u32, patterns: Box<[CTerm]> },
            Call { target: Target, args: Box<[CTerm]>, tail: bool },
            Compare { op: CmpOp, lhs: AExpr, rhs: AExpr },
            Is { target: CTerm, expr: AExpr },
            Assert { pred: u32, addr: u32 },
            PutAtom { reg: u32, atom: u32 },
            PutVar { reg: u32, off: u32 },
            Proceed,
            Cut,
            Fail,
            Nop,
    Halt,
        }
        let mut pre = Vec::with_capacity(code.len());
        for instr in code {
            let p = match instr {
                Instruction::ClauseHead { nvars, patterns } => {
                    let pats: Option<Box<[CTerm]>> =
                        patterns.iter().map(|p| ld.cterm(p)).collect();
                    Pre::Head { nvars: *nvars as u32, patterns: pats? }
                },
                Instruction::CallArgs { predicate, args } => {
                    let cargs: Option<Box<[CTerm]>> = args.iter().map(|a| ld.cterm(a)).collect();
                    Pre::Call { target: ld.target(predicate), args: cargs?, tail: false }
                },
                Instruction::TailCallArgs { predicate, args } => {
                    let cargs: Option<Box<[CTerm]>> = args.iter().map(|a| ld.cterm(a)).collect();
                    Pre::Call { target: ld.target(predicate), args: cargs?, tail: true }
                },
                Instruction::Call { predicate } => {
                    Pre::Call { target: ld.target(predicate), args: Box::from([]), tail: false }
                },
                Instruction::Compare { op, lhs, rhs } => {
                    Pre::Compare { op: *op, lhs: ld.aexpr(lhs)?, rhs: ld.aexpr(rhs)? }
                },
                Instruction::IsTerm { target, expr } => {
                    Pre::Is { target: ld.cterm(target)?, expr: ld.aexpr(expr)? }
                },
                Instruction::ClauseInfo { .. } => Pre::Nop,
                Instruction::AssertClause { predicate, address } => {
                    Pre::Assert { pred: ld.pred(predicate), addr: *address as u32 }
                },
                Instruction::PutStr { register, value } => {
                    Pre::PutAtom { reg: *register as u32, atom: ld.atom(value) }
                },
                Instruction::PutVar { register, var_id, .. } => {
                    Pre::PutVar { reg: *register as u32, off: *var_id as u32 }
                },
                Instruction::Proceed => Pre::Proceed,
                Instruction::Cut => Pre::Cut,
                Instruction::Fail => Pre::Fail,
                Instruction::Halt => Pre::Halt,
                // Anything else is the legacy tier.
                _ => return None,
            };
            pre.push(p);
        }

        // Natural variable count of the entry segment (ops before the first
        // clause head run at variable base 0).
        let mut entry_natural = 0usize;
        for p in &pre {
            match p {
                Pre::Head { .. } => break,
                Pre::Call { args, .. } => {
                    for a in args.iter() {
                        entry_natural = entry_natural.max(max_var(a) + 1);
                    }
                },
                Pre::Is { target, expr } => {
                    entry_natural = entry_natural.max(max_var(target) + 1);
                    entry_natural = entry_natural.max(max_avar(expr) + 1);
                },
                Pre::Compare { lhs, rhs, .. } => {
                    entry_natural = entry_natural.max(max_avar(lhs) + 1);
                    entry_natural = entry_natural.max(max_avar(rhs) + 1);
                },
                Pre::PutVar { off, .. } => {
                    entry_natural = entry_natural.max(*off as usize + 1);
                },
                _ => {},
            }
        }

        // Pass 2: flatten patterns/arguments into micro-op streams, tracking
        // a per-clause context so nested compounds get hidden slots and the
        // clause's variable count is patched to include them.
        let mut ops: Vec<Op> = Vec::with_capacity(pre.len());
        let mut ctx = ClauseCtx::new(entry_natural as u32);
        // Index of the Head op the current context belongs to (None = entry).
        let mut ctx_head: Option<usize> = None;
        let mut entry_vars = entry_natural;

        macro_rules! finish_ctx {
            () => {
                match ctx_head {
                    Some(h) => {
                        if let Op::Head { nvars, .. } = &mut ops[h] {
                            *nvars = ctx.hidden_next;
                        }
                    },
                    None => entry_vars = ctx.hidden_next as usize,
                }
            };
        }

        for p in pre {
            let op = match p {
                Pre::Head { nvars, patterns } => {
                    finish_ctx!();
                    ctx = ClauseCtx::new(nvars);
                    ctx_head = Some(ops.len());
                    let mut hops = Vec::new();
                    for (i, pat) in patterns.iter().enumerate() {
                        flatten_match(pat, Loc::Reg(i as u32), &mut hops, &mut ctx);
                    }
                    Op::Head {
                        nvars,
                        arity: patterns.len() as u32,
                        prefix: 0,
                        exit: HeadExit::Next,
                        hops: Rc::from(hops),
                    }
                },
                Pre::Call { target, args, tail } => {
                    let mut hops = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        flatten_build(a, i as u32, &mut hops, &mut ctx);
                    }
                    if tail {
                        Op::TailCall { target, hops: Rc::from(hops) }
                    } else {
                        Op::Call { target, hops: Rc::from(hops) }
                    }
                },
                Pre::Compare { op, lhs, rhs } => Op::Compare { op, lhs, rhs },
                Pre::Is { target, expr } => Op::Is { target, expr, fresh: false },
                Pre::Assert { pred, addr } => {
                    Op::Assert { pred, addr }
                },
                Pre::PutAtom { reg, atom } => Op::PutAtom { reg, atom },
                Pre::PutVar { reg, off } => Op::PutVar { reg, off },
                Pre::Proceed => Op::Proceed,
                Pre::Cut => Op::Cut,
                Pre::Fail => Op::Fail,
                Pre::Nop => Op::Nop,
                Pre::Halt => Op::Halt,
            };
            ops.push(op);
        }
        finish_ctx!();

        // The compiler emits a static registration preamble. Build dispatch
        // tables once. Non-preamble assertions require the dynamic engine.
        let mut entry = 0;
        for i in 0..ops.len() {
            if let Op::Assert { pred, addr, .. } = ops[i] {
                let head = ops.get(addr as usize)?;
                let tag = head_key(head, 0);
                let width = match head {
                    Op::Head { arity, .. } => *arity,
                    _ => u32::MAX,
                };
                if i == entry {
                    let p = &mut ld.preds[pred as usize];
                    p.tags.push(tag);
                    p.clauses.push(addr);
                    p.width = p.width.max(width);
                    entry += 1;
                } else {
                    return None;
                }
            } else if i == entry && matches!(ops[i], Op::Nop) {
                entry += 1;
            }
        }
        for pred in &mut ld.preds {
            pred.indexes = Index::build(pred, &ops);
        }
        // Register file: widest op footprint.
        let mut nregs = 8usize;
        for op in &ops {
            match op {
                Op::Head { arity, .. } => nregs = nregs.max(*arity as usize),
                Op::Call { hops, .. } | Op::TailCall { hops, .. } => {
                    for h in hops.iter() {
                        match h {
                            HOp::PutVar { reg, .. }
                            | HOp::PutAtom { reg, .. }
                            | HOp::PutInt { reg, .. } => nregs = nregs.max(*reg as usize + 1),
                            HOp::PutList { loc: Loc::Reg(r) }
                            | HOp::PutStruct { loc: Loc::Reg(r), .. } => {
                                nregs = nregs.max(*r as usize + 1)
                            },
                            _ => {},
                        }
                    }
                },
                Op::PutAtom { reg, .. } | Op::PutVar { reg, .. } => {
                    nregs = nregs.max(*reg as usize + 1)
                },
                _ => {},
            }
        }

        // Unary tag tests neither allocate nor transfer control. Reading
        // their operand in place allows liveness across the test.
        for op in &mut ops {
            if let Op::Call {target: Target::Builtin(Builtin::Type(mask)), hops} = op {
                if let [HOp::PutVar {off, reg: 0}] = hops.as_ref() {
                    *op = Op::TypeTest {mask: *mask, src: *off};
                }
            }
        }
        let ntemps = allocate::allocate(&mut ops, nregs as u32)?;

        // Lower builders first so that a head can absorb the complete
        // argument stream of its immediately following tail call.
        let targets: Vec<_> = ld.preds.iter().map(tag_targets).collect();
        for op in &mut ops {
            if let Op::Call { hops, .. } | Op::TailCall { hops, .. } = op {
                if !hops.iter().any(|h| matches!(h, HOp::PutList { .. })) { continue; }
                let mut rest = hops.as_ref();
                let mut out = Vec::with_capacity(rest.len());
                while !rest.is_empty() {
                    if let [HOp::PutList { loc }, HOp::UVal { off: head }, HOp::UVal { off: tail }, more @ ..] = rest {
                        out.push(HOp::PutListPair { loc: *loc, head: *head, tail: *tail });
                        rest = more;
                    } else {
                        out.push(rest[0]);
                        rest = &rest[1..];
                    }
                }
                *hops = Rc::from(out);
            }
        }
        for i in 0..ops.len() {
            let (here, after) = ops[i..].split_first_mut()?;
            match here {
                Op::Head { nvars, arity, prefix, hops, exit } => {
                    if *nvars == 0 && matches!(after.first(), Some(Op::Proceed)) {
                        if let Some(row) = fact_row(hops, *arity) {
                            *here = Op::Fact(row);
                            continue;
                        }
                    }
                    *exit = match after.first() {
                        Some(Op::Proceed) => HeadExit::Return,
                        Some(Op::TailCall { target: Target::Pred(p), .. }) =>
                            HeadExit::Tail { pred: *p, by_tag: targets[*p as usize] },
                        _ => HeadExit::Next,
                    };
                    // The compiler numbers fresh head variables in encounter
                    // order. Initialize the leading block from registers once.
                    while matches!(hops.get(*prefix as usize),
                        Some(HOp::GetVar {off, loc: Loc::Reg(r)}) if *off == *prefix && *r == *prefix)
                    {
                        *prefix += 1;
                    }
                    let mut rest = &hops[*prefix as usize..];
                    let mut fused = Vec::with_capacity(rest.len());
                    while !rest.is_empty() {
                        if let [HOp::GetList {loc}, a, b, more @ ..] = rest {
                            let variable = |op: &HOp| match *op {
                                HOp::UVar {off} => Some((off, true)),
                                HOp::UVal {off} => Some((off, false)),
                                _ => None,
                            };
                            if let (Some((head, fresh_head)), Some((tail, fresh_tail))) =
                                (variable(a), variable(b))
                            {
                                fused.push(match *loc {
                                    Loc::Reg(reg) if fresh_tail && head & TEMP != 0 && tail & TEMP != 0 => {
                                        let (head, tail) = (head ^ TEMP, tail ^ TEMP);
                                        if fresh_head { HOp::SplitList { reg, head, tail } }
                                        else { HOp::MatchListHead { reg, head, tail } }
                                    }
                                    _ => HOp::GetListPair {loc: *loc, head, tail, fresh_head, fresh_tail},
                                });
                                rest = more;
                                continue;
                            }
                        }
                        fused.push(rest[0]);
                        rest = &rest[1..];
                    }
                    if let Some(Op::TailCall { target: Target::Pred(_), hops: args }) = after.first() {
                        fused.extend_from_slice(args);
                    }
                    *hops = Rc::from(fused);
                }
                Op::Is {target: CTerm::Var(dst), expr, fresh} => {
                    if let Some((src, delta)) = offset(expr) {
                        *here = Op::Offset {dst: *dst, src, delta, fresh: *fresh};
                    }
                }
                Op::Compare {op: cmp, lhs: AExpr::Var(src), rhs: AExpr::Int(value)} =>
                    *here = Op::CompareInt {op: *cmp, src: *src, value: *value},
                _ => {}
            }
        }

        // Pre-allocate the entry segment's variables at the heap bottom.
        let mut heap = Vec::with_capacity(1024);
        for i in 0..entry_vars {
            heap.push(Cell::r#ref(i));
        }

        Some(HeapMachine {
            ops: Rc::from(ops),
            pc: entry,
            halted: false,
            heap,
            regs: vec![Cell::EMPTY; nregs + ntemps],
            frames: Vec::with_capacity(64),
            cps: Vec::with_capacity(64),
            arg_bank: Vec::with_capacity(256),
            frame: 0,
            cut_boundary: 0,
            trail: Vec::with_capacity(256),
            hb: 0,
            var_base: 0,
            cur_nvars: entry_vars,
            gc_threshold: GC_INITIAL_THRESHOLD,
            spare_heap: Vec::new(),
            preds: ld.preds,
            atoms: ld.atoms,
            unify_stack: Vec::with_capacity(32),
            out: String::new(),
            output_operators: Default::default(),
        })
    }

    // -----------------------------------------------------------------
    // Heap primitives
    // -----------------------------------------------------------------

    /// Follows REF chains to the representative cell.
    #[inline(always)]
    fn deref(&self, mut c: Cell) -> Cell {
        while c.tag() == TAG_REF {
            let next = self.heap[c.addr()];
            if next == c {
                return c; // unbound
            }
            c = next;
        }
        c
    }

    /// Binds the unbound variable at `a` to `c`, trailing if it predates the
    /// newest choice point (younger bindings die with heap truncation).
    #[inline(always)]
    fn bind(&mut self, a: usize, c: Cell) {
        if a < self.hb {
            self.trail.push(a as u32);
        }
        self.heap[a] = c;
    }

    // -----------------------------------------------------------------
    // Unification
    // -----------------------------------------------------------------

    fn unify(&mut self, a: Cell, b: Cell) -> bool {
        // Fast path: variable/constant pairs need no stack.
        let d1 = self.deref(a);
        let d2 = self.deref(b);
        if d1 == d2 {
            return true;
        }
        match (d1.tag(), d2.tag()) {
            (TAG_REF, TAG_REF) => {
                if d1.addr() < d2.addr() {
                    self.bind(d2.addr(), d1);
                } else {
                    self.bind(d1.addr(), d2);
                }
                return true;
            },
            (TAG_REF, _) => {
                self.bind(d1.addr(), d2);
                return true;
            },
            (_, TAG_REF) => {
                self.bind(d2.addr(), d1);
                return true;
            },
            (TAG_INT, _) | (TAG_ATM, _) => return false, // d1 != d2 established
            _ => {},
        }
        debug_assert!(self.unify_stack.is_empty());
        self.unify_stack.push((d1, d2));
        while let Some((a, b)) = self.unify_stack.pop() {
            let d1 = self.deref(a);
            let d2 = self.deref(b);
            if d1 == d2 {
                continue;
            }
            match (d1.tag(), d2.tag()) {
                (TAG_REF, TAG_REF) => {
                    // Bind the younger to the older: the younger cell may be
                    // reclaimed by truncation, the older one won't dangle.
                    if d1.addr() < d2.addr() {
                        self.bind(d2.addr(), d1);
                    } else {
                        self.bind(d1.addr(), d2);
                    }
                },
                (TAG_REF, _) => self.bind(d1.addr(), d2),
                (_, TAG_REF) => self.bind(d2.addr(), d1),
                (TAG_INT, TAG_INT) | (TAG_ATM, TAG_ATM) => {
                    if d1 != d2 {
                        self.unify_stack.clear();
                        return false;
                    }
                },
                (TAG_LIS, TAG_LIS) => {
                    let (x, y) = (d1.addr(), d2.addr());
                    self.unify_stack.push((self.heap[x], self.heap[y]));
                    self.unify_stack.push((self.heap[x + 1], self.heap[y + 1]));
                },
                (TAG_STR, TAG_STR) => {
                    let (x, y) = (d1.addr(), d2.addr());
                    let (f1, f2) = (self.heap[x], self.heap[y]);
                    if f1 != f2 {
                        self.unify_stack.clear();
                        return false;
                    }
                    for i in 1..=f1.fun_arity() {
                        self.unify_stack.push((self.heap[x + i], self.heap[y + i]));
                    }
                },
                _ => {
                    self.unify_stack.clear();
                    return false;
                },
            }
        }
        true
    }

    // -----------------------------------------------------------------
    // Term construction and head matching
    // -----------------------------------------------------------------

    #[inline(always)]
    fn slot(&self, off: u32) -> Cell {
        if off & TEMP != 0 {
            self.regs[(off ^ TEMP) as usize]
        } else {
            self.heap[self.var_base + off as usize]
        }
    }

    #[inline(always)]
    fn store(&mut self, off: u32, c: Cell) {
        if off & TEMP != 0 {
            self.regs[(off ^ TEMP) as usize] = c;
        } else {
            self.heap[self.var_base + off as usize] = c;
        }
    }

    // A variable synthesized in write mode can escape through the term.
    // Give it stable identity even when its local handle is temporary.
    fn fresh_ref(&mut self, off: u32) -> Cell {
        if off & TEMP == 0 {
            return Cell::r#ref(self.var_base + off as usize);
        }
        let c = Cell::r#ref(self.heap.len());
        self.heap.push(c);
        self.store(off, c);
        c
    }

    /// Materializes a template as a cell, building structure on the heap.
    fn build(&mut self, t: &CTerm) -> Cell {
        match t {
            CTerm::Var(off) => self.deref(self.slot(*off)),
            CTerm::Int(n) => Cell::immediate(*n),
            CTerm::Atom(a) => Cell::atm(*a),
            CTerm::List(h, tl) => {
                let hc = self.build(h);
                let tc = self.build(tl);
                let a = self.heap.len();
                self.heap.push(hc);
                self.heap.push(tc);
                Cell::lis(a)
            },
            CTerm::Struct(f, args) => {
                let cells: Vec<Cell> = args.iter().map(|x| self.build(x)).collect();
                let a = self.heap.len();
                self.heap.push(Cell::fun(*f, args.len()));
                self.heap.extend_from_slice(&cells);
                Cell::str(a)
            },
        }
    }

    /// Read an argument or a compiler-assigned variable location.
    #[inline(always)]
    fn loc_cell(&self, loc: Loc) -> Cell {
        match loc {
            Loc::Reg(r) => self.regs[r as usize],
            Loc::Slot(off) => self.slot(off),
        }
    }

    /// Runs a flattened match/build stream. Returns false on match failure.
    ///
    /// Mode discipline (guaranteed by the flattener): every GetList/
    /// GetStruct/PutList/PutStruct is followed by exactly its component
    /// count of U-ops; U-ops never appear outside a mode.
    #[inline(always)]
    fn run_hops(&mut self, hops: &[HOp]) -> bool {
        // Read mode: `rs` walks existing heap cells. Write mode: components
        // occupy reserved cells so fresh variables can be allocated separately.
        let mut rs: usize = 0;
        let mut writing = false;
        for &op in hops {
            match op {
                HOp::GetVar { off, loc } => {
                    // First occurrence: the slot is fresh — store directly.
                    let c = self.loc_cell(loc);
                    self.store(off, c);
                },
                HOp::GetVal { off, loc } => {
                    let c = self.loc_cell(loc);
                    if !self.unify(self.slot(off), c) {
                        return false;
                    }
                },
                HOp::GetAtom { atom, loc } => {
                    let d = self.deref(self.loc_cell(loc));
                    match d.tag() {
                        TAG_ATM if d.addr() as u32 == atom => {},
                        TAG_REF => self.bind(d.addr(), Cell::atm(atom)),
                        _ => return false,
                    }
                },
                HOp::GetInt { val, loc } => {
                    let d = self.deref(self.loc_cell(loc));
                    match d.tag() {
                        TAG_INT if d.int() == val => {},
                        TAG_REF => self.bind(d.addr(), Cell::immediate(val)),
                        _ => return false,
                    }
                },
                HOp::SplitList { reg, head, tail } => {
                    let d = self.deref(self.regs[reg as usize]);
                    match d.tag() {
                        TAG_LIS => {
                            let pair = &self.heap[d.addr()..d.addr() + 2];
                            self.regs[head as usize] = pair[0];
                            self.regs[tail as usize] = pair[1];
                        }
                        TAG_REF => {
                            let a = self.heap.len();
                            let h = Cell::r#ref(a + 2);
                            let t = Cell::r#ref(a + 3);
                            self.bind(d.addr(), Cell::lis(a));
                            self.heap.extend_from_slice(&[h, t, h, t]);
                            self.regs[head as usize] = h;
                            self.regs[tail as usize] = t;
                        }
                        _ => return false,
                    }
                }
                HOp::MatchListHead { reg, head, tail } => {
                    let d = self.deref(self.regs[reg as usize]);
                    let h = self.regs[head as usize];
                    match d.tag() {
                        TAG_LIS => {
                            if !self.unify(h, self.heap[d.addr()]) { return false; }
                            self.regs[tail as usize] = self.heap[d.addr() + 1];
                        }
                        TAG_REF => {
                            let a = self.heap.len();
                            let t = Cell::r#ref(a + 2);
                            self.bind(d.addr(), Cell::lis(a));
                            self.heap.extend_from_slice(&[h, t, t]);
                            self.regs[tail as usize] = t;
                        }
                        _ => return false,
                    }
                }
                HOp::GetListPair {loc, head, tail, fresh_head, fresh_tail} => {
                    let d = self.deref(self.loc_cell(loc));
                    match d.tag() {
                        TAG_LIS => {
                            let h = self.heap[d.addr()];
                            if fresh_head { self.store(head, h); }
                            else if !self.unify(self.slot(head), h) { return false; }
                            let t = self.heap[d.addr() + 1];
                            if fresh_tail { self.store(tail, t); }
                            else if !self.unify(self.slot(tail), t) { return false; }
                        }
                        TAG_REF => {
                            // Preserve aliasing when a component shares the
                            // destination or when both components are equal.
                            let h = if fresh_head {self.fresh_ref(head)} else {self.slot(head)};
                            let t = if fresh_tail {self.fresh_ref(tail)} else {self.slot(tail)};
                            self.bind(d.addr(), Cell::lis(self.heap.len()));
                            self.heap.extend_from_slice(&[h, t]);
                        }
                        _ => return false,
                    }
                }
                HOp::GetList { loc } => {
                    let d = self.deref(self.loc_cell(loc));
                    match d.tag() {
                        TAG_LIS => {
                            rs = d.addr();
                            writing = false;
                        },
                        TAG_REF => {
                            let a = self.heap.len();
                            self.bind(d.addr(), Cell::lis(a));
                            rs = a;
                            self.heap.resize(rs + 2, Cell::EMPTY);
                            writing = true;
                        },
                        _ => return false,
                    }
                },
                HOp::GetStruct { fun, arity, loc } => {
                    let d = self.deref(self.loc_cell(loc));
                    match d.tag() {
                        TAG_STR => {
                            let a = d.addr();
                            if self.heap[a] != Cell::fun(fun, arity as usize) {
                                return false;
                            }
                            rs = a + 1;
                            writing = false;
                        },
                        TAG_REF => {
                            let fa = self.heap.len();
                            self.heap.push(Cell::fun(fun, arity as usize));
                            self.bind(d.addr(), Cell::str(fa));
                            rs = fa + 1;
                            self.heap.resize(rs + arity as usize, Cell::EMPTY);
                            writing = true;
                        },
                        _ => return false,
                    }
                },
                HOp::PutVar { off, reg } => {
                    self.regs[reg as usize] = self.slot(off);
                },
                HOp::PutAtom { atom, reg } => {
                    self.regs[reg as usize] = Cell::atm(atom);
                },
                HOp::PutInt { val, reg } => {
                    self.regs[reg as usize] = Cell::immediate(val);
                },
                HOp::PutListPair { loc, head, tail } => {
                    let h = self.deref(self.slot(head));
                    let t = self.deref(self.slot(tail));
                    let pair = Cell::lis(self.heap.len());
                    self.heap.extend_from_slice(&[h, t]);
                    match loc {
                        Loc::Reg(r) => self.regs[r as usize] = pair,
                        Loc::Slot(off) => self.store(off, pair),
                    }
                }
                HOp::PutList { loc } => {
                    rs = self.heap.len();
                    let c = Cell::lis(rs);
                    self.heap.resize(rs + 2, Cell::EMPTY);
                    match loc {
                        Loc::Reg(r) => self.regs[r as usize] = c,
                        // Hidden slot, fresh by construction.
                        Loc::Slot(off) => self.store(off, c),
                    }
                    writing = true;
                },
                HOp::PutStruct { fun, arity, loc } => {
                    let fa = self.heap.len();
                    self.heap.push(Cell::fun(fun, arity as usize));
                    rs = fa + 1;
                    self.heap.resize(rs + arity as usize, Cell::EMPTY);
                    let c = Cell::str(fa);
                    match loc {
                        Loc::Reg(r) => self.regs[r as usize] = c,
                        Loc::Slot(off) => self.store(off, c),
                    }
                    writing = true;
                },
                HOp::UVar { off } => {
                    if writing {
                        self.heap[rs] = self.fresh_ref(off);
                        rs += 1;
                    } else {
                        let c = self.heap[rs];
                        rs += 1;
                        self.store(off, c);
                    }
                },
                HOp::UVal { off } => {
                    if writing {
                        let v = self.deref(self.slot(off));
                        self.heap[rs] = v;
                        rs += 1;
                    } else {
                        let c = self.heap[rs];
                        rs += 1;
                        if !self.unify(self.slot(off), c) {
                            return false;
                        }
                    }
                },
                HOp::UAtom { atom } => {
                    if writing {
                        self.heap[rs] = Cell::atm(atom);
                        rs += 1;
                    } else {
                        let c = self.heap[rs];
                        rs += 1;
                        let d = self.deref(c);
                        match d.tag() {
                            TAG_ATM if d.addr() as u32 == atom => {},
                            TAG_REF => self.bind(d.addr(), Cell::atm(atom)),
                            _ => return false,
                        }
                    }
                },
                HOp::UInt { val } => {
                    if writing {
                        self.heap[rs] = Cell::immediate(val);
                        rs += 1;
                    } else {
                        let c = self.heap[rs];
                        rs += 1;
                        let d = self.deref(c);
                        match d.tag() {
                            TAG_INT if d.int() == val => {},
                            TAG_REF => self.bind(d.addr(), Cell::immediate(val)),
                            _ => return false,
                        }
                    }
                },
            }
        }
        true
    }

    // -----------------------------------------------------------------
    // Arithmetic
    // -----------------------------------------------------------------

    fn eval(&self, e: &AExpr) -> Result<i64, MachineError> {
        Ok(match e {
            AExpr::Int(n) => *n,
            AExpr::Var(off) => {
                let d = self.deref(self.slot(*off));
                match d.tag() {
                    TAG_INT => d.int(),
                    TAG_REF => {
                        return Err(MachineError::instantiation())
                    },
                    _ => self.eval_cell(d)?,
                }
            },
            AExpr::Add(a, b) => binary("+", self.eval(a)?, self.eval(b)?)?,
            AExpr::Sub(a, b) => binary("-", self.eval(a)?, self.eval(b)?)?,
            AExpr::Mul(a, b) => binary("*", self.eval(a)?, self.eval(b)?)?,
            AExpr::Div(a, b) => binary("//", self.eval(a)?, self.eval(b)?)?,
            AExpr::Mod(a, b) => binary("mod", self.eval(a)?, self.eval(b)?)?,
            AExpr::Neg(a) => negate(self.eval(a)?)?,
        })
    }

    /// Evaluates a cell as an arithmetic term (for the `is`/comparison
    /// builtins, whose arguments arrive in registers).
    fn eval_cell(&self, c: Cell) -> Result<i64, MachineError> {
        let d = self.deref(c);
        match d.tag() {
            TAG_INT => Ok(d.int()),
            TAG_REF => Err(MachineError::instantiation()),
            TAG_STR => {
                let a = d.addr();
                let fun = self.heap[a];
                let name = &*self.atoms[fun.fun_atom() as usize];
                if fun.fun_arity() == 2 && matches!(name,"+"|"-"|"*"|"//"|"mod") {
                    let x = self.eval_cell(self.heap[a + 1])?;
                    let y = self.eval_cell(self.heap[a + 2])?;
                    binary(name, x, y)
                } else if fun.fun_arity() == 1 && name == "-" {
                    negate(self.eval_cell(self.heap[a + 1])?)
                } else {
                    Err(MachineError::evaluable(name,fun.fun_arity() as usize))
                }
            },
            TAG_ATM => Err(MachineError::evaluable(&self.atoms[d.addr()],0)),
            TAG_LIS => Err(MachineError::evaluable(".",2)),
            _ => Err(MachineError::ArithmeticError("Not an arithmetic term".to_string())),
        }
    }

    // -----------------------------------------------------------------
    // Output
    // -----------------------------------------------------------------

    fn output_term(&self, cell: Cell, active: &mut std::collections::HashSet<(u64,usize)>, depth: usize) -> Result<Term, MachineError> {
        use crate::prolog::library::error;
        let d = self.deref(cell);
        let key = (d.tag() as u64, d.addr());
        if matches!(d.tag(), TAG_LIS | TAG_STR) && active.contains(&key) {
            return Err(error(Term::compound("representation_error", vec![Term::str("cyclic_term")])));
        }
        if depth > 256 { return Err(error(Term::compound("resource_error", vec![Term::str("finite_memory")]))); }
        Ok(match d.tag() {
            TAG_INT => Term::Const(d.int()),
            TAG_ATM => Term::Str(self.atoms[d.addr()].clone()),
            TAG_REF => Term::Var(d.addr()),
            TAG_LIS => {
                // A flat list is not deep nesting. Walk its spine iteratively,
                // retaining active cells so cyclic tails and heads are rejected.
                let mut cursor = d;
                let mut keys = Vec::new();
                let mut values = Vec::new();
                while cursor.tag() == TAG_LIS {
                    let key = (TAG_LIS as u64,cursor.addr());
                    if !active.insert(key) { return Err(error(Term::compound("representation_error",vec![Term::str("cyclic_term")]))); }
                    keys.push(key);
                    values.push(self.output_term(self.heap[cursor.addr()],active,depth+1)?);
                    cursor = self.deref(self.heap[cursor.addr()+1]);
                }
                let mut tail = self.output_term(cursor,active,depth+1)?;
                for key in keys { active.remove(&key); }
                for head in values.into_iter().rev() { tail=Term::compound(".",vec![head,tail]); }
                tail
            }
            TAG_STR => {
                active.insert(key);
                let a = d.addr();
                let f = self.heap[a];
                let (name,start,count) = (self.atoms[f.fun_atom() as usize].clone(),a+1,f.fun_arity());
                let args = (start..start+count).map(|i|self.output_term(self.heap[i],active,depth+1)).collect::<Result<Vec<_>,_>>()?;
                active.remove(&key);
                Term::compound(name,args)
            }
            _ => return Err(error(Term::str("system_error"))),
        })
    }

    fn flush(&mut self) {
        if !self.out.is_empty() {
            print!("{}", self.out);
            self.out.clear();
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }
    }


    // -----------------------------------------------------------------
    // Garbage collection
    // -----------------------------------------------------------------
    //
    // A Cheney-style copying collector, run at call boundaries when the
    // heap crosses a threshold. It works with live choice points:
    //
    // - Roots: registers, the variable blocks of every activation (current,
    //   suspended frames, choice points' callers), and the choice points' saved argument cells.
    // - The trail is compacted: entries whose cell survived are remapped,
    //   entries whose cell died are dropped (nothing can observe their
    //   undo), and each choice point's trail anchor is adjusted.
    // - Every choice point's heap anchor (and `hb`) becomes the post-GC
    //   heap top: backtracking then truncates only cells allocated after
    //   the collection. Pre-GC cells a retry would have freed simply wait
    //   for the next collection.
    //
    // Variable cells bound BELOW `hb` may be unbound again on backtracking,
    // so their indirection cell is preserved; bindings at or above `hb` are
    // permanent (no choice point can reference those cells) and are
    // shortcut through, compressing chains for free.

    /// Copies one cell value into to-space, returning its new value.
    /// `hb` is the pre-collection choice-point heap boundary.
    fn gc_translate(from: &mut [Cell], to: &mut Vec<Cell>, hb: usize, c: Cell) -> Cell {
        match c.tag() {
            TAG_REF => {
                let a = c.addr();
                let f = from[a];
                if f.tag() == TAG_FWD {
                    return Cell::r#ref(f.addr());
                }
                if f != c && a >= hb {
                    // Permanently bound: shortcut through the binding.
                    return Self::gc_translate(from, to, hb, f);
                }
                // Unbound, or bound but undoable: keep the cell.
                let n = to.len();
                // Cheney scans every copied cell once. Leave even a self
                // reference in from-space coordinates until that scan, or
                // the new address would be translated a second time.
                to.push(f);
                from[a] = Cell::fwd(n);
                Cell::r#ref(n)
            },
            TAG_LIS => {
                let a = c.addr();
                let f = from[a];
                if f.tag() == TAG_FWD {
                    return Cell::lis(f.addr());
                }
                let n = to.len();
                to.push(from[a]);
                to.push(from[a + 1]);
                from[a] = Cell::fwd(n);
                Cell::lis(n)
            },
            TAG_STR => {
                let a = c.addr();
                let f = from[a];
                if f.tag() == TAG_FWD {
                    return Cell::str(f.addr());
                }
                let n = to.len();
                let arity = f.fun_arity();
                to.extend_from_slice(&from[a..=a + arity]);
                from[a] = Cell::fwd(n);
                Cell::str(n)
            },
            // ATM / INT / EMPTY / FUN are immediate.
            _ => c,
        }
    }

    /// Copies an activation variable block (contiguously, so clause-relative
    /// offsets stay valid) and returns its new base.
    fn gc_block(from: &mut [Cell], to: &mut Vec<Cell>, base: usize, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        if from[base].tag() == TAG_FWD {
            return from[base].addr(); // shared block, already moved
        }
        let nb = to.len();
        to.extend_from_slice(&from[base..base + n]);
        for i in 0..n {
            from[base + i] = Cell::fwd(nb + i);
        }
        nb
    }

    /// Collects the heap.
    fn gc(&mut self) {
        if std::env::var_os("LAM_GC_DEBUG").is_some() {
            eprintln!(
                "gc: heap={} cps={} frames={} trail={}",
                self.heap.len(),
                self.cps.len(),
                self.frames.len(),
                self.trail.len()
            );
        }
        let hb = self.hb;
        let mut to = std::mem::take(&mut self.spare_heap);
        to.clear();
        to.reserve(self.heap.len() / 2);
        let from = &mut self.heap[..];

        // Phase 1: every activation block, so block-interior REFs forward
        // correctly before any value translation.
        self.var_base = Self::gc_block(from, &mut to, self.var_base, self.cur_nvars);
        for f in self.frames.iter_mut() {
            f.var_base = Self::gc_block(from, &mut to, f.var_base as usize, f.nvars as usize) as u32;
        }
        for i in 0..self.cps.len() {
            let (b, n) = (self.cps[i].var_base as usize, self.cps[i].var_nvars as usize);
            self.cps[i].var_base = Self::gc_block(from, &mut to, b, n) as u32;
        }

        // Phase 2: cell roots.
        for i in 0..self.regs.len() {
            let c = self.regs[i];
            self.regs[i] = Self::gc_translate(from, &mut to, hb, c);
        }
        for i in 0..self.arg_bank.len() {
            let c = self.arg_bank[i];
            self.arg_bank[i] = Self::gc_translate(from, &mut to, hb, c);
        }

        // Phase 3: Cheney scan of to-space.
        let mut i = 0;
        while i < to.len() {
            let c = to[i];
            let t = Self::gc_translate(from, &mut to, hb, c);
            to[i] = t;
            i += 1;
        }

        // Phase 4: compact the trail (drop entries for dead cells, remap the
        // rest) and adjust each choice point's trail anchor.
        let mut new_trail: Vec<u32> = Vec::with_capacity(self.trail.len());
        let mut cp_idx = 0;
        for (idx, &a) in self.trail.iter().enumerate() {
            while cp_idx < self.cps.len() && self.cps[cp_idx].trail_len as usize == idx {
                self.cps[cp_idx].trail_len = new_trail.len() as u32;
                cp_idx += 1;
            }
            let f = from[a as usize];
            if f.tag() == TAG_FWD {
                new_trail.push(f.addr() as u32);
            }
        }
        while cp_idx < self.cps.len() {
            self.cps[cp_idx].trail_len = new_trail.len() as u32;
            cp_idx += 1;
        }
        self.trail = new_trail;

        // Phase 5: swap spaces; all heap anchors move to the new top.
        self.spare_heap = std::mem::replace(&mut self.heap, to);
        let top = self.heap.len() as u32;
        for cp in self.cps.iter_mut() {
            cp.heap_len = top;
        }
        self.hb = if self.cps.is_empty() { 0 } else { top as usize };
        self.gc_threshold = (self.heap.len() * 4).max(GC_INITIAL_THRESHOLD);
    }

    // -----------------------------------------------------------------
    // Control
    // -----------------------------------------------------------------

    #[inline]
    fn trim_frames(&mut self) {
        let protected = self.cps.last().map_or(0, |cp| cp.frame_len);
        self.frames.truncate(self.frame.max(protected) as usize);
    }

    /// Transfers to a predicate: argument indexing selects candidate
    /// clauses; more than one candidate leaves a choice point.
    #[inline(always)]
    fn enter_pred(&mut self, id: u32) -> Result<(), MachineError> {
        self.cut_boundary = self.cps.len();
        let pred = &self.preds[id as usize];
        match pred.clauses.as_slice() {
            [pc] => self.pc = *pc as usize,
            [first, second] if pred.width != 0 => {
                let Some(key) = arg_key(&self.heap, self.deref(self.regs[0])) else {
                    return self.choose_clause(id);
                };
                let a = pred.tags[0] == ANY_KEY || pred.tags[0] == key;
                let b = pred.tags[1] == ANY_KEY || pred.tags[1] == key;
                self.pc = match (a, b) {
                    (true, false) => *first,
                    (false, true) => *second,
                    (false, false) => return Err(MachineError::UnificationFailed(String::new())),
                    (true, true) => return self.choose_clause(id),
                } as usize;
            }
            _ => return self.choose_clause(id),
        }
        Ok(())
    }

    fn choose_clause(&mut self, id: u32) -> Result<(), MachineError> {
        let pred = &self.preds[id as usize];
        if pred.clauses.is_empty() {
            return Err(MachineError::PredicateNotFound(pred.name.to_string()));
        }
        let mut remaining = Candidates::new(self, pred);
        let first = remaining.take(pred);
        let second = remaining.take(pred);
        let pred_width = pred.width;
        match (first, second) {
            (None, _) => Err(MachineError::UnificationFailed(String::new())),
            (Some(i), None) => {
                self.pc = self.preds[id as usize].clauses[i as usize] as usize;
                Ok(())
            },
            (Some(i), Some(next)) => {
                // Save the argument registers the retry will need.
                let width = (pred_width as usize).min(self.regs.len());
                let arg_start = self.arg_bank.len() as u32;
                self.arg_bank.extend_from_slice(&self.regs[..width]);
                self.cps.push(ChoicePoint {
                    pred: id,
                    next,
                    remaining,
                    heap_len: self.heap.len() as u32,
                    trail_len: self.trail.len() as u32,
                    frame_len: self.frames.len() as u32,
                    var_base: self.var_base as u32,
                    var_nvars: self.cur_nvars as u32,
                    arg_start,
                    arg_count: width as u32,
                    frame: self.frame,
                    cut_boundary: self.cut_boundary,
                });
                self.hb = self.heap.len();
                self.pc = self.preds[id as usize].clauses[i as usize] as usize;
                Ok(())
            },
        }
    }

    /// Backtracks to the newest viable choice point.
    fn backtrack(&mut self) -> Result<(), MachineError> {
        if let Some(cp) = self.cps.last_mut() {
            // Rewind: unbind trailed cells, then free everything younger.
            while self.trail.len() > cp.trail_len as usize {
                let a = self.trail.pop().unwrap() as usize;
                self.heap[a] = Cell::r#ref(a);
            }
            self.heap.truncate(cp.heap_len as usize);
            self.frames.truncate(cp.frame_len as usize);
            self.frame = cp.frame;
            self.cut_boundary = cp.cut_boundary;
            self.var_base = cp.var_base as usize;
            self.cur_nvars = cp.var_nvars as usize;
            let (s, n) = (cp.arg_start as usize, cp.arg_count as usize);
            self.regs[..n].copy_from_slice(&self.arg_bank[s..s + n]);

            let pred = &self.preds[cp.pred as usize];
            self.pc = pred.clauses[cp.next as usize] as usize;
            if let Some(next) = cp.remaining.take(pred) {
                cp.next = next;
                self.hb = cp.heap_len as usize;
            } else {
                self.cps.pop();
                self.arg_bank.truncate(s);
                self.trim_frames();
                self.hb = self.cps.last().map_or(0, |c| c.heap_len as usize);
            }
            return Ok(());
        }
        Err(MachineError::NoChoicePoint)
    }

    fn builtin(&mut self, b: Builtin) -> Result<(), MachineError> {
        match b {
            Builtin::Type(mask) => {
                if mask & (1 << self.deref(self.regs[0]).tag()) != 0 {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Builtin::Write => {
                let c = self.regs[0];
                let term = self.output_term(c, &mut std::collections::HashSet::new(), 0)?;
                self.out.push_str(&crate::prolog::term_io::write_heap_term(&term, &self.output_operators)?);
                Ok(())
            },
            Builtin::Nl => {
                self.out.push('\n');
                self.flush();
                Ok(())
            },
            Builtin::Halt => {
                self.halted = true;
                Ok(())
            },
            Builtin::Unify => {
                let (a, b) = (self.regs[0], self.regs[1]);
                if self.unify(a, b) {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Builtin::Is => {
                let v = self.eval_cell(self.regs[1])?;
                let (a, b) = (self.regs[0], Cell::immediate(v));
                if self.unify(a, b) {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Builtin::Cmp(op) => {
                let a = self.eval_cell(self.regs[0])?;
                let b = self.eval_cell(self.regs[1])?;
                if op.holds(a, b) {
                    Ok(())
                } else {
                    Err(MachineError::ComparisonFailed(String::new()))
                }
            },
            Builtin::Print | Builtin::PrintSubst => Ok(()),
        }
    }

    /// Runs to completion. Logical failures backtrack; with no choice point
    /// left they surface as the result.
    pub fn run(&mut self) -> Result<(), MachineError> {
        let ops = Rc::clone(&self.ops);
        loop {
            if self.halted || self.pc >= ops.len() {
                self.flush();
                return Ok(());
            }
            let pc = self.pc;
            self.pc += 1;
            let result = self.execute(&ops[pc]);
            match result {
                Ok(()) => {},
                Err(e) if e.is_failure() => {
                    if let Err(stop) = self.backtrack() {
                        self.flush();
                        return Err(if matches!(stop, MachineError::NoChoicePoint) {
                            e
                        } else {
                            stop
                        });
                    }
                },
                Err(e) => {
                    self.flush();
                    return Err(e.into_prolog());
                },
            }
        }
    }

    #[inline]
    fn proceed(&mut self) {
        if self.frame != 0 {
            let f = self.frames[self.frame as usize - 1];
            self.frame = f.parent;
            self.cut_boundary = f.cut_boundary;
            self.trim_frames();
            self.pc = f.ret_pc as usize;
            self.var_base = f.var_base as usize;
            self.cur_nvars = f.nvars as usize;
        }
    }

    #[cold]
    fn collect_for(&mut self, target: Target) {
        let live = match &target {
            Target::Pred(id) => self.preds[*id as usize].width as usize,
            Target::Builtin(Builtin::Nl | Builtin::Halt) => 0,
            Target::Builtin(Builtin::Unify | Builtin::Is | Builtin::Cmp(_)) => 2,
            _ => 1,
        };
        if let Some(dead) = self.regs.get_mut(live..) { dead.fill(Cell::EMPTY); }
        self.gc();
    }

    #[inline(always)]
    fn execute(&mut self, op: &Op) -> Result<(), MachineError> {
        match op {
            Op::Fact(row) => {
                self.var_base = self.heap.len();
                self.cur_nvars = 0;
                for (i, &value) in row.iter().enumerate() {
                    let arg = self.deref(self.regs[i]);
                    if arg.tag() == TAG_REF {
                        self.bind(arg.addr(), value);
                    } else if arg != value {
                        return Err(MachineError::UnificationFailed(String::new()));
                    }
                }
                self.proceed();
                Ok(())
            }
            Op::Head { nvars, prefix, hops, exit, .. } => {
                let nvars = *nvars;
                let base = self.heap.len();
                if *prefix != 0 {
                    self.heap.extend_from_slice(&self.regs[..*prefix as usize]);
                }
                for i in *prefix as usize..nvars as usize {
                    self.heap.push(Cell::r#ref(base + i));
                }
                self.var_base = base;
                self.cur_nvars = nvars as usize;
                if !hops.is_empty() && !self.run_hops(hops) {
                    return Err(MachineError::UnificationFailed(String::new()));
                }
                match *exit {
                    HeadExit::Next => Ok(()),
                    HeadExit::Return => {
                        self.proceed();
                        Ok(())
                    }
                    HeadExit::Tail { pred, ref by_tag } => {
                        if self.heap.len() >= self.gc_threshold { self.collect_for(Target::Pred(pred)); }
                        if let Some(&addr) = by_tag.get(self.regs[0].tag() as usize) {
                            if addr != u32::MAX {
                                self.cut_boundary = self.cps.len();
                                self.pc = addr as usize;
                                return Ok(());
                            }
                        }
                        self.enter_pred(pred)
                    }
                }
            },
            Op::Call { target, hops } | Op::TailCall { target, hops } => {
                // Build arguments before collecting. Temporaries are dead at
                // this point, and all escaping handles are in the arguments.
                if !hops.is_empty() { let _ = self.run_hops(hops); }
                if self.heap.len() >= self.gc_threshold {
                    self.collect_for(*target);
                }
                match target {
                    Target::Builtin(b) => self.builtin(*b),
                    Target::Pred(id) => {
                        if matches!(op, Op::TailCall {..}) { return self.enter_pred(*id); }
                        self.frames.push(Frame {
                            parent: self.frame,
                            ret_pc: self.pc as u32,
                            cut_boundary: self.cut_boundary,
                            var_base: self.var_base as u32,
                            nvars: self.cur_nvars as u32,
                        });
                        self.frame = self.frames.len() as u32;
                        self.enter_pred(*id)
                    },
                }
            },
            Op::TypeTest {mask, src} => {
                if mask & (1 << self.deref(self.slot(*src)).tag()) != 0 {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            }
            Op::CompareInt {op, src, value} => {
                if op.holds(self.eval_cell(self.slot(*src))?, *value) {
                    Ok(())
                } else {
                    Err(MachineError::ComparisonFailed(String::new()))
                }
            },
            Op::Offset {dst, src, delta, fresh} => {
                let x = self.eval_cell(self.slot(*src))?;
                let v = Cell::immediate(checked_integer(x + delta)?);
                if *fresh {
                    self.store(*dst, v);
                    return Ok(());
                }
                if self.unify(self.slot(*dst), v) {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Op::Compare { op, lhs, rhs } => {
                let a = self.eval(lhs)?;
                let b = self.eval(rhs)?;
                if op.holds(a, b) {
                    Ok(())
                } else {
                    Err(MachineError::ComparisonFailed(String::new()))
                }
            },
            Op::Is { target, expr, fresh } => {
                let v = self.eval(expr)?;
                if *fresh {
                    let CTerm::Var(off) = target else { unreachable!() };
                    self.store(*off, Cell::immediate(v));
                    return Ok(());
                }
                let t = self.build(target);
                if self.unify(t, Cell::immediate(v)) {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Op::Assert { .. } => unreachable!("registration precedes the entry point"),
            Op::PutAtom { reg, atom } => {
                self.regs[*reg as usize] = Cell::atm(*atom);
                Ok(())
            },
            Op::PutVar { reg, off } => {
                self.regs[*reg as usize] = self.slot(*off);
                Ok(())
            },
            Op::Proceed => {
                self.proceed();
                Ok(())
            },
            Op::Cut => {
                self.cps.truncate(self.cut_boundary);
                self.trim_frames();
                self.hb = self.cps.last().map_or(0, |c| c.heap_len as usize);
                self.arg_bank.truncate(self.cps.last().map_or(0, |c| (c.arg_start + c.arg_count) as usize));
                if self.cps.is_empty() {
                    self.trail.clear();
                }
                Ok(())
            },
            // Explicit failure only needs a diagnostic at final exhaustion.
            Op::Fail if !self.cps.is_empty() => self.backtrack(),
            Op::Fail => Err(MachineError::UnificationFailed(String::new())),
            Op::Nop => Ok(()),
            Op::Halt => {
                self.halted = true;
                Ok(())
            },
        }
    }
}

/// Highest variable offset mentioned in an arithmetic expression (0 if none).
fn max_avar(e: &AExpr) -> usize {
    match e {
        AExpr::Int(_) => 0,
        AExpr::Var(off) => *off as usize,
        AExpr::Add(a, b)
        | AExpr::Sub(a, b)
        | AExpr::Mul(a, b)
        | AExpr::Div(a, b)
        | AExpr::Mod(a, b) => max_avar(a).max(max_avar(b)),
        AExpr::Neg(a) => max_avar(a),
    }
}

/// Highest variable offset mentioned in a template (0 if none).
fn max_var(t: &CTerm) -> usize {
    match t {
        CTerm::Var(off) => *off as usize,
        CTerm::Int(_) | CTerm::Atom(_) => 0,
        CTerm::List(h, tl) => max_var(h).max(max_var(tl)),
        CTerm::Struct(_, args) => args.iter().map(max_var).max().unwrap_or(0),
    }
}
