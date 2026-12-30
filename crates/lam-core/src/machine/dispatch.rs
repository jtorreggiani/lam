// src/machine/dispatch.rs
//! Call dispatch and load-time compilation.
//!
//! Everything the machine computes ONCE (at load or on first use) so the
//! interpreter loop does less per step:
//!
//! - **First-argument clause indexing**: every clause gets a [`ClauseTag`]
//!   describing its head's first argument, stored in the predicate table
//!   ([`PredEntry`]). A call skips clauses whose tag cannot match, and a
//!   call with a single candidate creates no choice point at all.
//! - **Call-site caching**: `CallArgs`/`TailCallArgs` resolve their target
//!   (builtin fn pointer or clause list) once per site ([`CallSlot`]),
//!   invalidated by a generation counter bumped on assert/retract.
//! - **Compiled arithmetic**: `Compare`/`IsTerm` operand terms are compiled
//!   to [`CExpr`] at load time, so evaluation never matches functor strings
//!   or walks term structure it already understands.

use std::rc::Rc;
use crate::machine::numeric::{Number, apply_binary, apply_unary};
use crate::machine::arithmetic::{binary, checked_integer};

use crate::machine::core::{BuiltinPredicate, Vm};
use crate::machine::error_handling::MachineError;
use crate::machine::instruction::{CmpOp, Instruction};
use crate::machine::term::Term;
use crate::machine::host::Host;

/// A compiled arithmetic expression: `Compare`/`IsTerm` operands are
/// translated into this form at load time so evaluation performs no functor
/// string matching and no term-tree walking.
#[derive(Debug, Clone)]
pub(crate) enum CExpr {
    Const(i64),
    /// Clause-relative variable offset.
    Var(usize),
    Add(Box<CExpr>, Box<CExpr>),
    Sub(Box<CExpr>, Box<CExpr>),
    Mul(Box<CExpr>, Box<CExpr>),
    Div(Box<CExpr>, Box<CExpr>),
    Mod(Box<CExpr>, Box<CExpr>),
    Neg(Box<CExpr>),
    /// Shape not recognized at load time: evaluate the original term.
    Opaque(Term),
}

/// Per-pc compiled arithmetic for Compare / IsTerm instructions.
#[derive(Debug, Clone)]
pub(crate) enum ArithSlot {
    Cmp(CExpr, CExpr),
    Is(CExpr),
}

pub(crate) fn compile_cexpr(term: &Term) -> CExpr {
    match term {
        Term::Const(n) => CExpr::Const(*n),
        Term::Var(off) => CExpr::Var(*off),
        Term::Compound(op, args) if args.len() == 2 => {
            let a = Box::new(compile_cexpr(&args[0]));
            let b = Box::new(compile_cexpr(&args[1]));
            match &**op {
                "+" => CExpr::Add(a, b),
                "-" => CExpr::Sub(a, b),
                "*" => CExpr::Mul(a, b),
                "/" => CExpr::Div(a, b),
                "mod" => CExpr::Mod(a, b),
                _ => CExpr::Opaque(term.clone()),
            }
        },
        Term::Compound(op, args) if args.len() == 1 && &**op == "-" => {
            CExpr::Neg(Box::new(compile_cexpr(&args[0])))
        },
        _ => CExpr::Opaque(term.clone()),
    }
}



/// Resolved destination of a call instruction.
pub(crate) enum CallTarget<H: Host> {
    Builtin(BuiltinPredicate<H>),
    Pred(Rc<Vec<usize>>, Rc<Vec<ClauseTag>>, usize),
    Err(MachineError),
}

/// Cached call resolution for one call site, valid while `call_gen` matches.
#[derive(Debug)]
pub(crate) struct CallSlot<H: Host> {
    pub gen: u64,
    pub builtin: Option<BuiltinPredicate<H>>,
    pub clauses: Rc<Vec<usize>>,
    pub tags: Rc<Vec<ClauseTag>>,
    pub width: usize,
}

