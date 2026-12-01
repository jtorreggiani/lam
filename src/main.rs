// src/main.rs
use mimalloc::MiMalloc;

/// Interpreters are allocation-heavy; mimalloc is markedly faster than the
/// system allocator on the small, short-lived allocations terms produce.
#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

use std::env;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::error::Error;

// Import the Prolog compiler.
use lam::prolog::compiler::compile_prolog_file;
// Import the LAM instruction parser.
use lam::machine::instruction_parser::parse_instructions;
// Import the LAM machines: the tagged-heap engine runs compiled Prolog,
// the legacy boxed-term machine runs hand-written .lam instruction files
// (and any program the heap engine cannot translate).
use lam::machine::core::Machine;
use lam::machine::heap::HeapMachine;

fn main() -> Result<(), Box<dyn Error>> {
    // Retrieve command-line arguments.
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: lamc <file> [--execute | -x]");
        std::process::exit(1);
    }
    let filename = &args[1];
    // Check for the optional execute flag.
    let execute_flag = args.iter().any(|arg| arg == "--execute" || arg == "-x");

    let path = Path::new(filename);
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("lam") => {
            // If a .lam file is provided, parse its instructions and run it.
            let content = fs::read_to_string(filename)
                .unwrap_or_else(|e| panic!("Failed to read file '{}': {}", filename, e));
            let instructions = parse_instructions(&content)?;
            println!("Executing LAM program from file '{}':", filename);
            let mut machine = Machine::new(10, instructions);
            machine.run().unwrap_or_else(|e| {
                if let lam::machine::error_handling::MachineError::Halt(status) = e {
                    std::process::exit((status & 255) as i32);
                }
                eprintln!("Machine execution error: {:?}", e);
                std::process::exit(1);
            });
            // The process is exiting: skip dropping the machine's (possibly
            // large) binding store and let the OS reclaim the memory.
            std::mem::forget(machine);
        },
        Some("pl") => {
            // For Prolog (.pl) files, compile them to LAM instructions.
            let (instructions, _pred_table) = compile_prolog_file(path)?;

            if execute_flag {
                // Prefer the tagged-heap engine; fall back to the legacy
                // machine if the program uses instructions it cannot run.
                let report_failure = |e: lam::machine::error_handling::MachineError| -> ! {
                    if let lam::machine::error_handling::MachineError::Halt(status) = e {
                        std::process::exit((status & 255) as i32);
                    }
                    if e.is_failure()
                        || matches!(e, lam::machine::error_handling::MachineError::NoChoicePoint)
                    {
                        // The goal failed (possibly after exhausting all
                        // choice points): report Prolog-style failure.
                        println!("false.");
                    } else {
                        eprintln!("Machine execution error: {:?}", e);
                    }
                    std::process::exit(1);
                };
                if let Some(mut machine) = HeapMachine::try_new(&instructions) {
                    if let Err(e) = machine.run() {
                        report_failure(e);
                    }
                    std::mem::forget(machine);
                } else {
                    let mut machine = Machine::new(10, instructions);
                    if let Err(e) = machine.run() {
                        report_failure(e);
                    }
                    // Exiting: let the OS reclaim memory instead of walking drops.
                    std::mem::forget(machine);
                }
            } else {
                // Otherwise, write the compiled instructions to a new file with .lam extension.
                let mut output = String::new();
                for instr in instructions.iter() {
                    output.push_str(&format!("{}\n", instr));
                }
                let output_path = path.with_extension("lam");
                let mut file = fs::File::create(&output_path)
                    .unwrap_or_else(|e| panic!("Failed to create output file '{:?}': {}", output_path, e));
                file.write_all(output.as_bytes())
                    .unwrap_or_else(|e| panic!("Failed to write output file '{:?}': {}", output_path, e));
                println!("Compiled code written to {:?}", output_path);
            }
        },
        _ => {
            eprintln!("Unsupported file extension. Please provide a .lam or .pl file.");
            std::process::exit(1);
        }
    }

    Ok(())
}
