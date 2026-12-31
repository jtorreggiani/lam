use lam::machine::{error_handling::MachineError, instruction_parser::parse_instructions, Program};
#[cfg(feature = "prolog")]
use lam::prolog::compiler::compile_prolog_file;
use mimalloc::MiMalloc;
use std::{env, error::Error, fs, path::Path, process};

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let filename = args
        .next()
        .ok_or("Usage: lamc <file> [--check | --execute | -x]")?;
    let path = Path::new(&filename);
    let option = args.next();
    if args.next().is_some()
        || !matches!(
            option.as_deref(),
            None | Some("-x" | "--execute" | "--check")
        )
    {
        return Err("Usage: lamc <file> [--check | --execute | -x]".into());
    }

    let prolog = path.extension().and_then(|ext| ext.to_str()) == Some("pl");
    let mut program = match path.extension().and_then(|ext| ext.to_str()) {
        #[cfg(feature = "datalog")]
        Some("dl") => {
            let mut database = lam::datalog::Database::parse(&fs::read_to_string(path)?)?;
            if option.as_deref() != Some("--check") {
                for result in database.evaluate()? {
                    for line in result {
                        println!("{line}");
                    }
                }
            }
            return Ok(());
        }
        #[cfg(not(feature = "datalog"))]
        Some("dl") => return Err("Datalog source requires the datalog feature".into()),
        Some("lam") => {
            if option.as_deref() == Some("--check") {
                return Err("--check requires a source file".into());
            }
            let instructions = parse_instructions(&fs::read_to_string(path)?)?;
            println!("Executing LAM program from file '{filename}':");
            Program::load(instructions)
        }
        #[cfg(not(feature = "prolog"))]
        Some("pl") => return Err("Prolog source requires the prolog feature".into()),
        #[cfg(not(feature = "prolang"))]
        Some("pln") => return Err("Prolang source requires the prolang feature".into()),
        #[cfg(feature = "prolang")]
        Some("pln") if matches!(option.as_deref(), Some("-x" | "--execute")) => {
            lam::prolang::load_prolang_file(path)?
        }
        #[cfg(feature = "prolang")]
        Some("pln") => {
            use std::io::Write;
            let (instructions, _) = lam::prolang::compile_prolang_file(path)?;
            if option.as_deref() == Some("--check") {
                return Ok(());
            }
            let output = path.with_extension("lam");
            let mut file = std::io::BufWriter::new(fs::File::create(&output)?);
            for instruction in instructions {
                writeln!(file, "{instruction}")?;
            }
            file.flush()?;
            println!("Compiled code written to {output:?}");
            return Ok(());
        }
        #[cfg(feature = "prolog")]
        Some("pl") if matches!(option.as_deref(), Some("-x" | "--execute")) => {
            lam::prolog::compiler::load_prolog_file(path)?
        }
        #[cfg(feature = "prolog")]
        Some("pl") => {
            use std::io::Write;
            let (instructions, _) = compile_prolog_file(path)?;
            if option.as_deref() == Some("--check") {
                return Ok(());
            }
            let output = path.with_extension("lam");
            let mut file = std::io::BufWriter::new(fs::File::create(&output)?);
            for instruction in instructions {
                writeln!(file, "{instruction}")?;
            }
            file.flush()?;
            println!("Compiled code written to {output:?}");
            return Ok(());
        }
        _ => return Err("expected a .lam, .pl, .pln or .dl file".into()),
    };

    let result = program.run().and_then(|()| program.finish());
    // The CLI is exiting. The OS can reclaim the program without walking
    // potentially deep term graphs. Library callers retain normal ownership.
    std::mem::forget(program);
    match result {
        Ok(()) => Ok(()),
        Err(MachineError::Halt(status)) => process::exit((status & 255) as i32),
        Err(error) => {
            if prolog && (error.is_failure() || matches!(error, MachineError::NoChoicePoint)) {
                println!("false.");
            } else {
                eprintln!("Machine execution error: {error:?}");
            }
            process::exit(1);
        }
    }
}