/// A predicate's clauses plus their first-argument index tags.
#[derive(Debug, Clone)]
pub struct PredEntry {
    /// Clause addresses in source order (shared with choice points).
    pub clauses: Rc<Vec<usize>>,
    /// First-argument tag per clause, aligned with `clauses`.
    pub tags: Rc<Vec<ClauseTag>>,
    /// Number of argument registers a retry needs restored: the maximum
    /// head arity across clauses (usize::MAX when a clause's head form is
    /// not a fused ClauseHead, i.e. unknown).
    pub width: usize,
}

/// Shape of a clause head's first argument, used for first-argument
/// indexing: a call whose first argument cannot match a clause's tag skips
/// that clause without attempting head unification. `Any` matches everything
/// (variable heads, zero-arity predicates, unrecognized layouts).
#[derive(Debug, Clone, PartialEq)]
pub enum ClauseTag {
    Any,
    Str(Rc<str>),
    Const(i64),
    Struct(Rc<str>, usize),
}

impl ClauseTag {
    /// Whether a clause with this tag can match the given (resolved) first
    /// call argument. `None` means the argument is unbound or absent.
    #[inline]
    pub fn matches(&self, arg: Option<&Term>) -> bool {
        match (self, arg) {
            (ClauseTag::Any, _) => true,
            (_, None) => true,
            (_, Some(Term::Var(_))) => true,
            (ClauseTag::Str(s), Some(Term::Str(t))) => s == t,
            (ClauseTag::Const(n), Some(Term::Const(m))) => n == m,
            (ClauseTag::Struct(f, a), Some(Term::Compound(g, args))) => f == g && *a == args.len(),
            _ => false,
        }
    }
}


impl<H: Host> Vm<H> {
    /// Registers a clause for a given predicate.
    pub fn register_predicate(&mut self, name: String, address: usize) {
        self.storage.call_gen += 1;
        let tag = self.head_tag(address);
        let width = self.head_width(address);
        let entry = self.predicate_table.entry(name).or_insert_with(|| PredEntry {
            clauses: Rc::new(Vec::new()),
            tags: Rc::new(Vec::new()),
            width: 0,
        });
        Rc::make_mut(&mut entry.clauses).push(address);
        Rc::make_mut(&mut entry.tags).push(tag);
        entry.width = entry.width.max(width);
    }

    /// How many argument registers the clause at `addr` consumes, if its
    /// head is a fused ClauseHead (unknown head forms restore everything).
    fn head_width(&self, addr: usize) -> usize {
        match self.code.get(addr) {
            Some(Instruction::ClauseHead { patterns, .. }) => patterns.len(),
            _ => usize::MAX,
        }
    }

    /// Immutable call-cache lookup; returns the resolved target on a hit.
    #[inline]
    pub(crate) fn lookup_call_cache(&self, pc: usize) -> Option<CallTarget<H>> {
        if let Some(Some(slot)) = self.storage.call_cache.get(pc) {
            if slot.gen == self.storage.call_gen {
                if let Some(b) = slot.builtin {
                    return Some(CallTarget::Builtin(b));
                }
                return Some(CallTarget::Pred(Rc::clone(&slot.clauses), Rc::clone(&slot.tags), slot.width));
            }
        }
        None
    }

    /// Cache-miss path: resolves and fills the call site's slot.
    pub(crate) fn resolve_call_fill(&mut self, pc: usize, predicate: &str) -> CallTarget<H> {
        let target = self.resolve_call_target(predicate);
        if let Some(site) = self.storage.call_cache.get_mut(pc) {
            let resolved = match &target {
                CallTarget::Builtin(b) => CallSlot {
                    gen: self.storage.call_gen,
                    builtin: Some(*b),
                    clauses: Rc::new(Vec::new()),
                    tags: Rc::new(Vec::new()),
                    width: 0,
                },
                CallTarget::Pred(clauses, tags, width) => CallSlot {
                    gen: self.storage.call_gen,
                    builtin: None,
                    clauses: Rc::clone(clauses),
                    tags: Rc::clone(tags),
                    width: *width,
                },
                CallTarget::Err(_) => return target,
            };
            match site {
                Some(slot) => **slot = resolved,
                None => *site = Some(Box::new(resolved)),
            }
        }
        target
    }

