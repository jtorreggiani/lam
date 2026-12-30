//! Tagged storage and load-time instruction lowering for closed LAM programs.
//! The program loader verifies eligibility before entering the shared driver.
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
use super::host::Host;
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

impl CTerm {
    // Only ground compounds are shareable. Retain their principal key
    // so clause indexing works before we materialize the pool.
    fn literal_key(&self) -> Option<u64> {
        match self {
            Self::List(..) if self.ground() => Some(LIS_KEY),
            Self::Struct(f, args) if self.ground() => Some(Cell::fun(*f, args.len()).0),
            _ => None,
        }
    }

    fn ground(&self) -> bool {
        match self {
            Self::Var(_) => false,
            Self::Int(_) | Self::Atom(_) => true,
            Self::List(h, t) => h.ground() && t.ground(),
            Self::Struct(_, args) => args.iter().all(Self::ground),
        }
    }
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
    GetLiteral { key: u64, reg: u32, id: u32 },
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
    /// Fused field operations use one bit per first occurrence in
    /// `fresh`. Other fields must unify with existing values, in order.
    GetUnaryConstant { fun: u32, loc: Loc, value: Cell },
    GetUnaryVar { fun: u32, loc: Loc, off: u32 },
    GetUnaryValue { fun: u32, loc: Loc, off: u32 },
    GetBinaryConstant { fun: u32, loc: Loc, value: Cell, b: u32 },
    GetBinaryVars { fun: u32, loc: Loc, a: u32, b: u32 },
    GetBinary { fun: u32, loc: Loc, a: u32, b: u32, fresh: u8 },
    GetTernary { fun: u32, loc: Loc, a: u32, b: u32, c: u32, fresh: u8 },
    // --- body: write a call-argument register ---
    PutVar { off: u32, reg: u32 },
    PutAtom { atom: u32, reg: u32 },
    PutInt { val: i64, reg: u32 },
    PutLiteral { id: u32, reg: u32 },
    /// Build a list cell into `loc`; 2 U-ops follow in write mode.
    PutList { loc: Loc },
    PutListPair { loc: Loc, head: u32, tail: u32 },
    PutSlots { reg: u32, first: u32, second: u32 },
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
    tag == ANY_KEY || key.is_none_or(|k| tag == k)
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
}

/// A successful match may also prepare the arguments of the immediately
/// following tail call. Failures always go through ordinary backtracking.
#[derive(Debug, Clone, Copy)]
enum HeadExit {
    Next,
    CompareInt { op: CmpOp, src: u32, value: i64 },
    CompareSlots { op: CmpOp, lhs: u32, rhs: u32 },
    TypeTest { mask: u8, src: u32 },
    Return,
    Tail { pred: u32, by_tag: [u32; 5] },
}

// The instruction already has space for four immediate cells. Keeping
// short facts inline makes the code vector their only allocation.
#[derive(Debug, Clone)]
enum FactRow {
    Inline { cells: [Cell; 4], len: usize },
    Wide(Rc<[Cell]>),
}

impl FactRow {
    fn from_patterns(patterns: &[CTerm]) -> Option<Self> {
        fn immediate(term: &CTerm) -> Option<Cell> {
            match term {
                CTerm::Int(n) => Some(Cell::immediate(*n)),
                CTerm::Atom(id) => Some(Cell::atm(*id)),
                _ => None,
            }
        }
        let mut cells = [Cell::EMPTY; 4];
        if patterns.len() > cells.len() {
            return Some(Self::Wide(patterns.iter().map(immediate).collect::<Option<_>>()?));
        }
        for (slot, pattern) in cells.iter_mut().zip(patterns) {
            *slot = immediate(pattern)?;
        }
        Some(Self::Inline { cells, len: patterns.len() })
    }

    fn cells(&self) -> &[Cell] {
        match self {
            Self::Inline { cells, len } => &cells[..*len],
            Self::Wide(row) => row,
        }
    }
}

