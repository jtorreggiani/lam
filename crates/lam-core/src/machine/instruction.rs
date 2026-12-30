// src/machine/instruction.rs
//! Definitions of LAM instructions.
//!
//! The instruction set has two tiers:
//!
//! - **Fused tier** (what the Prolog compiler emits; the hot path):
//!   `ClauseHead`, `CallArgs`, `TailCallArgs`, `Compare`, `IsTerm`, plus
//!   `Proceed`, `Cut`, `Fail`, `Call` (builtins/0-arity), `PutStr`/`PutVar`
//!   (query binding output) and `AssertClause` (the self-registering
//!   preamble).
//! - **Legacy tier** (hand-written `.lam` programs, tests, and the public
//!   API): the fine-grained PUT/GET family, `EnterClause`, `Choice`,
//!   environments (`Allocate`/`SetLocal`/...), the `IndexedCall` family and
//!   `TailCall`. Semantically equivalent, just more dispatches per goal.
//!
//! Every instruction's `Display` form round-trips through
//! `instruction_parser::parse_instructions` (see the round-trip test).
use std::fmt;
use crate::strings::quote;

use std::rc::Rc;

use crate::machine::term::Term;
use crate::machine::host::Host;
use crate::machine::arithmetic::Expression;
use crate::machine::error_handling::MachineError;
use crate::machine::core::Vm;

/// Arithmetic comparison operators for the Compare instruction.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum CmpOp {
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
}

impl CmpOp {
    pub fn symbol(&self) -> &'static str {
        match self {
            CmpOp::Lt => "<",
            CmpOp::Gt => ">",
            CmpOp::Le => "=<",
            CmpOp::Ge => ">=",
            CmpOp::Eq => "=:=",
            CmpOp::Ne => "=\\=",
        }
    }

    pub fn from_symbol(s: &str) -> Option<CmpOp> {
        match s {
            "<" => Some(CmpOp::Lt),
            ">" => Some(CmpOp::Gt),
            "=<" => Some(CmpOp::Le),
            ">=" => Some(CmpOp::Ge),
            "=:=" => Some(CmpOp::Eq),
            "=\\=" => Some(CmpOp::Ne),
            _ => None,
        }
    }

    #[inline]
    pub fn holds<T: PartialOrd>(&self, a: T, b: T) -> bool {
        match self {
            CmpOp::Lt => a < b,
            CmpOp::Gt => a > b,
            CmpOp::Le => a <= b,
            CmpOp::Ge => a >= b,
            CmpOp::Eq => a == b,
            CmpOp::Ne => a != b,
        }
    }
}

#[derive(Debug, PartialEq, Clone)]
pub enum Instruction {
    PutConst { register: usize, value: i64 },
    PutVar { register: usize, var_id: usize, name: String },
    GetConst { register: usize, value: i64 },
    GetVar { register: usize, var_id: usize, name: String },
    Call { predicate: String },
    Proceed,
    Choice { alternative: usize },
    /// Offsets are measured from the next instruction (relocation independent).
    JumpRelative { offset: isize },
    ChoiceRelative { offset: isize },
    /// Save/prune a choice-stack boundary in a clause-relative private variable.
    SaveChoice { var_id: usize },
    CutTo { var_id: usize },
    Allocate { n: usize },
    Deallocate,
    ArithmeticIs { target: usize, expression: Expression },
    SetLocal { index: usize, value: Term },
    GetLocal { index: usize, register: usize },
    Fail,
    GetStructure { register: usize, functor: String, arity: usize },
    IndexedCall { predicate: String, index_register: usize },
    MultiIndexedCall { predicate: String, index_registers: Vec<usize> },
    TailCall { predicate: String },
    ClauseInfo { address: usize, head: Term, body: Term },
    AssertClause { predicate: String, address: usize },
    RetractClause { predicate: String, address: usize },
    Cut,
    BuildCompound { target: usize, functor: String, arg_registers: Vec<usize> },
    PutStr { register: usize, value: String },
    GetStr { register: usize, value: String },
    /// New: Move instruction copies the content from register `src` into register `dst`.
    Move { src: usize, dst: usize },
    /// Begins a clause activation: allocates `nvars` fresh variables and makes
    /// the clause's variable offsets resolve against the new base.
    EnterClause { nvars: usize },
    /// Places a literal term (with clause-relative variable offsets) into a register.
    PutTerm { register: usize, term: Term },
    /// Unifies a register with a literal term (with clause-relative variable offsets).
    GetTerm { register: usize, term: Term },
    /// Arithmetic comparison over two term expressions (clause-relative
    /// variable offsets); fails (backtracks) when the relation does not hold.
    Compare { op: CmpOp, lhs: Term, rhs: Term },
    /// `is/2`: evaluates `expr` and unifies `target` with the result.
    IsTerm { target: Term, expr: Term },
    /// Fused clause head: EnterClause { nvars } followed by one head-argument
    /// pattern per argument register (variables are clause-relative offsets).
    /// The pattern list is Rc-shared so execution borrows it with one bump.
    ClauseHead { nvars: usize, patterns: Rc<[Term]> },
    /// Prolog closure followed by zero to seven additional arguments.
    MetaCall { args: Rc<[Term]> },
    /// Fused call: places arguments into registers, then calls the predicate.
    CallArgs { predicate: String, args: Rc<[Term]> },
    /// Fused tail call (last-call optimization): materializes the arguments,
    /// ends the current clause activation, and jumps without pushing a
    /// control frame — deep recursion runs in constant control-stack space.
    TailCallArgs { predicate: String, args: Rc<[Term]> },
    Halt,
}