    /// Resolves a predicate name to its call target (builtin, user
    /// predicate, or error) without mutating anything.
    #[inline]
    pub(crate) fn resolve_call_target(&self, predicate: &str) -> CallTarget<H> {
        if let Some(&builtin) = self.storage.builtins.get(predicate) {
            return CallTarget::Builtin(builtin);
        }
        match self.predicate_table.get(predicate) {
            Some(entry) if !entry.clauses.is_empty() => {
                CallTarget::Pred(Rc::clone(&entry.clauses), Rc::clone(&entry.tags), entry.width)
            },
            Some(_) => CallTarget::Err(MachineError::PredicateClauseNotFound(predicate.to_string())),
            None => CallTarget::Err(MachineError::PredicateNotFound(predicate.to_string())),
        }
    }

    /// Derives the first-argument tag of the clause starting at `addr` by
    /// peeking at its head code.
    pub(crate) fn head_tag(&self, addr: usize) -> ClauseTag {
        let mut i = addr;
        if let Some(Instruction::EnterClause { .. }) = self.code.get(i) {
            i += 1;
        }
        match self.code.get(i) {
            Some(Instruction::ClauseHead { patterns, .. }) => match patterns.first() {
                Some(Term::Compound(f, args)) => ClauseTag::Struct(f.clone(), args.len()),
                Some(Term::Str(s)) => ClauseTag::Str(s.clone()),
                Some(Term::Const(n)) => ClauseTag::Const(*n),
                _ => ClauseTag::Any,
            },
            Some(Instruction::GetStr { register: 0, value }) => ClauseTag::Str(Rc::from(value.as_str())),
            Some(Instruction::GetConst { register: 0, value }) => ClauseTag::Const(*value),
            Some(Instruction::GetTerm { register: 0, term }) => match term {
                Term::Compound(f, args) => ClauseTag::Struct(f.clone(), args.len()),
                Term::Str(s) => ClauseTag::Str(s.clone()),
                Term::Const(n) => ClauseTag::Const(*n),
                _ => ClauseTag::Any,
            },
            _ => ClauseTag::Any,
        }
    }


    /// Evaluates a compiled arithmetic expression.
    pub(crate) fn eval_cexpr(&self, e: &CExpr, fallback: &Term) -> Result<Number, MachineError> {
        match e {
            CExpr::Const(n) => checked_integer(*n).map(Number::Integer),
            CExpr::Var(off) => {
                let id = self.var_base + off;
                match self.uf.binding(id) {
                    Some(bound) => {
                        let resolved = self.uf.resolve_ref(bound);
                        match resolved {
                            Term::Const(n) => checked_integer(*n).map(Number::Integer),
                            other => self.eval_arith_based(other, false),
                        }
                    },
                    None => Err(MachineError::instantiation()),
                }
            },
            CExpr::Add(a, b) => apply_binary("+", self.eval_cexpr(a, fallback)?, self.eval_cexpr(b, fallback)?),
            CExpr::Sub(a, b) => apply_binary("-", self.eval_cexpr(a, fallback)?, self.eval_cexpr(b, fallback)?),
            CExpr::Mul(a, b) => apply_binary("*", self.eval_cexpr(a, fallback)?, self.eval_cexpr(b, fallback)?),
            CExpr::Div(a, b) => apply_binary("/", self.eval_cexpr(a, fallback)?, self.eval_cexpr(b, fallback)?),
            CExpr::Mod(a, b) => apply_binary("mod", self.eval_cexpr(a, fallback)?, self.eval_cexpr(b, fallback)?),
            CExpr::Neg(a) => apply_unary("-", self.eval_cexpr(a, fallback)?),
            CExpr::Opaque(term) => self.eval_arith_based(term, true),
        }
    }