// A known outer tag can rule out every clause but one. The target still
// executes its complete head (including constant and functor checks).
// References, overlapping keys and unclassified arguments use normal entry.
fn tag_targets(pred: &Pred) -> [u32; 5] {
    let mut targets = [u32::MAX; 5];
    if pred.width == 0 || pred.scan_arg != 0 { return targets; }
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
/// Branches use absolute instruction indices after load-time validation.
#[derive(Debug, Clone, Copy)]
enum Control {
    Jump(u32),
    Choice(u32),
    Save(u32),
    Prune(u32),
}

#[derive(Debug, Clone)]
enum Op {
    Control(Control),
    /// Allocate `nvars` permanent slots and run the match stream. `arity` is the number
    /// of argument registers the head consumes.
    Head { nvars: u32, arity: u32, prefix: u32, exit: HeadExit, hops: Rc<[HOp]> },
    /// A fact consisting solely of immediate argument values.
    Fact(FactRow),
    /// Fused call: run the flattened argument-build stream, then transfer.
    Call { target: Target, hops: Rc<[HOp]> },
    /// Fused last call: like Call but pushes no frame.
    TailCall { target: Target, hops: Rc<[HOp]> },
    Compare { op: CmpOp, lhs: AExpr, rhs: AExpr },
    Is { target: CTerm, expr: AExpr, fresh: bool },
    Offset { dst: u32, src: u32, delta: i64, fresh: bool },
    CompareSlots { op: CmpOp, lhs: u32, rhs: u32 },
    CompareInt { op: CmpOp, src: u32, value: i64 },
    TypeTest { mask: u8, src: u32 },
    /// Query-output helpers.
    PutAtom { reg: u32, atom: u32 },
    PutVar { reg: u32, off: u32 },
    Proceed,
    Cut { returns: bool },
    Fail,
    Nop,
    Halt,
}

#[derive(Debug, Default)]
pub(super) struct Pred {
    name: Rc<str>,
    clauses: Vec<u32>,
    /// Two-clause predicates may use a later argument when every
    /// first argument is a wildcard. Other predicates scan argument 0.
    scan_arg: u32,
    /// Index key per clause for scan_arg (see `ANY_KEY`).
    tags: Vec<u64>,
    indexes: Box<[Index]>,
    masks: Option<Box<index::MaskIndex>>,
    /// Argument registers a retry must restore (max head arity).
    width: u32,
}

// ---------------------------------------------------------------------------
// Runtime structures
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    parent: u32,
    ret_pc: u32,
    cut_boundary: usize,
    var_base: u32,
    /// Variable-block length of the suspended activation (GC root info).
    nvars: u32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ChoicePoint {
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
    /// Saved argument registers and any local activation snapshot live in `arg_bank[arg_start..arg_start+arg_count]`.
    arg_start: u32,
    arg_count: u32,
    frame: u32,
    cut_boundary: usize,
}

use super::core::{State, Storage};

#[derive(Debug)]
pub(super) struct Image(Rc<Vec<Op>>);

pub(super) type Tagged<H> = State<H, Cells>;

impl Storage for Cells {
    type Register = Cell;
    type Value = Cell;
    type Frame = Frame;
    type Choice = ChoicePoint;
    type Code = Image;
    type Bindings = Vec<Cell>;
    type Predicates = Vec<Pred>;
}

/// Extra roots and allocation state for moving collection.
pub(super) struct Cells {
    halted: bool,

    /// Ground compound arguments are immutable on this execution tier.
    /// Their handles are roots and move with the rest of the heap.
    literals: Vec<Cell>,
    /// Registers that a local snapshot, raw call or result projection can
    /// read without first materializing an argument.
    observable_regs: usize,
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
    /// Variable-block length of the current activation (GC root info).
    cur_nvars: usize,
    /// GC trigger: collect at the next call once the heap
    /// reaches this many cells. Grows with the live set.
    gc_threshold: usize,
    /// Retired semispace, kept to reuse its capacity next collection.
    spare_heap: Vec<Cell>,

    atoms: Vec<Rc<str>>,
    /// stdout buffer for `write`/`nl` (flushed on drop/halt via print).
    out: String,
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

    fn target(&mut self, name: &str) -> Option<Target> {
        Some(match name {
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
            // Register names and substitution IDs are observable. Lowering
            // can coalesce or eliminate them, so retain general instructions.
            "print" | "print_subst" => return None,
            _ => {
                if let Some(op) = CmpOp::from_symbol(name) {
                    Target::Builtin(Builtin::Cmp(op))
                } else {
                    Target::Pred(self.pred(name))
                }
            },
        })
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

// Lower only complete structure groups. Other field layouts keep the
// ordinary read/write-mode instructions.
fn fuse_structure(fun: u32, arity: u32, loc: Loc, fields: &[HOp]) -> Option<HOp> {
    let field = |op: &HOp| match *op {
        HOp::UVar { off } => Some((off, 1u8)),
        HOp::UVal { off } => Some((off, 0u8)),
        _ => None,
    };
    match (arity, fields) {
        (1, [HOp::UVal { off }, ..]) => Some(HOp::GetUnaryValue { fun, loc, off: *off }),
        (2, [HOp::UAtom { atom }, HOp::UVar { off }, ..]) => Some(HOp::GetBinaryConstant {
            fun,
            loc,
            value: Cell::atm(*atom),
            b: *off,
        }),
        (2, [HOp::UInt { val }, HOp::UVar { off }, ..]) => Some(HOp::GetBinaryConstant {
            fun,
            loc,
            value: Cell::immediate(*val),
            b: *off,
        }),
        (1, [HOp::UVar { off }, ..]) => Some(HOp::GetUnaryVar { fun, loc, off: *off }),
        (1, [HOp::UInt { val }, ..]) => Some(HOp::GetUnaryConstant {
            fun,
            loc,
            value: Cell::immediate(*val),
        }),
        (1, [HOp::UAtom { atom }, ..]) => Some(HOp::GetUnaryConstant {
            fun,
            loc,
            value: Cell::atm(*atom),
        }),
        (2, [HOp::UVar { off: a }, HOp::UVar { off: b }, ..]) => Some(HOp::GetBinaryVars {
            fun,
            loc,
            a: *a,
            b: *b,
        }),
        (2, [x, y, ..]) => field(x).zip(field(y)).map(|((a, f), (b, g))| HOp::GetBinary {
            fun,
            loc,
            a,
            b,
            fresh: f | (g << 1),
        }),
        (3, [x, y, z, ..]) => field(x)
            .zip(field(y))
            .zip(field(z))
            .map(|(((a, f), (b, g)), (c, h))| HOp::GetTernary {
                fun,
                loc,
                a,
                b,
                c,
                fresh: f | (g << 1) | (h << 2),
            }),
        _ => None,
    }
}

fn fuse_build(hops: &mut Rc<[HOp]>) {
    if hops.len() < 2 {
        return;
    }
    let mut rest = hops.as_ref();
    let mut out = Vec::with_capacity(rest.len());
    while !rest.is_empty() {
        if let [HOp::PutVar { off: a, reg: r }, HOp::PutVar { off: b, reg: s }, more @ ..] = rest {
            if (a | b) & TEMP == 0 && *s == *r + 1 {
                out.push(HOp::PutSlots {
                    reg: *r,
                    first: *a,
                    second: *b,
                });
                rest = more;
                continue;
            }
        }
        if let [HOp::PutList { loc }, HOp::UVal { off: head }, HOp::UVal { off: tail }, more @ ..] = rest {
            out.push(HOp::PutListPair {
                loc: *loc,
                head: *head,
                tail: *tail,
            });
            rest = more;
        } else {
            out.push(rest[0]);
            rest = &rest[1..];
        }
    }
    *hops = Rc::from(out);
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
    if let Op::Fact(row) = op {
        return row.cells().get(arg as usize).map_or(ANY_KEY, |cell| cell.0);
    }
    let Op::Head { hops, .. } = op else { return ANY_KEY };
    for hop in hops.iter() {
        match *hop {
            HOp::GetLiteral { key, reg, .. } if reg == arg => return key,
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

fn target_width(target: Target, preds: &[Pred]) -> usize {
    match target {
        Target::Pred(id) => preds[id as usize].width as usize,
        Target::Builtin(Builtin::Nl | Builtin::Halt) => 0,
        Target::Builtin(Builtin::Unify | Builtin::Is | Builtin::Cmp(_)) => 2,
        _ => 1,
    }
}

impl<H: Host> Tagged<H> {
    /// Translates a compiled program. Returns `None` if it uses instructions
    /// outside the fused tier. The loader retains the original instructions.
    #[cfg(test)]
    pub(super) fn lower(code: &[Instruction]) -> Option<Self> {
        Self::lower_stream(code.iter(), code.len())
    }

    pub(super) fn lower_stream<T: std::borrow::Borrow<Instruction>>(
        stream: impl Iterator<Item = T>,
        length: usize,
    ) -> Option<Self> {
        let mut ld = Loader {
            atoms: Vec::new(),
            atom_ids: FxHashMap::default(),
            preds: Vec::new(),
            pred_ids: FxHashMap::default(),
        };

        // Static registrations are loader inputs. The executable suffix
        // retains its relative offsets. Rebase absolute targets once and
        // decline lowering if they refer back into the preamble.
        let mut code = stream.peekable();
        let mut base = 0;
        while let Some(item) = code.peek() {
            match item.borrow() {
                Instruction::AssertClause { predicate, address } => {
                    let id = ld.pred(predicate);
                    ld.preds[id as usize].clauses.push(u32::try_from(*address).ok()?);
                }
                Instruction::ClauseInfo { .. } => {}
                _ => break,
            }
            code.next();
            base += 1;
        }
        let code_len = length.checked_sub(base)?;
        let rebase = |address: usize| u32::try_from(address.checked_sub(base)?).ok();
        enum Pre {
            Control(Control),
            Head { nvars: u32, patterns: Box<[CTerm]> },
            Call { target: Target, args: Box<[CTerm]>, tail: bool },
            Compare { op: CmpOp, lhs: AExpr, rhs: AExpr },
            Is { target: CTerm, expr: AExpr },
            PutAtom { reg: u32, atom: u32 },
            PutVar { reg: u32, off: u32 },
            Proceed,
            Cut,
            Fail,
            Nop,
            Halt,
        }
        let mut templates = code.enumerate().map(|(pc, item)| {
            let instr = item.borrow();
            let relative = |offset: isize| (pc + 1).checked_add_signed(offset)
                .filter(|&target| target <= code_len)
                .and_then(|target| u32::try_from(target).ok());
            let p = match instr {
                Instruction::JumpRelative { offset } => Pre::Control(Control::Jump(relative(*offset)?)),
                Instruction::ChoiceRelative { offset } => Pre::Control(Control::Choice(relative(*offset)?)),
                Instruction::Choice { alternative } if *alternative <= length =>
                    Pre::Control(Control::Choice(rebase(*alternative)?)),
                Instruction::SaveChoice { var_id } => Pre::Control(Control::Save(u32::try_from(*var_id).ok()?)),
                Instruction::CutTo { var_id } => Pre::Control(Control::Prune(u32::try_from(*var_id).ok()?)),
                Instruction::ClauseHead { nvars, patterns } => {
                    let pats: Option<Box<[CTerm]>> =
                        patterns.iter().map(|p| ld.cterm(p)).collect();
                    Pre::Head { nvars: *nvars as u32, patterns: pats? }
                },
                Instruction::CallArgs { predicate, args } => {
                    let cargs: Option<Box<[CTerm]>> = args.iter().map(|a| ld.cterm(a)).collect();
                    Pre::Call { target: ld.target(predicate)?, args: cargs?, tail: false }
                },
                Instruction::TailCallArgs { predicate, args } => {
                    let cargs: Option<Box<[CTerm]>> = args.iter().map(|a| ld.cterm(a)).collect();
                    Pre::Call { target: ld.target(predicate)?, args: cargs?, tail: true }
                },
                Instruction::Call { predicate } => {
                    Pre::Call { target: ld.target(predicate)?, args: Box::from([]), tail: false }
                },
                Instruction::Compare { op, lhs, rhs } => {
                    Pre::Compare { op: *op, lhs: ld.aexpr(lhs)?, rhs: ld.aexpr(rhs)? }
                },
                Instruction::IsTerm { target, expr } => {
                    Pre::Is { target: ld.cterm(target)?, expr: ld.aexpr(expr)? }
                },
                Instruction::ClauseInfo { .. } => Pre::Nop,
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
            Some(p)
        });

        // Only the entry block lacks a declared activation width. Buffer
        // those templates while counting slots and stream the clause bodies.
        let mut pre = Vec::new();
        for template in templates.by_ref() {
            let op = template?;
            let first_head = matches!(op, Pre::Head { .. });
            pre.push(op);
            if first_head { break; }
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
                Pre::Control(Control::Save(off) | Control::Prune(off)) | Pre::PutVar { off, .. } => {
                    entry_natural = entry_natural.max(*off as usize + 1);
                },
                _ => {},
            }
        }

        // Pass 2: flatten patterns/arguments into micro-op streams, tracking
        // a per-clause context so nested compounds get hidden slots and the
        // clause's variable count is patched to include them.
        let mut ops: Vec<Op> = Vec::with_capacity(code_len);
        let mut call_widths = Vec::new();
        let mut ctx = ClauseCtx::new(entry_natural as u32);
        // Index of the Head op the current context belongs to (None = entry).
        let mut ctx_head: Option<usize> = None;
        let mut entry_vars = entry_natural;
        let mut literals = Vec::new();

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

        let mut stream = pre.into_iter().map(Some).chain(templates).peekable();
        while let Some(p) = stream.next() {
            let op = match p? {
                Pre::Head { nvars, patterns } => {
                    finish_ctx!();
                    ctx = ClauseCtx::new(nvars);
                    ctx_head = Some(ops.len());
                    // Only a closed scalar head with an immediate return
                    // can omit the match stream and activation. Keep the
                    // Proceed at its own PC for other incoming edges.
                    if nvars == 0 && matches!(stream.peek(), Some(Some(Pre::Proceed))) {
                        if let Some(row) = FactRow::from_patterns(&patterns) {
                            ops.push(Op::Fact(row));
                            continue;
                        }
                    }
                    let mut hops = Vec::new();
                    let arity = patterns.len() as u32;
                    for (i, pat) in patterns.into_vec().into_iter().enumerate() {
                        let reg = i as u32;
                        if let Some(key) = pat.literal_key() {
                            let id = u32::try_from(literals.len()).ok()?;
                            literals.push(pat);
                            hops.push(HOp::GetLiteral { key, reg, id });
                        } else {
                            flatten_match(&pat, Loc::Reg(reg), &mut hops, &mut ctx);
                        }
                    }
                    Op::Head {
                        nvars,
                        arity,
                        prefix: 0,
                        exit: HeadExit::Next,
                        hops: Rc::from(hops),
                    }
                },
                Pre::Call { target, args, tail } => {
                    call_widths.push(args.len());
                    let mut hops = Vec::new();
                    for (i, a) in args.into_vec().into_iter().enumerate() {
                        let reg = i as u32;
                        // Only clause bodies run repeatedly. Entry arguments
                        // and terms with variables use normal construction.
                        if ctx_head.is_some() && a.literal_key().is_some() {
                            let id = u32::try_from(literals.len()).ok()?;
                            literals.push(a);
                            hops.push(HOp::PutLiteral { id, reg });
                        } else {
                            flatten_build(&a, reg, &mut hops, &mut ctx);
                        }
                    }
                    if tail {
                        Op::TailCall { target, hops: Rc::from(hops) }
                    } else {
                        Op::Call { target, hops: Rc::from(hops) }
                    }
                },
                Pre::Compare { op, lhs, rhs } => Op::Compare { op, lhs, rhs },
                Pre::Is { target, expr } => Op::Is { target, expr, fresh: false },
                Pre::PutAtom { reg, atom } => Op::PutAtom { reg, atom },
                Pre::PutVar { reg, off } => Op::PutVar { reg, off },
                Pre::Control(c) => Op::Control(c),
                Pre::Proceed => Op::Proceed,
                Pre::Cut => Op::Cut { returns: false },
                Pre::Fail => Op::Fail,
                Pre::Nop => Op::Nop,
                Pre::Halt => Op::Halt,
            };
            ops.push(op);
        }
        finish_ctx!();

        if ops.len() != code_len { return None; }
        for pred in &mut ld.preds {
            pred.tags.reserve(pred.clauses.len());
            for addr in &mut pred.clauses {
                *addr = rebase(*addr as usize)?;
                let head = ops.get(*addr as usize)?;
                pred.tags.push(head_key(head, 0));
                pred.width = pred.width.max(match head {
                    Op::Head { arity, .. } => *arity,
                    Op::Fact(row) => row.cells().len() as u32,
                    _ => u32::MAX,
                });
            }
            if pred.tags == [ANY_KEY, ANY_KEY] && pred.width != u32::MAX {
                for r in 1..pred.width.min(8) {
                    let a = head_key(&ops[pred.clauses[0] as usize], r);
                    let b = head_key(&ops[pred.clauses[1] as usize], r);
                    if a != ANY_KEY || b != ANY_KEY {
                        pred.scan_arg = r;
                        pred.tags.copy_from_slice(&[a,b]);
                        if a != b { break; }
                    }
                }
            }
            pred.indexes = Index::build(pred, &ops);
            pred.masks = index::MaskIndex::build(pred, &ops);
        }
        // Register file: widest op footprint.
        let mut nregs = 8usize;
        let mut observable_regs = 0;
        let mut widths = call_widths.into_iter();
        for op in &ops {
            match op {
                Op::Head { arity, .. } => nregs = nregs.max(*arity as usize),
                Op::Fact(row) => nregs = nregs.max(row.cells().len()),
                Op::Control(Control::Choice(_)) => observable_regs = usize::MAX,
                Op::Call { target, hops } | Op::TailCall { target, hops } => {
                    let supplied = widths.next()?;
                    let live = target_width(*target, &ld.preds);
                    if supplied < live {
                        observable_regs = observable_regs.max(live);
                    }
                    for h in hops.iter() {
                        match h {
                            HOp::PutVar { reg, .. }
                            | HOp::PutAtom { reg, .. }
                            | HOp::PutLiteral { reg, .. }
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

        // The frontend conservatively retains a frame for callees with
        // cuts. Here enter_pred records each callee's cut boundary even
        // on a tail transfer. A bare return needs no new continuation.
        let mut in_clause = false;
        for i in 0..ops.len().saturating_sub(1) {
            in_clause |= matches!(ops[i], Op::Head { .. } | Op::Fact(_));
            if in_clause && matches!(ops[i + 1], Op::Proceed) {
                if let Op::Call { target: target @ Target::Pred(_), hops } = &ops[i] {
                    ops[i] = Op::TailCall { target: *target, hops: Rc::clone(hops) };
                }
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
        let ntemps = allocate::allocate(&mut ops, nregs as u32, entry_vars)?;

        // Lower builders first so that a head can absorb the complete
        // argument stream of its immediately following tail call.
        let targets: Vec<_> = ld.preds.iter().map(tag_targets).collect();
        for op in &mut ops {
            if let Op::Call { hops, .. } | Op::TailCall { hops, .. } = op {
                fuse_build(hops);
            }
        }
        for i in 0..ops.len() {
            let (here, after) = ops[i..].split_first_mut()?;
            match here {
                Op::Head { prefix, hops, exit, .. } => {
                    *exit = match after.first() {
                        // Read only after the entire head succeeds. Keep
                        // the original instruction for other entry edges.
                        Some(Op::Compare { op, lhs: AExpr::Var(a), rhs: AExpr::Var(b) }) =>
                            HeadExit::CompareSlots { op: *op, lhs: *a, rhs: *b },
                        Some(Op::Compare { op, lhs: AExpr::Var(src), rhs: AExpr::Int(value) }) =>
                            HeadExit::CompareInt { op: *op, src: *src, value: *value },
                        Some(Op::TypeTest {mask, src}) => HeadExit::TypeTest {mask: *mask, src: *src},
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
                        if let [HOp::GetStruct { fun, arity, loc }, fields @ ..] = rest {
                            if let Some(op) = fuse_structure(*fun, *arity, *loc, fields) {
                                fused.push(op);
                                rest = &fields[*arity as usize..];
                                continue;
                            }
                        }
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
                Op::Cut { returns } => *returns = matches!(after.first(), Some(Op::Proceed)),
                Op::Is {target: CTerm::Var(dst), expr, fresh} => {
                    if let Some((src, delta)) = offset(expr) {
                        *here = Op::Offset {dst: *dst, src, delta, fresh: *fresh};
                    }
                }
                Op::Compare {op: cmp, lhs: AExpr::Var(a), rhs: AExpr::Var(b)} =>
                    *here = Op::CompareSlots {op: *cmp, lhs: *a, rhs: *b},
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

        let mut machine = Tagged {
            next_var: 0,
            code: Image(Rc::new(ops)),
            pc: 0,
            uf: heap,
            registers: vec![Cell::EMPTY; nregs + ntemps],
            control_stack: Vec::with_capacity(64),
            choice_stack: Vec::with_capacity(64),
            var_base: 0,
            predicate_table: ld.preds,
            unify_stack: Vec::with_capacity(32),
            host: Default::default(),
            storage: Cells {
                literals: Vec::with_capacity(literals.len()),
                halted: false,
                observable_regs: observable_regs.min(nregs + ntemps),
                arg_bank: Vec::with_capacity(256),
                frame: 0,
                cut_boundary: 0,
                trail: Vec::with_capacity(256),
                hb: 0,
                cur_nvars: entry_vars,
                gc_threshold: GC_INITIAL_THRESHOLD,
                spare_heap: Vec::new(),
                atoms: ld.atoms,
                out: String::new(),
            },
        };
        // Allocate before any choice point so rollback cannot reclaim
        // these cells. No variable or mutable term may enter this table.
        for term in literals {
            let root = machine.build(&term);
            machine.storage.literals.push(root);
        }
        Some(machine)
    }

    // -----------------------------------------------------------------
    // Heap primitives
    // -----------------------------------------------------------------

    /// Follows REF chains to the representative cell.
    #[inline(always)]
    fn deref(&self, mut c: Cell) -> Cell {
        while c.tag() == TAG_REF {
            let next = self.uf[c.addr()];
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
        if a < self.storage.hb {
            self.storage.trail.push(a as u32);
        }
        self.uf[a] = c;
    }

    // -----------------------------------------------------------------
    // Unification
    // -----------------------------------------------------------------

    fn unify(&mut self, a: Cell, b: Cell) -> bool {
        super::unification::unify(self, a, b)
    }

    // -----------------------------------------------------------------
    // Term construction and head matching
    // -----------------------------------------------------------------

    #[inline(always)]
    fn slot(&self, off: u32) -> Cell {
        if off & TEMP != 0 {
            self.registers[(off ^ TEMP) as usize]
        } else {
            self.uf[self.var_base + off as usize]
        }
    }

    #[inline(always)]
    fn store(&mut self, off: u32, c: Cell) {
        if off & TEMP != 0 {
            self.registers[(off ^ TEMP) as usize] = c;
        } else {
            self.uf[self.var_base + off as usize] = c;
        }
    }

    // A variable synthesized in write mode can escape through the term.
    // Give it stable identity even when its local handle is temporary.
    fn fresh_ref(&mut self, off: u32) -> Cell {
        if off & TEMP == 0 {
            return Cell::r#ref(self.var_base + off as usize);
        }
        let c = Cell::r#ref(self.uf.len());
        self.uf.push(c);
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
                let a = self.uf.len();
                self.uf.push(hc);
                self.uf.push(tc);
                Cell::lis(a)
            },
            CTerm::Struct(f, args) => {
                let cells: Vec<Cell> = args.iter().map(|x| self.build(x)).collect();
                let a = self.uf.len();
                self.uf.push(Cell::fun(*f, args.len()));
                self.uf.extend_from_slice(&cells);
                Cell::str(a)
            },
        }
    }

    /// Read an argument or a compiler-assigned variable location.
    #[inline(always)]
    fn loc_cell(&self, loc: Loc) -> Cell {
        match loc {
            Loc::Reg(r) => self.registers[r as usize],
            Loc::Slot(off) => self.slot(off),
        }
    }

    #[inline(always)]
    fn match_fields<const N: usize>(&mut self, loc: Loc, fun: u32, fields: [u32; N], fresh: u8) -> bool {
        let d = self.deref(self.loc_cell(loc));
        let f = Cell::fun(fun, N);
        match d.tag() {
            TAG_STR => {
                if self.uf[d.addr()] != f {
                    return false;
                }
                for (i, off) in fields.into_iter().enumerate() {
                    let value = self.uf[d.addr() + 1 + i];
                    if fresh & (1 << i) != 0 {
                        self.store(off, value);
                    } else if !self.unify(self.slot(off), value) {
                        return false;
                    }
                }
            }
            TAG_REF => {
                let mut values = [Cell::EMPTY; N];
                for (i, off) in fields.into_iter().enumerate() {
                    values[i] = if fresh & (1 << i) != 0 {
                        self.fresh_ref(off)
                    } else {
                        self.slot(off)
                    };
                }
                self.bind(d.addr(), Cell::str(self.uf.len()));
                self.uf.push(f);
                self.uf.extend_from_slice(&values);
            }
            _ => return false,
        }
        true
    }

    #[inline(always)]
    fn store_loc(&mut self, loc: Loc, value: Cell) {
        match loc {
            Loc::Reg(r) => self.registers[r as usize] = value,
            Loc::Slot(off) => self.store(off, value),
        }
    }

    // Argument construction is bottom-up. No field allocates a variable,
    // so values can be appended directly without reserving placeholders.
    #[inline(always)]
    fn build_args(&mut self, hops: &[HOp]) {
        for &op in hops {
            match op {
                HOp::PutSlots { reg, first, second } => {
                    let dest = &mut self.registers[reg as usize..reg as usize + 2];
                    dest[0] = self.uf[self.var_base + first as usize];
                    dest[1] = self.uf[self.var_base + second as usize];
                }
                HOp::PutVar { off, reg } => self.registers[reg as usize] = self.slot(off),
                HOp::PutAtom { atom, reg } => self.registers[reg as usize] = Cell::atm(atom),
                HOp::PutLiteral { id, reg } => self.registers[reg as usize] = self.storage.literals[id as usize],
                HOp::PutInt { val, reg } => self.registers[reg as usize] = Cell::immediate(val),
                HOp::UVal { off } => self.uf.push(self.deref(self.slot(off))),
                HOp::UInt { val } => self.uf.push(Cell::immediate(val)),
                HOp::UAtom { atom } => self.uf.push(Cell::atm(atom)),
                HOp::PutListPair { loc, head, tail } => {
                    let pair = Cell::lis(self.uf.len());
                    self.uf
                        .extend_from_slice(&[self.deref(self.slot(head)), self.deref(self.slot(tail))]);
                    self.store_loc(loc, pair);
                }
                HOp::PutList { loc } => self.store_loc(loc, Cell::lis(self.uf.len())),
                HOp::PutStruct { loc, fun, arity } => {
                    self.store_loc(loc, Cell::str(self.uf.len()));
                    self.uf.push(Cell::fun(fun, arity as usize));
                }
                _ => unreachable!(),
            }
        }
    }

    /// Run head matching. Fused tail calls can end with a build stream.
    #[inline(always)]
    fn run_hops(&mut self, hops: &[HOp]) -> bool {
        let mut rs = 0;
        let mut writing = false;
        for (i, &op) in hops.iter().enumerate() {
            match op {
                HOp::GetLiteral { reg, id, .. } => {
                    let d = self.deref(self.registers[reg as usize]);
                    let literal = self.storage.literals[id as usize];
                    if d.tag() == TAG_REF {
                        self.bind(d.addr(), literal);
                    } else if !self.unify(d, literal) {
                        return false;
                    }
                }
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
                    let d = self.deref(self.registers[reg as usize]);
                    match d.tag() {
                        TAG_LIS => {
                            let pair = &self.uf[d.addr()..d.addr() + 2];
                            self.registers[head as usize] = pair[0];
                            self.registers[tail as usize] = pair[1];
                        }
                        TAG_REF => {
                            let a = self.uf.len();
                            let h = Cell::r#ref(a + 2);
                            let t = Cell::r#ref(a + 3);
                            self.bind(d.addr(), Cell::lis(a));
                            self.uf.extend_from_slice(&[h, t, h, t]);
                            self.registers[head as usize] = h;
                            self.registers[tail as usize] = t;
                        }
                        _ => return false,
                    }
                }
                HOp::MatchListHead { reg, head, tail } => {
                    let d = self.deref(self.registers[reg as usize]);
                    let h = self.registers[head as usize];
                    match d.tag() {
                        TAG_LIS => {
                            if !self.unify(h, self.uf[d.addr()]) { return false; }
                            self.registers[tail as usize] = self.uf[d.addr() + 1];
                        }
                        TAG_REF => {
                            let a = self.uf.len();
                            let t = Cell::r#ref(a + 2);
                            self.bind(d.addr(), Cell::lis(a));
                            self.uf.extend_from_slice(&[h, t, t]);
                            self.registers[tail as usize] = t;
                        }
                        _ => return false,
                    }
                }
                HOp::GetListPair {loc, head, tail, fresh_head, fresh_tail} => {
                    let d = self.deref(self.loc_cell(loc));
                    match d.tag() {
                        TAG_LIS => {
                            let h = self.uf[d.addr()];
                            if fresh_head { self.store(head, h); }
                            else if !self.unify(self.slot(head), h) { return false; }
                            let t = self.uf[d.addr() + 1];
                            if fresh_tail { self.store(tail, t); }
                            else if !self.unify(self.slot(tail), t) { return false; }
                        }
                        TAG_REF => {
                            // Preserve aliasing when a component shares the
                            // destination or when both components are equal.
                            let h = if fresh_head {self.fresh_ref(head)} else {self.slot(head)};
                            let t = if fresh_tail {self.fresh_ref(tail)} else {self.slot(tail)};
                            self.bind(d.addr(), Cell::lis(self.uf.len()));
                            self.uf.extend_from_slice(&[h, t]);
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
                            let a = self.uf.len();
                            self.bind(d.addr(), Cell::lis(a));
                            rs = a;
                            self.uf.resize(rs + 2, Cell::EMPTY);
                            writing = true;
                        },
                        _ => return false,
                    }
                },
                HOp::GetBinaryConstant { fun, loc, value, b } => {
                    let d = self.deref(self.loc_cell(loc));
                    let f = Cell::fun(fun, 2);
                    match d.tag() {
                        TAG_STR => {
                            if self.uf[d.addr()] != f || !self.unify(value, self.uf[d.addr() + 1]) {
                                return false;
                            }
                            self.store(b, self.uf[d.addr() + 2]);
                        }
                        TAG_REF => {
                            let y = self.fresh_ref(b);
                            self.bind(d.addr(), Cell::str(self.uf.len()));
                            self.uf.extend_from_slice(&[f, value, y]);
                        }
                        _ => return false,
                    }
                }
                HOp::GetUnaryValue { fun, loc, .. } | HOp::GetUnaryConstant { fun, loc, .. } => {
                    let value = match op {
                        HOp::GetUnaryValue { off, .. } => self.slot(off),
                        HOp::GetUnaryConstant { value, .. } => value,
                        _ => unreachable!(),
                    };
                    let d = self.deref(self.loc_cell(loc));
                    let f = Cell::fun(fun, 1);
                    match d.tag() {
                        TAG_STR => {
                            if self.uf[d.addr()] != f || !self.unify(value, self.uf[d.addr() + 1]) {
                                return false;
                            }
                        }
                        TAG_REF => {
                            self.bind(d.addr(), Cell::str(self.uf.len()));
                            self.uf.extend_from_slice(&[f, value]);
                        }
                        _ => return false,
                    }
                }
                HOp::GetUnaryVar { fun, loc, off } => {
                    let d = self.deref(self.loc_cell(loc));
                    let f = Cell::fun(fun, 1);
                    match d.tag() {
                        TAG_STR => {
                            if self.uf[d.addr()] != f {
                                return false;
                            }
                            self.store(off, self.uf[d.addr() + 1]);
                        }
                        TAG_REF => {
                            let x = self.fresh_ref(off);
                            self.bind(d.addr(), Cell::str(self.uf.len()));
                            self.uf.extend_from_slice(&[f, x]);
                        }
                        _ => return false,
                    }
                }
                HOp::GetBinary {
                    fun,
                    loc,
                    a,
                    b,
                    fresh,
                } => {
                    if !self.match_fields(loc, fun, [a, b], fresh) {
                        return false;
                    }
                }
                HOp::GetTernary {
                    fun,
                    loc,
                    a,
                    b,
                    c,
                    fresh,
                } => {
                    if !self.match_fields(loc, fun, [a, b, c], fresh) {
                        return false;
                    }
                }
                HOp::GetBinaryVars { fun, loc, a, b } => {
                    let d = self.deref(self.loc_cell(loc));
                    let f = Cell::fun(fun, 2);
                    match d.tag() {
                        TAG_STR => {
                            if self.uf[d.addr()] != f {
                                return false;
                            }
                            let (x, y) = (self.uf[d.addr() + 1], self.uf[d.addr() + 2]);
                            self.store(a, x);
                            self.store(b, y);
                        }
                        TAG_REF => {
                            let start = self.uf.len();
                            self.bind(d.addr(), Cell::str(start));
                            // Append both fields and any escaping register variables
                            // in one allocation. Permanent slots already have identity.
                            let mut cells = [f, Cell::EMPTY, Cell::EMPTY, Cell::EMPTY, Cell::EMPTY];
                            let mut len = 3;
                            for (i, off) in [a, b].into_iter().enumerate() {
                                if off & TEMP == 0 {
                                    cells[i + 1] = Cell::r#ref(self.var_base + off as usize);
                                } else {
                                    let r = Cell::r#ref(start + len);
                                    self.store(off, r);
                                    cells[i + 1] = r;
                                    cells[len] = r;
                                    len += 1;
                                }
                            }
                            self.uf.extend_from_slice(&cells[..len]);
                        }
                        _ => return false,
                    }
                }
                HOp::GetStruct { fun, arity, loc } => {
                    let d = self.deref(self.loc_cell(loc));
                    match d.tag() {
                        TAG_STR => {
                            let a = d.addr();
                            if self.uf[a] != Cell::fun(fun, arity as usize) {
                                return false;
                            }
                            rs = a + 1;
                            writing = false;
                        },
                        TAG_REF => {
                            let fa = self.uf.len();
                            self.uf.push(Cell::fun(fun, arity as usize));
                            self.bind(d.addr(), Cell::str(fa));
                            rs = fa + 1;
                            self.uf.resize(rs + arity as usize, Cell::EMPTY);
                            writing = true;
                        },
                        _ => return false,
                    }
                },
                HOp::PutLiteral { .. } | HOp::PutSlots { .. } | HOp::PutVar { .. } | HOp::PutAtom { .. } | HOp::PutInt { .. }
                | HOp::PutListPair { .. } | HOp::PutList { .. } | HOp::PutStruct { .. } => {
                    self.build_args(&hops[i..]);
                    return true;
                }
                HOp::UVar { off } => {
                    if writing {
                        self.uf[rs] = self.fresh_ref(off);
                        rs += 1;
                    } else {
                        let c = self.uf[rs];
                        rs += 1;
                        self.store(off, c);
                    }
                },
                HOp::UVal { off } => {
                    if writing {
                        let v = self.deref(self.slot(off));
                        self.uf[rs] = v;
                        rs += 1;
                    } else {
                        let c = self.uf[rs];
                        rs += 1;
                        if !self.unify(self.slot(off), c) {
                            return false;
                        }
                    }
                },
                HOp::UAtom { atom } => {
                    if writing {
                        self.uf[rs] = Cell::atm(atom);
                        rs += 1;
                    } else {
                        let c = self.uf[rs];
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
                        self.uf[rs] = Cell::immediate(val);
                        rs += 1;
                    } else {
                        let c = self.uf[rs];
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

    #[inline]
    fn test_type(&self, mask: u8, src: u32) -> Result<(), MachineError> {
        if mask & (1 << self.deref(self.slot(src)).tag()) != 0 {
            Ok(())
        } else {
            Err(MachineError::UnificationFailed(String::new()))
        }
    }

    #[inline]
    fn compare_int(&self, op: CmpOp, src: u32, value: i64) -> Result<(), MachineError> {
        if op.holds(self.eval_cell(self.slot(src))?, value) {
            Ok(())
        } else {
            Err(MachineError::ComparisonFailed(String::new()))
        }
    }

    #[inline]
    fn compare_slots(&self, op: CmpOp, lhs: u32, rhs: u32) -> Result<(), MachineError> {
        let a = self.eval_cell(self.slot(lhs))?;
        let b = self.eval_cell(self.slot(rhs))?;
        if op.holds(a, b) {
            Ok(())
        } else {
            Err(MachineError::ComparisonFailed(String::new()))
        }
    }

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
    #[inline(always)]
    fn eval_cell(&self, c: Cell) -> Result<i64, MachineError> {
        if c.tag() == TAG_INT {
            return Ok(c.int());
        }
        self.eval_indirect(c)
    }

    fn eval_indirect(&self, c: Cell) -> Result<i64, MachineError> {
        let d = self.deref(c);
        match d.tag() {
            TAG_INT => Ok(d.int()),
            TAG_REF => Err(MachineError::instantiation()),
            TAG_STR => {
                let a = d.addr();
                let fun = self.uf[a];
                let name = &*self.storage.atoms[fun.fun_atom() as usize];
                if fun.fun_arity() == 2 && matches!(name,"+"|"-"|"*"|"//"|"mod") {
                    let x = self.eval_cell(self.uf[a + 1])?;
                    let y = self.eval_cell(self.uf[a + 2])?;
                    binary(name, x, y)
                } else if fun.fun_arity() == 1 && name == "-" {
                    negate(self.eval_cell(self.uf[a + 1])?)
                } else {
                    Err(MachineError::evaluable(name, fun.fun_arity()))
                }
            },
            TAG_ATM => Err(MachineError::evaluable(&self.storage.atoms[d.addr()],0)),
            TAG_LIS => Err(MachineError::evaluable(".",2)),
            _ => Err(MachineError::ArithmeticError("Not an arithmetic term".to_string())),
        }
    }

    // -----------------------------------------------------------------
    // Output
    // -----------------------------------------------------------------

    fn output_term(&self, cell: Cell, active: &mut std::collections::HashSet<(u64,usize)>, depth: usize) -> Result<Term, MachineError> {
        let error = H::output_error;
        let d = self.deref(cell);
        let key = (d.tag(), d.addr());
        if matches!(d.tag(), TAG_LIS | TAG_STR) && active.contains(&key) {
            return Err(error(Term::compound("representation_error", vec![Term::str("cyclic_term")])));
        }
        if depth > 256 { return Err(error(Term::compound("resource_error", vec![Term::str("finite_memory")]))); }
        Ok(match d.tag() {
            TAG_INT => Term::Const(d.int()),
            TAG_ATM => Term::Str(self.storage.atoms[d.addr()].clone()),
            TAG_REF => Term::Var(d.addr()),
            TAG_LIS => {
                // A flat list is not deep nesting. Walk its spine iteratively,
                // retaining active cells so cyclic tails and heads are rejected.
                let mut cursor = d;
                let mut keys = Vec::new();
                let mut values = Vec::new();
                while cursor.tag() == TAG_LIS {
                    let key = (TAG_LIS, cursor.addr());
                    if !active.insert(key) { return Err(error(Term::compound("representation_error",vec![Term::str("cyclic_term")]))); }
                    keys.push(key);
                    values.push(self.output_term(self.uf[cursor.addr()],active,depth+1)?);
                    cursor = self.deref(self.uf[cursor.addr()+1]);
                }
                let mut tail = self.output_term(cursor,active,depth+1)?;
                for key in keys { active.remove(&key); }
                for head in values.into_iter().rev() { tail=Term::compound(".",vec![head,tail]); }
                tail
            }
            TAG_STR => {
                active.insert(key);
                let a = d.addr();
                let f = self.uf[a];
                let (name,start,count) = (self.storage.atoms[f.fun_atom() as usize].clone(),a+1,f.fun_arity());
                let args = (start..start+count).map(|i|self.output_term(self.uf[i],active,depth+1)).collect::<Result<Vec<_>,_>>()?;
                active.remove(&key);
                Term::compound(name,args)
            }
            _ => return Err(error(Term::str("system_error"))),
        })
    }

    fn flush(&mut self) {
        if !self.storage.out.is_empty() {
            print!("{}", self.storage.out);
            self.storage.out.clear();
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
                self.uf.len(),
                self.choice_stack.len(),
                self.control_stack.len(),
                self.storage.trail.len()
            );
        }
        let hb = self.storage.hb;
        let mut to = std::mem::take(&mut self.storage.spare_heap);
        to.clear();
        to.reserve(self.uf.len() / 2);
        let from = &mut self.uf[..];

        // Phase 1: every activation block, so block-interior REFs forward
        // correctly before any value translation.
        self.var_base = Self::gc_block(from, &mut to, self.var_base, self.storage.cur_nvars);
        for f in self.control_stack.iter_mut() {
            f.var_base = Self::gc_block(from, &mut to, f.var_base as usize, f.nvars as usize) as u32;
        }
        for i in 0..self.choice_stack.len() {
            let (b, n) = (self.choice_stack[i].var_base as usize, self.choice_stack[i].var_nvars as usize);
            self.choice_stack[i].var_base = Self::gc_block(from, &mut to, b, n) as u32;
        }

        // Phase 2: cell roots.
        for c in &mut self.storage.literals {
            *c = Self::gc_translate(from, &mut to, hb, *c);
        }
        for i in 0..self.registers.len() {
            let c = self.registers[i];
            self.registers[i] = Self::gc_translate(from, &mut to, hb, c);
        }
        for i in 0..self.storage.arg_bank.len() {
            let c = self.storage.arg_bank[i];
            self.storage.arg_bank[i] = Self::gc_translate(from, &mut to, hb, c);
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
        let mut new_trail: Vec<u32> = Vec::with_capacity(self.storage.trail.len());
        let mut cp_idx = 0;
        for (idx, &a) in self.storage.trail.iter().enumerate() {
            while cp_idx < self.choice_stack.len() && self.choice_stack[cp_idx].trail_len as usize == idx {
                self.choice_stack[cp_idx].trail_len = new_trail.len() as u32;
                cp_idx += 1;
            }
            let f = from[a as usize];
            if f.tag() == TAG_FWD {
                new_trail.push(f.addr() as u32);
            }
        }
        while cp_idx < self.choice_stack.len() {
            self.choice_stack[cp_idx].trail_len = new_trail.len() as u32;
            cp_idx += 1;
        }
        self.storage.trail = new_trail;

        // Phase 5: swap spaces; all heap anchors move to the new top.
        self.storage.spare_heap = std::mem::replace(&mut self.uf, to);
        let top = self.uf.len() as u32;
        for cp in self.choice_stack.iter_mut() {
            cp.heap_len = top;
        }
        self.storage.hb = if self.choice_stack.is_empty() { 0 } else { top as usize };
        self.storage.gc_threshold = (self.uf.len() * 4).max(GC_INITIAL_THRESHOLD);
    }

    // -----------------------------------------------------------------
    // Control
    // -----------------------------------------------------------------

    #[inline]
    fn trim_frames(&mut self) {
        let protected = self.choice_stack.last().map_or(0, |cp| cp.frame_len);
        self.control_stack.truncate(self.storage.frame.max(protected) as usize);
    }

    /// Transfers to a predicate: argument indexing selects candidate
    /// clauses; more than one candidate leaves a choice point.
    #[inline(always)]
    fn enter_pred(&mut self, id: u32) -> Result<(), MachineError> {
        self.storage.cut_boundary = self.choice_stack.len();
        let pred = &self.predicate_table[id as usize];
        match pred.clauses.as_slice() {
            [pc] => self.pc = *pc as usize,
            [first, second] => {
                let (a, b) = (pred.tags[0], pred.tags[1]);
                if pred.width != 0 && (a != ANY_KEY || b != ANY_KEY) {
                    if let Some(key) = arg_key(&self.uf, self.deref(self.registers[pred.scan_arg as usize])) {
                        match (a == ANY_KEY || a == key, b == ANY_KEY || b == key) {
                            (true, false) => {
                                self.pc = *first as usize;
                                return Ok(());
                            }
                            (false, true) => {
                                self.pc = *second as usize;
                                return Ok(());
                            }
                            (false, false) => return Err(MachineError::UnificationFailed(String::new())),
                            (true, true) => {}
                        }
                    }
                }
                self.pc = *first as usize;
                self.save_choice(id, 1, Candidates::Mask(0), pred.width);
            }
            _ => {
                if let Some((first, rest)) = pred.masks.as_ref().and_then(|idx| idx.lookup(self)) {
                    if first == u32::MAX {
                        return Err(MachineError::UnificationFailed(String::new()));
                    }
                    self.pc = first as usize;
                    if rest != 0 {
                        self.save_choice(
                            id,
                            rest.trailing_zeros(),
                            Candidates::Mask(rest & (rest - 1)),
                            pred.width,
                        );
                    }
                } else if let Some((i, retry)) = pred.indexes.first().and_then(|idx| idx.primary(self)) {
                    let Some(&pc) = pred.clauses.get(i as usize) else {
                        return Err(MachineError::UnificationFailed(String::new()));
                    };
                    self.pc = pc as usize;
                    if let Some((next, remaining)) = retry {
                        self.save_choice(id, next, remaining, pred.width);
                    }
                } else {
                    return self.choose_clause(id);
                }
            }
        }
        Ok(())
    }

    fn choose_clause(&mut self, id: u32) -> Result<(), MachineError> {
        let pred = &self.predicate_table[id as usize];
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
                self.pc = self.predicate_table[id as usize].clauses[i as usize] as usize;
                Ok(())
            },
            (Some(i), Some(next)) => {
                self.save_choice(id, next, remaining, pred_width);
                self.pc = self.predicate_table[id as usize].clauses[i as usize] as usize;
                Ok(())
            },
        }
    }

    #[inline]
    fn save_choice(&mut self, id: u32, next: u32, remaining: Candidates, pred_width: u32) {
        // Save the argument registers the retry will need.
        let width = (pred_width as usize).min(self.registers.len());
        let arg_start = self.storage.arg_bank.len() as u32;
        self.storage.arg_bank.extend_from_slice(&self.registers[..width]);
        self.choice_stack.push(ChoicePoint {
            pred: id,
            next,
            remaining,
            heap_len: self.uf.len() as u32,
            trail_len: self.storage.trail.len() as u32,
            frame_len: self.control_stack.len() as u32,
            var_base: self.var_base as u32,
            var_nvars: self.storage.cur_nvars as u32,
            arg_start,
            arg_count: width as u32,
            frame: self.storage.frame,
            cut_boundary: self.storage.cut_boundary,
        });
        self.storage.hb = self.uf.len();
    }

    pub(super) fn resume(&mut self) -> Result<(), MachineError> {
        self.backtrack()?;
        self.storage.halted = false;
        Ok(())
    }

    pub(super) fn project(&mut self, width: usize) {
        self.storage.observable_regs = self.storage.observable_regs.max(width.min(self.registers.len()));
    }

    pub(super) fn column(&self, index: usize) -> Result<Term, MachineError> {
        let value = self.deref(*self.registers.get(index).ok_or(MachineError::UninitializedRegister(index))?);
        match value.tag() {
            TAG_INT => Ok(Term::Const(value.int())),
            TAG_ATM => Ok(Term::Str(self.storage.atoms[value.addr()].clone())),
            TAG_EMPTY => Err(MachineError::UninitializedRegister(index)),
            _ => Err(MachineError::InvalidControlState("expected a ground scalar column".into())),
        }
    }

    /// Backtracks to the newest viable choice point.
    #[inline(always)]
    fn backtrack(&mut self) -> Result<(), MachineError> {
        if let Some(cp) = self.choice_stack.last_mut() {
            // Rewind: unbind trailed cells, then free everything younger.
            while self.storage.trail.len() > cp.trail_len as usize {
                let a = self.storage.trail.pop().unwrap() as usize;
                self.uf[a] = Cell::r#ref(a);
            }
            self.uf.truncate(cp.heap_len as usize);
            self.control_stack.truncate(cp.frame_len as usize);
            self.storage.frame = cp.frame;
            self.storage.cut_boundary = cp.cut_boundary;
            self.var_base = cp.var_base as usize;
            self.storage.cur_nvars = cp.var_nvars as usize;
            let (s, n) = (cp.arg_start as usize, cp.arg_count as usize);
            let width = if cp.pred == u32::MAX { n - self.storage.cur_nvars } else { n };
            self.registers[..width].copy_from_slice(&self.storage.arg_bank[s..s + width]);
            // Compiled calls overwrite their arguments before GC or use.
            // Only explicitly observable registers need eager invalidation.
            if width < self.storage.observable_regs {
                self.registers[width..self.storage.observable_regs].fill(Cell::EMPTY);
            }

            let more = if cp.pred == u32::MAX {
                self.uf[self.var_base..self.var_base+self.storage.cur_nvars]
                    .copy_from_slice(&self.storage.arg_bank[s+width..s+n]);
                self.pc = cp.next as usize;
                None
            } else {
                let pred = &self.predicate_table[cp.pred as usize];
                self.pc = pred.clauses[cp.next as usize] as usize;
                cp.remaining.take(pred)
            };
            if let Some(next) = more {
                cp.next = next;
                self.storage.hb = cp.heap_len as usize;
            } else {
                self.choice_stack.pop();
                self.storage.arg_bank.truncate(s);
                self.trim_frames();
                self.storage.hb = self.choice_stack.last().map_or(0, |c| c.heap_len as usize);
            }
            return Ok(());
        }
        Err(MachineError::NoChoicePoint)
    }

    fn control(&mut self, op: Control) -> Result<(), MachineError> {
        match op {
            Control::Jump(pc) => self.pc = pc as usize,
            Control::Choice(pc) => {
                // Local alternatives also undo untrailed builder stores.
                self.save_choice(u32::MAX, pc, Candidates::Mask(0), self.registers.len() as u32);
                self.storage.arg_bank.extend_from_slice(&self.uf[self.var_base..self.var_base+self.storage.cur_nvars]);
                self.choice_stack.last_mut().unwrap().arg_count += self.storage.cur_nvars as u32;
            }
            Control::Save(off) => {
                let address = self.var_base + off as usize;
                debug_assert_eq!(self.uf[address], Cell::r#ref(address));
                self.bind(address, Cell::immediate(self.choice_stack.len() as i64));
            }
            Control::Prune(off) => {
                let mark = self.deref(self.slot(off));
                self.prune_mark((mark.tag() == TAG_INT).then(|| mark.int()))?;
            }
        }
        Ok(())
    }

    fn builtin(&mut self, b: Builtin) -> Result<(), MachineError> {
        match b {
            Builtin::Type(mask) => {
                if mask & (1 << self.deref(self.registers[0]).tag()) != 0 {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Builtin::Write => {
                let c = self.registers[0];
                let term = self.output_term(c, &mut std::collections::HashSet::new(), 0)?;
                self.storage.out.push_str(&self.host.render(&term)?);
                Ok(())
            },
            Builtin::Nl => {
                self.storage.out.push('\n');
                self.flush();
                Ok(())
            },
            Builtin::Halt => {
                self.choice_stack.clear();
                self.storage.halted = true;
                Ok(())
            },
            Builtin::Unify => {
                let (a, b) = (self.registers[0], self.registers[1]);
                if self.unify(a, b) {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Builtin::Is => {
                let v = self.eval_cell(self.registers[1])?;
                let (a, b) = (self.registers[0], Cell::immediate(v));
                if self.unify(a, b) {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Builtin::Cmp(op) => {
                let a = self.eval_cell(self.registers[0])?;
                let b = self.eval_cell(self.registers[1])?;
                if op.holds(a, b) {
                    Ok(())
                } else {
                    Err(MachineError::ComparisonFailed(String::new()))
                }
            },
        }
    }

    /// Runs to completion. Logical failures backtrack; with no choice point
    /// left they surface as the result.
    #[inline(never)]
    pub(super) fn run(&mut self) -> Result<(), MachineError> {
        let ops = Rc::clone(&self.code.0);
        let result = super::driver::Dispatch::drive(self, &ops[..]);
        self.flush();
        result.map_err(|e| self.host.normalize(e))
    }

    #[inline]
    fn proceed(&mut self) {
        if self.storage.frame != 0 {
            let f = self.control_stack[self.storage.frame as usize - 1];
            self.storage.frame = f.parent;
            self.storage.cut_boundary = f.cut_boundary;
            self.trim_frames();
            self.pc = f.ret_pc as usize;
            self.var_base = f.var_base as usize;
            self.storage.cur_nvars = f.nvars as usize;
        }
    }

    #[cold]
    fn collect_for(&mut self, target: Target) {
        let live = target_width(target, &self.predicate_table);
        if let Some(dead) = self.registers.get_mut(live..) { dead.fill(Cell::EMPTY); }
        self.gc();
    }

    #[inline(always)]
    fn execute(&mut self, op: &Op) -> Result<(), MachineError> {
        match op {
            Op::Fact(row) => {
                self.var_base = self.uf.len();
                self.storage.cur_nvars = 0;
                for (i, &value) in row.cells().iter().enumerate() {
                    let arg = self.deref(self.registers[i]);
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
                // Register-only clauses have no activation cells to
                // initialize or trace. Their base is never read by a slot.
                self.storage.cur_nvars = *nvars as usize;
                if *nvars != 0 {
                    let base = self.uf.len();
                    self.var_base = base;
                    if *prefix != 0 {
                        self.uf.extend_from_slice(&self.registers[..*prefix as usize]);
                    }
                    for i in *prefix as usize..*nvars as usize {
                        self.uf.push(Cell::r#ref(base + i));
                    }
                }
                if !hops.is_empty() && !self.run_hops(hops) {
                    return Err(MachineError::UnificationFailed(String::new()));
                }
                match *exit {
                    HeadExit::Next => Ok(()),
                    HeadExit::TypeTest {mask, src} => {
                        self.pc += 1;
                        self.test_type(mask, src)
                    }
                    HeadExit::CompareInt {op, src, value} => {
                        self.pc += 1;
                        self.compare_int(op, src, value)
                    }
                    HeadExit::CompareSlots {op, lhs, rhs} => {
                        self.pc += 1;
                        self.compare_slots(op, lhs, rhs)
                    }
                    HeadExit::Return => {
                        self.proceed();
                        Ok(())
                    }
                    HeadExit::Tail { pred, ref by_tag } => {
                        if self.uf.len() >= self.storage.gc_threshold { self.collect_for(Target::Pred(pred)); }
                        if let Some(&addr) = by_tag.get(self.registers[0].tag() as usize) {
                            if addr != u32::MAX {
                                self.storage.cut_boundary = self.choice_stack.len();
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
                if !hops.is_empty() { self.build_args(hops); }
                if self.uf.len() >= self.storage.gc_threshold {
                    self.collect_for(*target);
                }
                match target {
                    Target::Builtin(b) => self.builtin(*b),
                    Target::Pred(id) => {
                        if matches!(op, Op::TailCall {..}) { return self.enter_pred(*id); }
                        self.control_stack.push(Frame {
                            parent: self.storage.frame,
                            ret_pc: self.pc as u32,
                            cut_boundary: self.storage.cut_boundary,
                            var_base: self.var_base as u32,
                            nvars: self.storage.cur_nvars as u32,
                        });
                        self.storage.frame = self.control_stack.len() as u32;
                        self.enter_pred(*id)
                    },
                }
            },
            Op::TypeTest {mask, src} => self.test_type(*mask, *src),
            Op::CompareSlots {op, lhs, rhs} => self.compare_slots(*op, *lhs, *rhs),
            Op::CompareInt {op, src, value} => self.compare_int(*op, *src, *value),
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
            Op::PutAtom { reg, atom } => {
                self.registers[*reg as usize] = Cell::atm(*atom);
                Ok(())
            },
            Op::PutVar { reg, off } => {
                self.registers[*reg as usize] = self.slot(*off);
                Ok(())
            },
            Op::Proceed => {
                self.proceed();
                Ok(())
            },
            Op::Control(op) => self.control(*op),
            Op::Cut { returns } => {
                self.prune(self.storage.cut_boundary)?;
                if *returns {
                    self.pc += 1;
                    self.proceed();
                }
                Ok(())
            },
            // Explicit failure only needs a diagnostic at final exhaustion.
            Op::Fail if !self.choice_stack.is_empty() => self.backtrack(),
            Op::Fail => Err(MachineError::UnificationFailed(String::new())),
            Op::Nop => Ok(()),
            Op::Halt => {
                self.storage.halted = true;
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
impl<H: Host> super::unification::Terms for Tagged<H> {
    type Value = Cell;

    #[inline(always)]
    fn resolve_value(&self, value: Cell) -> Cell { self.deref(value) }
    #[inline(always)]
    fn identical(a: &Cell, b: &Cell) -> bool { a == b }
    #[inline(always)]
    fn variable(value: &Cell) -> Option<usize> {
        (value.tag() == TAG_REF).then(|| value.addr())
    }
    #[inline(always)]
    fn bind_value(&mut self, id: usize, value: Cell) { self.bind(id, value); }
    // A cell reclaimed on rollback must never be the target of a surviving link.
    #[inline(always)]
    fn bind_right(a: usize, b: usize) -> bool { a < b }
    #[inline(always)]
    fn work(&mut self) -> &mut Vec<(Cell,Cell)> { &mut self.unify_stack }

    #[inline]
    fn split(&mut self, a: Cell, b: Cell) -> Option<(Cell, Cell)> {
        let (x, y) = (a.addr(), b.addr());
        let (start, end) = match (a.tag(), b.tag()) {
            (TAG_LIS, TAG_LIS) => (0, 1),
            (TAG_STR, TAG_STR) if self.uf[x] == self.uf[y] => (1, self.uf[x].fun_arity()),
            _ => return None,
        };
        // Match the last field first, as in the original heap worklist.
        // Identical handles remain equal across subsequent bindings.
        let mut next = None;
        for i in start..=end {
            let pair = (self.uf[x+i], self.uf[y+i]);
            if pair.0 != pair.1 {
                if let Some(previous) = next.replace(pair) {
                    self.unify_stack.push(previous);
                }
            }
        }
        // All fields identical, including nullary structures.
        Some(next.unwrap_or((a,a)))
    }
}

impl<H: Host> super::driver::Dispatch<[Op]> for Tagged<H> {

    #[inline(always)]
    fn finished(&self, ops: &[Op]) -> bool {
        self.storage.halted || self.pc >= ops.len()
    }
    #[inline(always)]
    fn next_instruction(&mut self, ops: &[Op]) -> Result<(), MachineError> {
        let pc = self.pc;
        self.pc += 1;
        self.execute(&ops[pc])
    }
    fn retry(&mut self) -> Result<(), MachineError> {
        self.backtrack()
    }
}

impl<H: Host> super::driver::Prune for Tagged<H> {
    fn after_prune(&mut self) {
        self.trim_frames();
        self.storage.hb = self.choice_stack.last().map_or(0, |c| c.heap_len as usize);
        self.storage.arg_bank.truncate(self.choice_stack.last().map_or(0, |c| (c.arg_start + c.arg_count) as usize));
        if self.choice_stack.is_empty() { self.storage.trail.clear(); }
    }
}
