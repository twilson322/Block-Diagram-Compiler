//! Compiles random diagrams to C, runs them, and compares every bit with the interpreter. The study
//! does this for many more diagrams, on more compilers and as WebAssembly.

use std::fs;
use std::process::Command;

use blocks::compile::compile;
use blocks::emit_c;
use blocks::generate::{Dice, random_diagram};
use blocks::program::Precision;
use blocks::trial::Trial;

const TICKS: usize = 40;

/// Prints the bits of every output, so nothing is lost on the way.
fn main_file(name: &str, inputs: usize, tunables: bool, state: bool, outputs: usize) -> String {
    let tunables_type = if tunables { format!("{name}_tunables tunables; ") } else { "".into() };
    let state_type = if state { format!("{name}_state state; ") } else { "".into() };
    let own = [(tunables, "&tunables"), (state, "&state")];
    let own: Vec<&str> = own.iter().filter(|(used, _)| *used).map(|(_, name)| *name).collect();
    let step: Vec<&str> =
        ["&inputs"].into_iter().chain(own.iter().copied()).chain(["&outputs"]).collect();
    format!(
        "#include <stdio.h>\n#include <string.h>\n#include \"{name}.h\"\n\
         int main(void) {{ {name}_inputs inputs; {name}_outputs outputs; {tunables_type}{state_type}\n\
         double in[{inputs}]; unsigned long long out[{outputs}];\n{name}_start({});\n\
         while (fread(in, sizeof in, 1, stdin)) {{ memcpy(&inputs, in, sizeof in);\n\
         {name}_step({}); memcpy(out, &outputs, sizeof out);\n\
         for (int k = 0; k < {outputs}; k++) printf(\"%llu\\n\", out[k]); }} }}\n",
        own.join(", "),
        step.join(", ")
    )
}

#[test]
fn compiled_c_matches_the_interpreter() {
    let folder = std::env::temp_dir().join(format!("blocks-test-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    for seed in 1..=25 {
        let compiled = compile(&random_diagram(seed, 40), Precision::Double).unwrap();
        let program = &compiled.program;
        let trial = Trial::random(&compiled, TICKS, &mut Dice::new(seed));
        let code = emit_c::emit(program);
        let name = &program.name;
        let file = |ending: &str| folder.join(format!("{name}{ending}"));
        fs::write(file(".h"), &code.header).unwrap();
        fs::write(file(".c"), &code.source).unwrap();
        let has = |part: &str| code.header.contains(&format!("}} {name}_{part};"));
        let main = main_file(
            name,
            program.inputs.len(),
            has("tunables"),
            has("state"),
            program.outputs.len(),
        );
        fs::write(file("_main.c"), main).unwrap();
        let build = Command::new("cc")
            .args(["-O2", "-std=c99", "-Wall", "-Wextra", "-Werror", "-ffp-contract=off", "-o"])
            .args([file(""), file(".c"), file("_main.c")])
            .arg("-lm")
            .status();
        assert!(build.expect("a C compiler is installed").success());
        let input: Vec<u8> = trial.inputs.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        fs::write(file(".in"), input).unwrap();
        let input = fs::File::open(file(".in")).unwrap();
        let run = Command::new(file("")).stdin(input).output().unwrap();
        let printed = String::from_utf8(run.stdout).unwrap();
        let outputs: Vec<f64> =
            printed.lines().map(|line| f64::from_bits(line.parse().unwrap())).collect();
        let rows: Vec<Vec<f64>> =
            outputs.chunks(program.outputs.len()).map(<[_]>::to_vec).collect();
        assert_eq!(rows.len(), TICKS);
        assert_eq!(trial.first_difference(&rows), None, "seed {seed}");
    }
    fs::remove_dir_all(&folder).unwrap();
}