    /// Evaluates an arithmetic term whose variables are clause-relative
    /// offsets (as embedded in Compare/IsTerm instructions). `offsets` is
    /// true while walking instruction terms; once evaluation descends into a
    /// binding, variable ids are absolute runtime ids.
    pub(crate) fn eval_arith_based(&self, term: &Term, offsets: bool) -> Result<Number, MachineError> {
        match term {
            Term::Const(n) => checked_integer(*n).map(Number::Integer),
            Term::Float(n) => Ok(Number::Float(*n)),
            Term::Str(s) if &**s == "pi" => Number::float(std::f64::consts::PI),
            Term::Var(v) => {
                let id = if offsets { self.var_base + v } else { *v };
                match self.uf.binding(id) {
                    Some(bound) => {
                        let resolved = self.uf.resolve_ref(bound);
                        self.eval_arith_based(resolved, false)
                    },
                    None => Err(MachineError::instantiation()),
                }
            },
            Term::Compound(op, args) if args.len() == 2 => {
                if !super::numeric::binary_supported(op) { return Err(MachineError::evaluable(op,2)); }
                let a = self.eval_arith_based(&args[0], offsets)?;
                let b = self.eval_arith_based(&args[1], offsets)?;
                apply_binary(op, a, b)
            },
            Term::Compound(op, args) if args.len() == 1 => {
                if !super::numeric::unary_supported(op) { return Err(MachineError::evaluable(op,1)); }
                apply_unary(op, self.eval_arith_based(&args[0], offsets)?)
            },
            Term::Str(name) => Err(MachineError::evaluable(name,0)),
            Term::Compound(name,args) => Err(MachineError::evaluable(name,args.len())),
            other => Err(MachineError::type_error("evaluable",other.clone())),
        }
    }

    /// Evaluates an arithmetic expression over the registers, resolving
    /// bound variables through the union–find.
    pub(crate) fn eval_register_expr(&self, expr: &crate::machine::arithmetic::Expression) -> Result<i64, MachineError> {
        use crate::machine::arithmetic::Expression;
        match expr {
            Expression::Const(n) => checked_integer(*n),
            Expression::Var(idx) => {
                let term = self.registers.get(*idx)
                    .and_then(|opt| opt.as_ref())
                    .ok_or(MachineError::UninitializedRegister(*idx))?;
                match self.uf.resolve_ref(term) {
                    Term::Const(v) => checked_integer(*v),
                    _ => Err(MachineError::UninitializedRegister(*idx)),
                }
            },
            Expression::Add(a, b) => binary("+", self.eval_register_expr(a)?, self.eval_register_expr(b)?),
            Expression::Sub(a, b) => binary("-", self.eval_register_expr(a)?, self.eval_register_expr(b)?),
            Expression::Mul(a, b) => binary("*", self.eval_register_expr(a)?, self.eval_register_expr(b)?),
            Expression::Div(a, b) => binary("/", self.eval_register_expr(a)?, self.eval_register_expr(b)?),
        }
    }

    /// Evaluates a ground typed arithmetic term to an integer or float. Variables in `term` are
    /// absolute runtime ids (e.g. terms read from registers).
    pub fn eval_arith_term(&mut self, term: &Term) -> Result<Number, MachineError> {
        self.eval_arith_based(term, false)
    }

    /// Executes a Compare instruction: zero-allocation arithmetic comparison.
    pub fn execute_compare(&mut self, op: CmpOp, lhs: &Term, rhs: &Term) -> Result<(), MachineError> {
        let a = self.eval_arith_based(lhs, true)?;
        let b = self.eval_arith_based(rhs, true)?;
        if op.holds(a, b) {
            Ok(())
        } else {
            Err(MachineError::ComparisonFailed(String::new()))
        }
    }

    /// Executes an IsTerm instruction: evaluates `expr` and unifies `target`
    /// with the resulting constant.
    pub fn execute_is_term(&mut self, target: &Term, expr: &Term) -> Result<(), MachineError> {
        let value = self.eval_arith_based(expr, true)?;
        // The common target is a clause variable: bind it directly.
        if let Term::Var(off) = target {
            let id = self.var_base + off;
            match self.uf.binding(id) {
                None => return self.uf.bind_owned(id, value.term()),
                Some(bound) => {
                    let bound = bound.clone();
                    return self.unify(&bound, &value.term());
                },
            }
        }
        let renamed = self.rename_term(target);
        self.unify(&renamed, &value.term())
    }

}
