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

use std::rc::Rc;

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

/// First-argument index tag for one clause.
#[derive(Debug, Clone, Copy, PartialEq)]
enum IdxTag {
    Any,
    Atom(u32),
    Int(i64),
    List,
    Struct(u32, u16),
}

impl IdxTag {
    /// `arg` is the dereferenced first argument cell, if the register holds
    /// one; `None` or an unbound REF matches every clause.
    #[inline]
    fn matches(self, arg: Option<Cell>) -> bool {
        let c = match arg {
            None => return true,
            Some(c) => c,
        };
        match self {
            IdxTag::Any => true,
            _ if c.tag() == TAG_REF => true,
            IdxTag::Atom(id) => c.tag() == TAG_ATM && c.addr() as u32 == id,
            IdxTag::Int(n) => c.tag() == TAG_INT && c.int() == n,
            IdxTag::List => c.tag() == TAG_LIS,
            IdxTag::Struct(..) => c.tag() == TAG_STR, // functor checked by head
        }
    }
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
    Print,      // debug: ignore quietly
    PrintSubst, // debug: ignore quietly
}

/// One executable op. Translation is 1:1 with the source instructions, so
/// clause addresses carry over unchanged.
#[derive(Debug, Clone)]
enum Op {
    /// Fused clause head: allocate `nvars` fresh variables, then match each
    /// pattern against its argument register.
    Head { nvars: u32, patterns: Rc<[CTerm]> },
    /// Fused call: materialize args into registers, then transfer.
    Call { target: Target, args: Rc<[CTerm]> },
    /// Fused last call: like Call but pushes no frame.
    TailCall { target: Target, args: Rc<[CTerm]> },
    Compare { op: CmpOp, lhs: AExpr, rhs: AExpr },
    Is { target: CTerm, expr: AExpr },
    /// Register a clause (preamble). Tag and width are precomputed.
    Assert { pred: u32, addr: u32, tag: IdxTag, width: u32 },
    /// Query-output helpers.
    PutAtom { reg: u32, atom: u32 },
    PutVar { reg: u32, off: u32 },
    Proceed,
    Cut,
    Fail,
    Halt,
}

#[derive(Debug, Default)]
struct Pred {
    name: Rc<str>,
    clauses: Vec<u32>,
    tags: Vec<IdxTag>,
    /// Argument registers a retry must restore (max head arity).
    width: u32,
}

// ---------------------------------------------------------------------------
// Runtime structures
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Frame {
    ret_pc: u32,
    var_base: u32,
    /// Variable-block length of the suspended activation (GC root info).
    nvars: u32,
}