impl Instruction {
    /// Executes this instruction on the provided machine.
    pub fn execute<H: Host>(&self, machine: &mut Vm<H>) -> Result<(), MachineError> {
        match self {
            Instruction::PutConst { register, value } => machine.execute_put_const(*register, *value),
            Instruction::PutVar { register, var_id, name } => machine.execute_put_var(*register, *var_id, name.clone()),
            Instruction::GetConst { register, value } => machine.execute_get_const(*register, *value),
            Instruction::GetVar { register, var_id, name } => machine.execute_get_var(*register, *var_id, name.clone()),
            Instruction::Call { predicate } => machine.execute_call(predicate.clone()),
            Instruction::Proceed => machine.execute_proceed(),
            Instruction::Choice { alternative } => machine.execute_choice(*alternative),
            Instruction::JumpRelative { offset } => machine.execute_jump_relative(*offset),
            Instruction::ChoiceRelative { offset } => machine.execute_choice_relative(*offset),
            Instruction::SaveChoice { var_id } => machine.execute_save_choice(*var_id),
            Instruction::CutTo { var_id } => machine.execute_cut_to(*var_id),
            Instruction::Allocate { n } => machine.execute_allocate(*n),
            Instruction::Deallocate => machine.execute_deallocate(),
            Instruction::ArithmeticIs { target, expression } => machine.execute_arithmetic_is(*target, expression.clone()),
            Instruction::SetLocal { index, value } => machine.execute_set_local(*index, value.clone()),
            Instruction::GetLocal { index, register } => machine.execute_get_local(*index, *register),
            Instruction::Fail => machine.execute_fail(),
            Instruction::GetStructure { register, functor, arity } => machine.execute_get_structure(*register, functor.clone(), *arity),
            Instruction::IndexedCall { predicate, index_register } => machine.execute_indexed_call(predicate.clone(), *index_register),
            Instruction::MultiIndexedCall { predicate, index_registers } => machine.execute_multi_indexed_call(predicate.clone(), index_registers.clone()),
            Instruction::TailCall { predicate } => machine.execute_tail_call(predicate.clone()),
            Instruction::ClauseInfo { address, head, body } => { machine.host.clause(*address, head.clone(), body.clone()); Ok(()) },
            Instruction::AssertClause { predicate, address } => machine.execute_assert_clause(predicate.clone(), *address),
            Instruction::RetractClause { predicate, address } => machine.execute_retract_clause(predicate.clone(), *address),
            Instruction::Cut => machine.execute_cut(),
            Instruction::BuildCompound { target, functor, arg_registers } => machine.execute_build_compound(*target, functor.clone(), arg_registers.clone()),
            Instruction::PutStr { register, value } => machine.execute_put_str(*register, value.clone()),
            Instruction::GetStr { register, value } => machine.execute_get_str(*register, value.clone()),
            Instruction::Move { src, dst } => machine.execute_move(*src, *dst),
            Instruction::EnterClause { nvars } => machine.execute_enter_clause(*nvars),
            Instruction::PutTerm { register, term } => machine.execute_put_term(*register, term.clone()),
            Instruction::GetTerm { register, term } => machine.execute_get_term(*register, term.clone()),
            Instruction::Compare { op, lhs, rhs } => machine.execute_compare(*op, lhs, rhs),
            Instruction::IsTerm { target, expr } => machine.execute_is_term(target, expr),
            Instruction::ClauseHead { nvars, patterns } => machine.execute_clause_head(*nvars, patterns),
            Instruction::MetaCall { args } => H::meta_call(machine, args),
            Instruction::CallArgs { predicate, args } => machine.execute_call_args(predicate, args),
            Instruction::TailCallArgs { predicate, args } => machine.execute_tail_call_args(predicate, args),
            Instruction::Halt => Ok(()),
        }
    }
}

