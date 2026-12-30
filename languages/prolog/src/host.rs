//! Prolog services installed on the LAM. A synchronous answer collector borrows
//! the host, so input consumption and database changes survive backtracking.
use super::{config, operators::Operators, streams::Streams};
use crate::database::DatabaseExt;
use crate::machine::{error_handling::MachineError, host::Host, term::Term};
use crate::runtime::RuntimeExt;
use crate::streams::StreamsExt;
use crate::term_io::TermIoExt;
use crate::Machine;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
};

#[derive(Debug, Clone)]
pub struct Prolog {
    pub(crate) streams: Rc<RefCell<Streams>>,
    pub(crate) char_conversion: BTreeMap<char, char>,
    pub(crate) debug: bool,
    pub(crate) flags: BTreeMap<String, Term>,
    pub(crate) operators: Operators,
    pub(crate) clause_sources: HashMap<usize, (Term, Term)>,
    pub(crate) dynamic_predicates: HashSet<String>,
    pub(crate) meta_templates: HashMap<String, usize>,
}

impl Default for Prolog {
    fn default() -> Self {
        Self {
            flags: config::defaults(),
            debug: false,
            streams: Default::default(),
            operators: Default::default(),
            char_conversion: Default::default(),
            clause_sources: Default::default(),
            dynamic_predicates: Default::default(),
            meta_templates: Default::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Retry {
    Database(Rc<super::database::DatabaseRetry>),
    Cleanup(Term),
}

impl Host for Prolog {
    const ALLOW_LOWERING: bool = true;
    type Retry = Retry;
    fn render(&self, term: &Term) -> Result<String, MachineError> {
        super::term_io::write_heap_term(term, &self.operators)
    }
    fn output_error(formal: Term) -> MachineError {
        super::library::error(formal)
    }
    fn trace(&self) -> bool {
        self.debug
    }
    fn normalize(&self, error: MachineError) -> MachineError {
        self.normalize_prolog_error(error)
    }
    fn clause(&mut self, address: usize, head: Term, body: Term) {
        self.clause_sources.insert(address, (head, body));
    }
    fn meta_call(vm: &mut Machine, args: &[Term]) -> Result<(), MachineError> {
        vm.execute_meta_call(args)
    }
    fn recover(vm: &mut Machine, ball: Term) -> Result<(), MachineError> {
        vm.handle_exception(ball)
    }
    fn retry(
        vm: &mut Machine,
        query: Rc<Self::Retry>,
        clauses: Rc<Vec<usize>>,
        start: usize,
    ) -> Result<(), MachineError> {
        match query.as_ref() {
            Retry::Database(query) => vm.scan_clauses(query.clone(), clauses, start),
            Retry::Cleanup(goal) => {
                super::cleanup::finalize(vm, goal)?;
                Err(MachineError::UnificationFailed(String::new()))
            }
        }
    }
    fn returned(vm: &mut Machine) -> Result<(), MachineError> {
        super::cleanup::returned(vm)
    }
    fn discard(vm: &mut Machine, depth: usize, unwind: bool) -> Result<(), MachineError> {
        super::cleanup::discard(vm, depth, unwind)
    }
    fn write(vm: &mut Machine, term: Term) -> Result<(), MachineError> {
        vm.term_io_library("write", &[term])
    }
    fn newline(vm: &mut Machine) -> Result<(), MachineError> {
        vm.write_current_text("\n")
    }
}
