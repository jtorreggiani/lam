/// Assert lowering before running to avoid accidental loss of coverage.
pub fn lowered(code: &[lam::instruction::Instruction]) -> lam::machine::Program {
    let program = lam::machine::Program::load(code.to_vec());
    assert!(program.is_lowered(), "expected tagged lowering");
    program
}