/// Renders a term in the textual term syntax accepted by the instruction
/// parser (used by PUT_TERM / GET_TERM): integers, `"strings"`, `V<n>` for
/// variables (clause-relative offsets), and `functor(arg, ...)` compounds.
pub fn fmt_term_syntax(term: &Term) -> String {
    match term {
        Term::Const(n) => format!("{}", n),
        Term::Float(n) => format!("{}", n),
        Term::Str(s) => quote(s, '"'),
        Term::Var(id) => format!("V{}", id),
        Term::Compound(f, args) => {
            let rendered: Vec<String> = args.iter().map(fmt_term_syntax).collect();
            // Quote the functor so symbolic functors like '.' survive parsing.
            format!("{}({})", quote(f, '"'), rendered.join(", "))
        },
        other => format!("{:?}", other),
    }
}

/// Renders a term in the literal syntax accepted by the instruction parser's
/// `parse_term_literal` (SET_LOCAL): integers, quoted strings, and `R<n>` for
/// variables. Other term types have no textual form and fall back to Debug.
fn display_term_literal(term: &Term) -> String {
    match term {
        Term::Const(n) => format!("{}", n),
        Term::Float(n) => format!("{}", n),
        Term::Str(s) => quote(s, '"'),
        Term::Var(id) => format!("R{}", id),
        other => format!("{:?}", other),
    }
}

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Instruction::PutConst { register, value } =>
                write!(f, "PUT_CONST R{}, {}", register, value),
            Instruction::PutVar { register, var_id, name } =>
                write!(f, "PUT_VAR   R{}, {}, {}", register, var_id, quote(name, '"')),
            Instruction::GetConst { register, value } =>
                write!(f, "GET_CONST R{}, {}", register, value),
            Instruction::GetVar { register, var_id, name } =>
                write!(f, "GET_VAR   R{}, {}, {}", register, var_id, quote(name, '"')),
            Instruction::Call { predicate } =>
                write!(f, "CALL      {}", quote(predicate, '"')),
            Instruction::Proceed =>
                write!(f, "PROCEED"),
            Instruction::Choice { alternative } =>
                write!(f, "CHOICE    {}", alternative),
            Instruction::JumpRelative { offset } => write!(f, "JUMP_REL {}", offset),
            Instruction::ChoiceRelative { offset } => write!(f, "CHOICE_REL {}", offset),
            Instruction::SaveChoice { var_id } => write!(f, "SAVE_CHOICE {}", var_id),
            Instruction::CutTo { var_id } => write!(f, "CUT_TO {}", var_id),
            Instruction::Allocate { n } =>
                write!(f, "ALLOCATE  {}", n),
            Instruction::Deallocate =>
                write!(f, "DEALLOCATE"),
            Instruction::ArithmeticIs { target, expression } =>
                write!(f, "ARITHMETIC_IS R{}, {}", target, expression),
            Instruction::SetLocal { index, value } =>
                write!(f, "SET_LOCAL {}, {}", index, display_term_literal(value)),
            Instruction::GetLocal { index, register } =>
                write!(f, "GET_LOCAL {}, R{}", index, register),
            Instruction::Fail =>
                write!(f, "FAIL"),
            Instruction::GetStructure { register, functor, arity } =>
                write!(f, "GET_STRUCTURE R{}, {}, {}", register, quote(functor, '"'), arity),
            Instruction::IndexedCall { predicate, index_register } =>
                write!(f, "INDEXED_CALL {}, R{}", quote(predicate, '"'), index_register),
            Instruction::MultiIndexedCall { predicate, index_registers } => {
                write!(f, "MULTI_INDEXED_CALL {}", quote(predicate, '"'))?;
                for reg in index_registers {
                    write!(f, ", R{}", reg)?;
                }
                Ok(())
            },
            Instruction::TailCall { predicate } =>
                write!(f, "TAIL_CALL {}", quote(predicate, '"')),
            Instruction::ClauseInfo { address, head, body } => write!(f,"CLAUSE_INFO {}, {}, {}",address,fmt_term_syntax(head),fmt_term_syntax(body)),
            Instruction::AssertClause { predicate, address } =>
                write!(f, "ASSERT_CLAUSE {}, {}", quote(predicate, '"'), address),
            Instruction::RetractClause { predicate, address } =>
                write!(f, "RETRACT_CLAUSE {}, {}", quote(predicate, '"'), address),
            Instruction::Cut =>
                write!(f, "CUT"),
            Instruction::BuildCompound { target, functor, arg_registers } => {
                write!(f, "BUILD_COMPOUND R{}, {}", target, quote(functor, '"'))?;
                for reg in arg_registers {
                    write!(f, ", R{}", reg)?;
                }
                Ok(())
            },
            Instruction::PutStr { register, value } =>
                write!(f, "PUT_STR   R{}, {}", register, quote(value, '"')),
            Instruction::GetStr { register, value } =>
                write!(f, "GET_STR   R{}, {}", register, quote(value, '"')),
            Instruction::Move { src, dst } =>
                write!(f, "MOVE      R{}, R{}", src, dst),
            Instruction::EnterClause { nvars } =>
                write!(f, "ENTER_CLAUSE {}", nvars),
            Instruction::PutTerm { register, term } =>
                write!(f, "PUT_TERM  R{}, {}", register, fmt_term_syntax(term)),
            Instruction::GetTerm { register, term } =>
                write!(f, "GET_TERM  R{}, {}", register, fmt_term_syntax(term)),
            Instruction::Compare { op, lhs, rhs } =>
                write!(f, "COMPARE   {}, {}, {}", quote(op.symbol(), '"'), fmt_term_syntax(lhs), fmt_term_syntax(rhs)),
            Instruction::IsTerm { target, expr } =>
                write!(f, "IS_TERM   {}, {}", fmt_term_syntax(target), fmt_term_syntax(expr)),
            Instruction::ClauseHead { nvars, patterns } => {
                write!(f, "CLAUSE_HEAD {}", nvars)?;
                for p in patterns.iter() {
                    write!(f, ", {}", fmt_term_syntax(p))?;
                }
                Ok(())
            },
            Instruction::MetaCall { args } => {
                write!(f, "META_CALL {}", args.len())?;
                for arg in args.iter() {
                    write!(f, ", {}", fmt_term_syntax(arg))?;
                }
                Ok(())
            },
            Instruction::CallArgs { predicate, args } => {
                write!(f, "CALL_ARGS {}", quote(predicate, '"'))?;
                for a in args.iter() {
                    write!(f, ", {}", fmt_term_syntax(a))?;
                }
                Ok(())
            },
            Instruction::TailCallArgs { predicate, args } => {
                write!(f, "TAIL_CALL_ARGS {}", quote(predicate, '"'))?;
                for a in args.iter() {
                    write!(f, ", {}", fmt_term_syntax(a))?;
                }
                Ok(())
            },
            Instruction::Halt =>
                write!(f, "HALT"),
        }
    }
}
