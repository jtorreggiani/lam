use lam_core::machine::{
    core::Vm, error_handling::MachineError, instruction::Instruction,
    instruction_parser::parse_instructions, term::Term, Program,
};

#[test]
fn empty_index_keys_are_invalid_in_both_input_forms() {
    assert!(parse_instructions("MULTI_INDEXED_CALL \"p\"").is_err());
    let mut program = Program::<()>::load(vec![Instruction::MultiIndexedCall {
        predicate: "p".into(),
        index_registers: vec![],
    }]);
    assert!(matches!(
        program.run(),
        Err(MachineError::InvalidControlState(_))
    ));

    let mut vm = Vm::<()>::new(1, vec![]);
    vm.register_indexed_clause("p".into(), vec![Term::Const(1)], 4);
    assert!(matches!(
        vm.execute_multi_indexed_call("p".into(), vec![]),
        Err(MachineError::InvalidControlState(_))
    ));
    assert!(vm.choice_stack.is_empty());
}

#[test]
fn indexed_retries_snapshot_duplicates_in_register_order() {
    for registers in [vec![1], vec![1, 0, 1]] {
        let mut vm = Vm::<()>::new(2, vec![]);
        vm.registers[0] = Some(Term::Const(2));
        vm.registers[1] = Some(Term::Const(7));
        let key: Vec<_> = registers
            .iter()
            .map(|&i: &usize| vm.registers[i].clone().unwrap())
            .collect();
        for address in [5, 5, 3] {
            vm.register_indexed_clause("edge".into(), key.clone(), address);
        }
        if registers.len() == 1 {
            vm.execute_indexed_call("edge".into(), 1).unwrap();
        } else {
            vm.execute_multi_indexed_call("edge".into(), registers)
                .unwrap();
        }
        vm.register_indexed_clause("edge".into(), key, 9);
        assert_eq!(vm.pc, 5);
        vm.execute_fail().unwrap();
        assert_eq!(vm.pc, 5);
        vm.execute_fail().unwrap();
        assert_eq!(vm.pc, 3);
        assert!(vm.choice_stack.is_empty());
    }
}
