//! Builds the generated code with real toolchains and runs it: natively, on an emulated Cortex-M4
//! and in Node.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use blocks::program::{Precision, Program};
use blocks::vectors::TestVectors;
use blocks::{emit_c, emit_wasm};

pub struct Case {
    pub program: Program,
    pub vectors: TestVectors,
}

#[derive(Clone, Copy)]
pub enum Target {
    C { compiler: &'static str, flags: &'static [&'static str] },
    Chip,
    Node,
}

impl Target {
    /// The M4's FPU is single precision only.
    pub fn supports(self, case: &Case) -> bool {
        !matches!(self, Target::Chip) || case.program.precision == Precision::Single
    }
}

const STRICT: [&str; 7] = [
    "-std=c99",
    "-Wall",
    "-Wextra",
    "-Werror",
    "-pedantic",
    // A fused multiply-add rounds once instead of twice.
    "-ffp-contract=off",
    "-lm",
];

pub const CHIP: [&str; 7] = [
    "--target=thumbv7em-none-eabihf",
    "-mcpu=cortex-m4",
    "-Os",
    "-ffreestanding",
    "-std=c99",
    "-ffp-contract=off",
    "-Ichip/include",
];

pub const TARGETS: [(&str, Target); 5] = [
    ("gcc", Target::C { compiler: "gcc", flags: &["-O2"] }),
    ("clang", Target::C { compiler: "clang", flags: &["-O2"] }),
    (
        "gcc with memory checks",
        Target::C {
            compiler: "gcc",
            flags: &["-O1", "-fsanitize=address,undefined", "-fno-sanitize-recover=all"],
        },
    ),
    ("WebAssembly", Target::Node),
    ("clang for a Cortex-M4", Target::Chip),
];

/// Removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> TempDir {
        let folder = std::env::temp_dir().join(format!("blocks-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).expect("the temporary folder can be written");
        TempDir(folder)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, content).expect("the temporary folder can be written");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn execute(command: &mut Command) -> String {
    let output = command.output().unwrap_or_else(|error| panic!("{command:?}: {error}"));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{command:?} failed:\n{errors}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn run(target: Target, cases: &[&Case], dir: &TempDir) -> Vec<Vec<Vec<f64>>> {
    let outputs = dir.path("outputs.bin");
    match target {
        Target::C { compiler, flags } => {
            let source = dir.write("cases.c", c_file(cases));
            let inputs = dir.write("inputs.bin", signals(cases));
            let program = dir.path("cases");
            let mut build = Command::new(compiler);
            build.arg(source).arg("-o").arg(&program).args(flags).args(STRICT);
            execute(&mut build);
            execute(Command::new(&program).args([&inputs, &outputs]));
        }
        Target::Chip => {
            let source = dir.write("cases.c", c_file(cases));
            dir.write("inputs.bin", signals(cases));
            let program = dir.path("cases.elf");
            let mut build = Command::new("clang");
            build.args(CHIP).args(["-Wall", "-Wextra", "-Werror", "-nostdlib", "-fuse-ld=lld"]);
            build.args(["-Tchip/memory.ld", "chip/start.c"]).arg(source).arg("-o").arg(&program);
            execute(&mut build);
            let mut emulator = Command::new("qemu-system-arm");
            emulator.args(["-machine", "mps2-an386", "-nographic", "-semihosting", "-kernel"]);
            execute(emulator.arg(&program).current_dir(dir.path("")));
        }
        Target::Node => {
            let modules = dir.write("modules.bin", modules(cases));
            let script = Path::new("tools/run_modules.mjs");
            execute(Command::new("node").arg(script).args([&modules, &outputs]));
        }
    }
    let bytes = fs::read(&outputs).expect("the run wrote its outputs");
    split_outputs(cases, &bytes)
}

fn number_bytes(precision: Precision, value: f64) -> Vec<u8> {
    match precision {
        Precision::Single => (value as f32).to_le_bytes().to_vec(),
        Precision::Double => value.to_le_bytes().to_vec(),
    }
}

/// Layout: tunables, then one row of inputs per tick.
fn signals(cases: &[&Case]) -> Vec<u8> {
    let of_case = |case: &&Case| {
        let numbers = case.vectors.tunables.iter().chain(case.vectors.inputs.iter().flatten());
        let precision = case.program.precision;
        numbers.flat_map(|&value| number_bytes(precision, value)).collect::<Vec<u8>>()
    };
    cases.iter().flat_map(of_case).collect()
}

fn split_outputs(cases: &[&Case], bytes: &[u8]) -> Vec<Vec<Vec<f64>>> {
    let mut rest = bytes;
    let mut read = |precision: Precision| match precision {
        Precision::Single => {
            let (number, after) = rest.split_first_chunk().expect("enough outputs");
            rest = after;
            f64::from(f32::from_le_bytes(*number))
        }
        Precision::Double => {
            let (number, after) = rest.split_first_chunk().expect("enough outputs");
            rest = after;
            f64::from_le_bytes(*number)
        }
    };
    let mut row = |case: &Case| {
        (0..case.program.outputs.len()).map(|_| read(case.program.precision)).collect()
    };
    cases.iter().map(|case| case.vectors.inputs.iter().map(|_| row(case)).collect()).collect()
}

/// One translation unit per batch, since starting the compiler dominates.
fn c_file(cases: &[&Case]) -> String {
    let mut text = String::from("#include <stdio.h>\n#include <stdlib.h>\n");
    let mut calls = String::new();
    for (k, case) in cases.iter().enumerate() {
        let name = &case.program.name;
        let code = emit_c::emit(&case.program);
        let own_include = format!("#include \"{name}.h\"\n");
        let _ = writeln!(text, "#define smaller smaller_{k}\n#define larger larger_{k}");
        text += &code.header;
        text += &code.source.replace(&own_include, "");
        text += "#undef smaller\n#undef larger\n";
        text += &c_run(&case.program, &code.header, case.vectors.inputs.len());
        let _ = writeln!(calls, "  run_{name}(in, out);");
    }
    text += "int main(int count, char **files) {\n  if (count != 3) return 1;\n";
    text += "  FILE *in = fopen(files[1], \"rb\"), *out = fopen(files[2], \"wb\");\n";
    text += "  if (!in || !out) return 1;\n";
    text + &calls + "  return fclose(out);\n}\n"
}

fn c_run(program: &Program, header: &str, ticks: usize) -> String {
    let name = &program.name;
    let used = |part: &str| header.contains(&format!("}} {name}_{part};"));
    let passed = |parts: &[&str]| {
        let parts: Vec<String> =
            parts.iter().filter(|part| used(part)).map(|part| format!("&{part}")).collect();
        parts.join(", ")
    };
    let read = |part: &str| {
        if used(part) {
            format!("  if (!fread(&{part}, sizeof {part}, 1, in)) exit(1);\n")
        } else {
            String::new()
        }
    };
    let mut text = format!("static void run_{name}(FILE *in, FILE *out) {{\n");
    for part in ["inputs", "tunables", "state", "outputs"].into_iter().filter(|part| used(part)) {
        let _ = writeln!(text, "  {name}_{part} {part};");
    }
    let _ = writeln!(text, "  {name}_start({});", passed(&["tunables", "state"]));
    text += &read("tunables");
    let _ = writeln!(text, "  for (int tick = 0; tick < {ticks}; tick++) {{");
    text += &read("inputs");
    let _ =
        writeln!(text, "  {name}_step({});", passed(&["inputs", "tunables", "state", "outputs"]));
    text += "  fwrite(&outputs, sizeof outputs, 1, out);\n  }\n}\n";
    text
}

/// Layout: sizes, module, signals.
fn modules(cases: &[&Case]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for case in cases {
        let module = emit_wasm::emit(&case.program);
        let single = case.program.precision == Precision::Single;
        let sizes = [
            module.bytes.len(),
            usize::from(single),
            module.inputs,
            module.tunables,
            module.outputs,
            case.program.inputs.len(),
            case.program.tunables.len(),
            case.program.outputs.len(),
            case.vectors.inputs.len(),
        ];
        sizes.iter().for_each(|&size| bytes.extend((size as u32).to_le_bytes()));
        bytes.extend(module.bytes);
        bytes.extend(signals(&[case]));
    }
    bytes
}
