//! The compiler on the command line.
//!
//!     blockc diagrams/marble.diagram [--single] [--out <folder>]
//!
//! It writes <name>.c, <name>.h and <name>.wasm, or says what is wrong with the diagram.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use blocks::compile::compile;
use blocks::program::Precision;
use blocks::{emit_c, emit_wasm};

const USAGE: &str = "usage: blockc <file> [--single] [--out <folder>]";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut file = None;
    let mut folder = PathBuf::from(".");
    let mut precision = Precision::Double;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--single" => precision = Precision::Single,
            "--out" => folder = arguments.next().ok_or(USAGE)?.into(),
            _ if argument.starts_with('-') => return Err(USAGE.into()),
            _ => file = Some(argument),
        }
    }
    let file = file.ok_or(USAGE)?;
    let text = std::fs::read_to_string(&file).map_err(|error| format!("{file}: {error}"))?;
    let compiled = compile(&text, precision).map_err(|problems| {
        let lines =
            problems.iter().map(|problem| format!("{file}:{}: {}", problem.line, problem.text));
        lines.collect::<Vec<_>>().join("\n")
    })?;
    let program = &compiled.program;
    let code = emit_c::emit(program);
    save(&folder, &format!("{}.h", program.name), code.header.as_bytes())?;
    save(&folder, &format!("{}.c", program.name), code.source.as_bytes())?;
    save(&folder, &format!("{}.wasm", program.name), &emit_wasm::emit(program).bytes)?;
    println!(
        "{}: {} blocks, {} operations, {} before optimizing",
        program.name,
        compiled.diagram.blocks.len(),
        program.work(),
        compiled.work_before
    );
    Ok(())
}

fn save(folder: &Path, name: &str, content: &[u8]) -> Result<(), String> {
    let path = folder.join(name);
    std::fs::write(&path, content).map_err(|error| format!("{}: {error}", path.display()))
}