#[derive(Debug, Clone, Copy)]
struct ChoicePoint {
    pred: u32,
    /// Next clause index to try in the predicate's clause list.
    next: u32,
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
    /// Snapshot of the whole frame stack in `frame_bank[frame_start..]`
    /// (`frame_len` entries). Truncation alone cannot restore frames that
    /// were popped by Proceed after the choice point was created.
    frame_start: u32,
    /// Control-stack depth at creation; Cut prunes deeper choice points.
    call_level: u32,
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
    /// Flat bank of saved control frames for the choice points.
    frame_bank: Vec<Frame>,
    /// Trailed binding addresses (old value is always `REF(addr)`).
    trail: Vec<u32>,
    /// Heap boundary of the newest choice point; bindings below it are
    /// trailed, bindings above will be reclaimed by truncation. 0 when no
    /// choice point exists (nothing needs trailing).
    hb: usize,
    var_base: usize,
    /// Variable-block length of the current activation (GC root info).
    cur_nvars: usize,
    /// GC trigger: collect at the next choice-point-free call once the heap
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
            Term::Const(n) => CTerm::Int(*n as i64),
            Term::Str(s) => CTerm::Atom(self.atom(s)),
            Term::Compound(f, args) if &**f == "." && args.len() == 2 => CTerm::List(
                Box::new(self.cterm(&args[0])?),
                Box::new(self.cterm(&args[1])?),
            ),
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
            Term::Const(n) => AExpr::Int(*n as i64),
            Term::Var(off) => AExpr::Var(*off as u32),
            Term::Compound(op, args) if args.len() == 2 => {
                let a = Box::new(self.aexpr(&args[0])?);
                let b = Box::new(self.aexpr(&args[1])?);
                match &**op {
                    "+" => AExpr::Add(a, b),
                    "-" => AExpr::Sub(a, b),
                    "*" => AExpr::Mul(a, b),
                    "/" => AExpr::Div(a, b),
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

/// Index tag + head arity of a translated clause, read from its Head op.
fn head_info(ops: &[Op], addr: usize) -> (IdxTag, u32) {
    match ops.get(addr) {
        Some(Op::Head { patterns, .. }) => {
            let tag = match patterns.first() {
                None | Some(CTerm::Var(_)) => IdxTag::Any,
                Some(CTerm::Int(n)) => IdxTag::Int(*n),
                Some(CTerm::Atom(a)) => IdxTag::Atom(*a),
                Some(CTerm::List(..)) => IdxTag::List,
                Some(CTerm::Struct(f, args)) => IdxTag::Struct(*f, args.len() as u16),
            };
            (tag, patterns.len() as u32)
        },
        _ => (IdxTag::Any, u32::MAX),
    }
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

        let mut ops = Vec::with_capacity(code.len());
        for instr in code {
            let op = match instr {
                Instruction::ClauseHead { nvars, patterns } => {
                    let pats: Option<Box<[CTerm]>> =
                        patterns.iter().map(|p| ld.cterm(p)).collect();
                    Op::Head { nvars: *nvars as u32, patterns: Rc::from(pats?) }
                },
                Instruction::CallArgs { predicate, args } => {
                    let cargs: Option<Box<[CTerm]>> = args.iter().map(|a| ld.cterm(a)).collect();
                    Op::Call { target: ld.target(predicate), args: Rc::from(cargs?) }
                },
                Instruction::TailCallArgs { predicate, args } => {
                    let cargs: Option<Box<[CTerm]>> = args.iter().map(|a| ld.cterm(a)).collect();
                    Op::TailCall { target: ld.target(predicate), args: Rc::from(cargs?) }
                },
                Instruction::Call { predicate } => {
                    Op::Call { target: ld.target(predicate), args: Rc::from([]) }
                },
                Instruction::Compare { op, lhs, rhs } => Op::Compare {
                    op: *op,
                    lhs: ld.aexpr(lhs)?,
                    rhs: ld.aexpr(rhs)?,
                },
                Instruction::IsTerm { target, expr } => Op::Is {
                    target: ld.cterm(target)?,
                    expr: ld.aexpr(expr)?,
                },
                Instruction::AssertClause { predicate, address } => {
                    // Tag/width filled in a second pass (clause ops may not
                    // be translated yet).
                    Op::Assert {
                        pred: ld.pred(predicate),
                        addr: *address as u32,
                        tag: IdxTag::Any,
                        width: u32::MAX,
                    }
                },
                Instruction::PutStr { register, value } => {
                    Op::PutAtom { reg: *register as u32, atom: ld.atom(value) }
                },
                Instruction::PutVar { register, var_id, .. } => {
                    Op::PutVar { reg: *register as u32, off: *var_id as u32 }
                },
                Instruction::Proceed => Op::Proceed,
                Instruction::Cut => Op::Cut,
                Instruction::Fail => Op::Fail,
                Instruction::Halt => Op::Halt,
                // Anything else is the legacy tier.
                _ => return None,
            };
            ops.push(op);
        }

        // Second pass: fill clause tags/widths now every op exists.
        for i in 0..ops.len() {
            if let Op::Assert { addr, .. } = ops[i] {
                let (tag, width) = head_info(&ops, addr as usize);
                if let Op::Assert { tag: t, width: w, .. } = &mut ops[i] {
                    *t = tag;
                    *w = width;
                }
            }
        }

        // Register file: widest op footprint.
        let mut nregs = 8usize;
        // Entry-segment variables (ops before the first Head run at base 0).
        let mut entry_vars = 0usize;
        let mut seen_head = false;
        for op in &ops {
            match op {
                Op::Head { patterns, .. } => {
                    seen_head = true;
                    nregs = nregs.max(patterns.len());
                },
                Op::Call { args, .. } | Op::TailCall { args, .. } => {
                    nregs = nregs.max(args.len());
                    if !seen_head {
                        for a in args.iter() {
                            entry_vars = entry_vars.max(max_var(a) + 1);
                        }
                    }
                },
                Op::PutAtom { reg, .. } => nregs = nregs.max(*reg as usize + 1),
                Op::PutVar { reg, off } => {
                    nregs = nregs.max(*reg as usize + 1);
                    if !seen_head {
                        entry_vars = entry_vars.max(*off as usize + 1);
                    }
                },
                Op::Is { target, .. } => {
                    if !seen_head {
                        entry_vars = entry_vars.max(max_var(target) + 1);
                    }
                },
                _ => {},
            }
        }

        // Pre-allocate the entry segment's variables at the heap bottom.
        let mut heap = Vec::with_capacity(1024);
        for i in 0..entry_vars {
            heap.push(Cell::r#ref(i));
        }

        Some(HeapMachine {
            ops: Rc::from(ops),
            pc: 0,
            halted: false,
            heap,
            regs: vec![Cell::EMPTY; nregs],
            frames: Vec::with_capacity(64),
            cps: Vec::with_capacity(64),
            arg_bank: Vec::with_capacity(256),
            frame_bank: Vec::with_capacity(256),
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
        debug_assert!(self.unify_stack.is_empty());
        self.unify_stack.push((a, b));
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

    /// Materializes a template as a cell, building structure on the heap.
    fn build(&mut self, t: &CTerm) -> Cell {
        match t {
            CTerm::Var(off) => Cell::r#ref(self.var_base + *off as usize),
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

    /// Unifies a head pattern against a cell without materializing the
    /// pattern (write mode builds only when the cell is unbound).
    fn match_pattern(&mut self, t: &CTerm, cell: Cell) -> bool {
        let d = self.deref(cell);
        match t {
            CTerm::Var(off) => {
                let v = Cell::r#ref(self.var_base + *off as usize);
                self.unify(v, d)
            },
            CTerm::Int(n) => match d.tag() {
                TAG_INT => d.int() == *n,
                TAG_REF => {
                    self.bind(d.addr(), Cell::immediate(*n));
                    true
                },
                _ => false,
            },
            CTerm::Atom(a) => match d.tag() {
                TAG_ATM => d.addr() as u32 == *a,
                TAG_REF => {
                    self.bind(d.addr(), Cell::atm(*a));
                    true
                },
                _ => false,
            },
            CTerm::List(h, tl) => match d.tag() {
                TAG_LIS => {
                    let a = d.addr();
                    let (hc, tc) = (self.heap[a], self.heap[a + 1]);
                    self.match_pattern(h, hc) && self.match_pattern(tl, tc)
                },
                TAG_REF => {
                    let built = self.build(t);
                    self.bind(d.addr(), built);
                    true
                },
                _ => false,
            },
            CTerm::Struct(f, args) => match d.tag() {
                TAG_STR => {
                    let a = d.addr();
                    let fun = self.heap[a];
                    if fun.fun_atom() != *f || fun.fun_arity() != args.len() {
                        return false;
                    }
                    for (i, p) in args.iter().enumerate() {
                        let c = self.heap[a + 1 + i];
                        if !self.match_pattern(p, c) {
                            return false;
                        }
                    }
                    true
                },
                TAG_REF => {
                    let built = self.build(t);
                    self.bind(d.addr(), built);
                    true
                },
                _ => false,
            },
        }
    }

    // -----------------------------------------------------------------
    // Arithmetic
    // -----------------------------------------------------------------

    fn eval(&self, e: &AExpr) -> Result<i64, MachineError> {
        Ok(match e {
            AExpr::Int(n) => *n,
            AExpr::Var(off) => {
                let d = self.deref(Cell::r#ref(self.var_base + *off as usize));
                match d.tag() {
                    TAG_INT => d.int(),
                    TAG_REF => {
                        return Err(MachineError::ArithmeticError(
                            "Arguments are not sufficiently instantiated".to_string(),
                        ))
                    },
                    _ => {
                        return Err(MachineError::ArithmeticError(
                            "Not an arithmetic term".to_string(),
                        ))
                    },
                }
            },
            AExpr::Add(a, b) => self.eval(a)?.wrapping_add(self.eval(b)?),
            AExpr::Sub(a, b) => self.eval(a)?.wrapping_sub(self.eval(b)?),
            AExpr::Mul(a, b) => self.eval(a)?.wrapping_mul(self.eval(b)?),
            AExpr::Div(a, b) => {
                let d = self.eval(b)?;
                if d == 0 {
                    return Err(MachineError::ArithmeticError("Division by zero".to_string()));
                }
                self.eval(a)? / d
            },
            AExpr::Mod(a, b) => {
                let d = self.eval(b)?;
                if d == 0 {
                    return Err(MachineError::ArithmeticError("Division by zero".to_string()));
                }
                self.eval(a)?.rem_euclid(d)
            },
            AExpr::Neg(a) => -self.eval(a)?,
        })
    }

    /// Evaluates a cell as an arithmetic term (for the `is`/comparison
    /// builtins, whose arguments arrive in registers).
    fn eval_cell(&self, c: Cell) -> Result<i64, MachineError> {
        let d = self.deref(c);
        match d.tag() {
            TAG_INT => Ok(d.int()),
            TAG_REF => Err(MachineError::ArithmeticError(
                "Arguments are not sufficiently instantiated".to_string(),
            )),
            TAG_STR => {
                let a = d.addr();
                let fun = self.heap[a];
                let name = &*self.atoms[fun.fun_atom() as usize];
                if fun.fun_arity() == 2 {
                    let x = self.eval_cell(self.heap[a + 1])?;
                    let y = self.eval_cell(self.heap[a + 2])?;
                    match name {
                        "+" => Ok(x.wrapping_add(y)),
                        "-" => Ok(x.wrapping_sub(y)),
                        "*" => Ok(x.wrapping_mul(y)),
                        "/" if y != 0 => Ok(x / y),
                        "mod" if y != 0 => Ok(x.rem_euclid(y)),
                        "/" | "mod" => {
                            Err(MachineError::ArithmeticError("Division by zero".to_string()))
                        },
                        _ => Err(MachineError::ArithmeticError(format!(
                            "Unknown arithmetic functor: {}",
                            name
                        ))),
                    }
                } else if fun.fun_arity() == 1 && name == "-" {
                    Ok(-self.eval_cell(self.heap[a + 1])?)
                } else {
                    Err(MachineError::ArithmeticError("Not an arithmetic term".to_string()))
                }
            },
            _ => Err(MachineError::ArithmeticError("Not an arithmetic term".to_string())),
        }
    }

    // -----------------------------------------------------------------
    // Output
    // -----------------------------------------------------------------

    fn format_cell(&self, c: Cell, out: &mut String) {
        use std::fmt::Write;
        let d = self.deref(c);
        match d.tag() {
            TAG_INT => {
                let _ = write!(out, "{}", d.int());
            },
            TAG_ATM => out.push_str(&self.atoms[d.addr()]),
            TAG_REF => {
                let _ = write!(out, "_G{}", d.addr());
            },
            TAG_LIS => {
                out.push('[');
                let mut a = d.addr();
                loop {
                    self.format_cell(self.heap[a], out);
                    let tail = self.deref(self.heap[a + 1]);
                    match tail.tag() {
                        TAG_LIS => {
                            out.push_str(", ");
                            a = tail.addr();
                        },
                        TAG_ATM if &*self.atoms[tail.addr()] == "[]" => break,
                        _ => {
                            out.push('|');
                            self.format_cell(tail, out);
                            break;
                        },
                    }
                }
                out.push(']');
            },
            TAG_STR => {
                let a = d.addr();
                let fun = self.heap[a];
                let name = &*self.atoms[fun.fun_atom() as usize];
                if name == "-" && fun.fun_arity() == 2 {
                    self.format_cell(self.heap[a + 1], out);
                    out.push('-');
                    self.format_cell(self.heap[a + 2], out);
                    return;
                }
                out.push_str(name);
                out.push('(');
                for i in 1..=fun.fun_arity() {
                    if i > 1 {
                        out.push_str(", ");
                    }
                    self.format_cell(self.heap[a + i], out);
                }
                out.push(')');
            },
            _ => out.push_str("<empty>"),
        }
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
    //   suspended frames, choice points' callers, and the frame snapshots
    //   in the frame bank), and the choice points' saved argument cells.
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
                to.push(if f == c { Cell::r#ref(n) } else { f });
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
        for f in self.frame_bank.iter_mut() {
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

    /// Transfers to a predicate: first-argument indexing selects candidate
    /// clauses; more than one candidate leaves a choice point.
    fn enter_pred(&mut self, id: u32) -> Result<(), MachineError> {
        let pred = &self.preds[id as usize];
        if pred.clauses.is_empty() {
            return Err(MachineError::PredicateNotFound(pred.name.to_string()));
        }
        let arg0 = self.regs.first().map(|&c| self.deref(c)).filter(|c| c.tag() != TAG_EMPTY);
        let n = pred.clauses.len();
        let mut first = None;
        let mut second = None;
        for i in 0..n {
            if pred.tags[i].matches(arg0) {
                if first.is_none() {
                    first = Some(i);
                } else {
                    second = Some(i);
                    break;
                }
            }
        }
        let pred_width = pred.width;
        match (first, second) {
            (None, _) => Err(MachineError::UnificationFailed(String::new())),
            (Some(i), None) => {
                self.pc = self.preds[id as usize].clauses[i] as usize;
                Ok(())
            },
            (Some(i), Some(next)) => {
                // Save the argument registers the retry will need.
                let width = (pred_width as usize).min(self.regs.len());
                let arg_start = self.arg_bank.len() as u32;
                self.arg_bank.extend_from_slice(&self.regs[..width]);
                let frame_start = self.frame_bank.len() as u32;
                self.frame_bank.extend_from_slice(&self.frames);
                self.cps.push(ChoicePoint {
                    pred: id,
                    next: next as u32,
                    heap_len: self.heap.len() as u32,
                    trail_len: self.trail.len() as u32,
                    frame_len: self.frames.len() as u32,
                    var_base: self.var_base as u32,
                    var_nvars: self.cur_nvars as u32,
                    arg_start,
                    arg_count: width as u32,
                    frame_start,
                    call_level: self.frames.len() as u32,
                });
                self.hb = self.heap.len();
                self.pc = self.preds[id as usize].clauses[i] as usize;
                Ok(())
            },
        }
    }

    /// Backtracks to the newest viable choice point.
    fn backtrack(&mut self) -> Result<(), MachineError> {
        while let Some(mut cp) = self.cps.pop() {
            // Rewind: unbind trailed cells, then free everything younger.
            while self.trail.len() > cp.trail_len as usize {
                let a = self.trail.pop().unwrap() as usize;
                self.heap[a] = Cell::r#ref(a);
            }
            self.heap.truncate(cp.heap_len as usize);
            // Restore the control stack from its snapshot (frames may have
            // been pushed above OR popped below the saved depth since).
            let (fs, fl) = (cp.frame_start as usize, cp.frame_len as usize);
            self.frames.clear();
            self.frames.extend_from_slice(&self.frame_bank[fs..fs + fl]);
            self.var_base = cp.var_base as usize;
            self.cur_nvars = cp.var_nvars as usize;
            let (s, n) = (cp.arg_start as usize, cp.arg_count as usize);
            self.regs[..n].copy_from_slice(&self.arg_bank[s..s + n]);

            // Next candidate clause under the (restored) first argument.
            let pred = &self.preds[cp.pred as usize];
            let arg0 =
                self.regs.first().map(|&c| self.deref(c)).filter(|c| c.tag() != TAG_EMPTY);
            let mut i = cp.next as usize;
            let mut chosen = None;
            while i < pred.clauses.len() {
                if pred.tags[i].matches(arg0) {
                    chosen = Some(i);
                    break;
                }
                i += 1;
            }
            match chosen {
                None => {
                    // Exhausted: release its saved state and keep popping.
                    self.arg_bank.truncate(s);
                    self.frame_bank.truncate(fs);
                    self.hb = self.cps.last().map_or(0, |c| c.heap_len as usize);
                    continue;
                },
                Some(i) => {
                    let clause = pred.clauses[i] as usize;
                    // Does another candidate remain after this one?
                    let mut j = i + 1;
                    let mut more = false;
                    while j < pred.clauses.len() {
                        if pred.tags[j].matches(arg0) {
                            more = true;
                            break;
                        }
                        j += 1;
                    }
                    if more {
                        cp.next = (i + 1) as u32;
                        self.cps.push(cp);
                        self.hb = cp.heap_len as usize;
                    } else {
                        self.arg_bank.truncate(s);
                        self.frame_bank.truncate(fs);
                        self.hb = self.cps.last().map_or(0, |c| c.heap_len as usize);
                    }
                    self.pc = clause;
                    return Ok(());
                },
            }
        }
        Err(MachineError::NoChoicePoint)
    }

    fn builtin(&mut self, b: Builtin) -> Result<(), MachineError> {
        match b {
            Builtin::Write => {
                let c = self.regs[0];
                let mut s = std::mem::take(&mut self.out);
                self.format_cell(c, &mut s);
                self.out = s;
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
                if op.holds(a as i32, b as i32) {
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
                    return Err(e);
                },
            }
        }
    }

    fn execute(&mut self, op: &Op) -> Result<(), MachineError> {
        match op {
            Op::Head { nvars, patterns } => {
                let nvars = *nvars;
                let base = self.heap.len();
                for i in 0..nvars as usize {
                    self.heap.push(Cell::r#ref(base + i));
                }
                self.var_base = base;
                self.cur_nvars = nvars as usize;
                for (i, p) in patterns.iter().enumerate() {
                    let c = self.regs[i];
                    if c == Cell::EMPTY {
                        let built = self.build(p);
                        self.regs[i] = built;
                    } else if !self.match_pattern(p, c) {
                        return Err(MachineError::UnificationFailed(String::new()));
                    }
                }
                Ok(())
            },
            Op::Call { target, args } => {
                if self.heap.len() >= self.gc_threshold {
                    self.gc();
                }
                for (i, a) in args.iter().enumerate() {
                    let c = self.build(a);
                    self.regs[i] = c;
                }
                match target {
                    Target::Builtin(b) => self.builtin(*b),
                    Target::Pred(id) => {
                        self.frames.push(Frame {
                            ret_pc: self.pc as u32,
                            var_base: self.var_base as u32,
                            nvars: self.cur_nvars as u32,
                        });
                        self.enter_pred(*id)
                    },
                }
            },
            Op::TailCall { target, args } => {
                if self.heap.len() >= self.gc_threshold {
                    self.gc();
                }
                for (i, a) in args.iter().enumerate() {
                    let c = self.build(a);
                    self.regs[i] = c;
                }
                match target {
                    Target::Builtin(b) => self.builtin(*b),
                    Target::Pred(id) => self.enter_pred(*id),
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
            Op::Is { target, expr } => {
                let v = self.eval(expr)?;
                let t = self.build(target);
                if self.unify(t, Cell::immediate(v)) {
                    Ok(())
                } else {
                    Err(MachineError::UnificationFailed(String::new()))
                }
            },
            Op::Assert { pred, addr, tag, width } => {
                let p = &mut self.preds[*pred as usize];
                p.clauses.push(*addr);
                p.tags.push(*tag);
                p.width = p.width.max(*width);
                Ok(())
            },
            Op::PutAtom { reg, atom } => {
                self.regs[*reg as usize] = Cell::atm(*atom);
                Ok(())
            },
            Op::PutVar { reg, off } => {
                self.regs[*reg as usize] = Cell::r#ref(self.var_base + *off as usize);
                Ok(())
            },
            Op::Proceed => {
                if let Some(f) = self.frames.pop() {
                    self.pc = f.ret_pc as usize;
                    self.var_base = f.var_base as usize;
                    self.cur_nvars = f.nvars as usize;
                }
                Ok(())
            },
            Op::Cut => {
                let level = self.frames.len() as u32;
                self.cps.retain(|cp| cp.call_level < level);
                self.hb = self.cps.last().map_or(0, |c| c.heap_len as usize);
                if self.cps.is_empty() {
                    self.trail.clear();
                    self.arg_bank.clear();
                    self.frame_bank.clear();
                }
                Ok(())
            },
            Op::Fail => Err(MachineError::UnificationFailed(String::new())),
            Op::Halt => {
                self.halted = true;
                Ok(())
            },
        }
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
