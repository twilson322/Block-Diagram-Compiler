//! Compile time, code size and step time.

use std::process::Command;
use std::time::Instant;

use blocks::check::check;
use blocks::compile::compile;
use blocks::emit_c;
use blocks::generate::random_diagram;
use blocks::lower::lower;
use blocks::parse::parse;
use blocks::program::{Precision, Program};

use crate::targets::{CHIP, TempDir, execute};
use crate::{list, object, quoted};

const EXAMPLES: [(&str, &str); 4] = [
    ("Marble", include_str!("../../../diagrams/marble.diagram")),
    ("Battery heater", include_str!("../../../diagrams/heater.diagram")),
    ("Arm joint", include_str!("../../../diagrams/arm_joint.diagram")),
    ("Drone height", include_str!("../../../diagrams/drone_height.diagram")),
];
const BY_HAND: &str = include_str!("../../../diagrams/marble_by_hand.c");
const BY_HAND_STATE: &str = "  float seen;\n  float goal;\n  float error;\n  float closing;\n  \
                             float total;\n  float next_total;\n  unsigned tick;\n";

fn code_size(dir: &TempDir, name: &str) -> usize {
    let object = dir.path("chip.o");
    let mut build = Command::new("clang");
    build.args(CHIP).arg("-I").arg(dir.path(""));
    execute(build.arg("-c").arg(dir.path(&format!("{name}.c"))).arg("-o").arg(&object));
    let sizes = execute(Command::new("size").arg(&object));
    let text = sizes.lines().nth(1).and_then(|line| line.split_whitespace().next());
    text.and_then(|text| text.parse().ok()).expect("size prints the code size first")
}

/// Best of several runs, plus a checksum of the outputs.
fn time_steps(dir: &TempDir, program: &Program) -> (f64, String) {
    const STEPS: usize = 20_000_000;
    const RUNS: usize = 7;
    let name = &program.name;
    let fill = program.inputs.iter().map(|port| {
        let middle = 0.5 * (port.range.low + port.range.high);
        let swing = 0.4 * (port.range.high - port.range.low);
        format!("    inputs.{} = {middle:?}f + {swing:?}f * wave[k & 63];\n", port.name)
    });
    let fill: String = fill.collect();
    let output = &program.outputs[0].0;
    let (tunables, tunables_too) =
        if program.tunables.is_empty() { ("", "") } else { ("&tunables, ", "  T tunables;\n") };
    let tunables_too = tunables_too.replace('T', &format!("{name}_tunables"));
    let main = format!(
        "#include <stdio.h>\n#include <time.h>\n#include \"{name}.h\"\n\
         int main(void) {{\n  static float wave[64];\n\
         \x20 for (int k = 0; k < 64; k++) wave[k] = (float)((k * 37) % 64) / 32.0f - 1.0f;\n\
         {tunables_too}  {name}_state state;\n  {name}_inputs inputs;\n  {name}_outputs outputs;\n\
         \x20 {name}_start({tunables}&state);\n  float total = 0.0f;\n\
         \x20 const clock_t begin = clock();\n  for (int k = 0; k < {STEPS}; k++) {{\n{fill}\
         \x20   {name}_step(&inputs, {tunables}&state, &outputs);\n    total += outputs.{output};\n  }}\n\
         \x20 const double seconds = (double)(clock() - begin) / CLOCKS_PER_SEC;\n\
         \x20 printf(\"%.4f %.9g\\n\", 1e9 * seconds / {STEPS}, (double)total);\n}}\n"
    );
    let program = dir.path("bench");
    let mut build = Command::new("gcc");
    build.args(["-O2", "-std=c99", "-ffp-contract=off"]).arg(dir.write("main.c", main));
    execute(build.arg(dir.path(&format!("{name}.c"))).arg("-o").arg(&program).arg("-lm"));
    let time = |_| {
        let printed = execute(&mut Command::new(&program));
        let (time, total) = printed.trim().split_once(' ').expect("it prints a time and a sum");
        (time.parse().expect("the time is a number"), total.to_string())
    };
    let runs = (0..RUNS).map(time);
    runs.min_by(|a: &(f64, String), b| a.0.total_cmp(&b.0)).expect("it ran at least once")
}

fn measured(dir: &TempDir, program: &Program) -> [(&'static str, String); 3] {
    let code = emit_c::emit(program);
    dir.write(&format!("{}.c", program.name), &code.source);
    dir.write(&format!("{}.h", program.name), &code.header);
    [
        ("work", program.cost().to_string()),
        ("bytes", code_size(dir, &program.name).to_string()),
        ("nanoseconds", format!("{:.1}", time_steps(dir, program).0)),
    ]
}

fn example(name: &str, text: &str) -> String {
    let dir = TempDir::new("bench");
    let compiled = compile(text, Precision::Single).unwrap_or_else(|p| panic!("{name}: {p:?}"));
    let mut plain = lower(&compiled.diagram, &compiled.analysis, Precision::Single);
    plain.remove_dead_code();
    println!("{name}");
    object(&[
        ("name", quoted(name)),
        ("blocks", compiled.diagram.blocks.len().to_string()),
        ("plain", object(&measured(&dir, &plain))),
        ("optimized", object(&measured(&dir, &compiled.program))),
    ])
}

fn hand_written() -> String {
    let dir = TempDir::new("hand");
    let compiled = compile(EXAMPLES[0].1, Precision::Single).expect("the marble diagram is right");
    let header = emit_c::emit(&compiled.program).header;
    let (from, _) = header.match_indices("typedef").nth(2).expect("the state comes third");
    let to = from + header[from..].find('}').expect("the state ends");
    let header = format!("{}typedef struct {{\n{BY_HAND_STATE}{}", &header[..from], &header[to..]);
    let sum_of = |dir: &TempDir| time_steps(dir, &compiled.program);
    let generated = TempDir::new("generated");
    let _ = measured(&generated, &compiled.program);
    let (_, right_sum) = sum_of(&generated);
    dir.write("marble.h", header);
    dir.write("marble.c", BY_HAND);
    let (time, sum) = sum_of(&dir);
    assert_eq!(sum, right_sum, "the two controllers have to do the same");
    object(&[
        ("bytes", code_size(&dir, "marble").to_string()),
        ("nanoseconds", format!("{time:.1}")),
    ])
}

fn compile_time(size: usize) -> String {
    const RUNS: u64 = 5;
    let mut times: Vec<(f64, usize)> = (0..RUNS)
        .map(|seed| {
            let text = random_diagram(3_000_000 + seed, size);
            let begin = Instant::now();
            let compiled = compile(&text, Precision::Double).expect("random diagrams are right");
            let code = emit_c::emit(&compiled.program);
            let time = begin.elapsed().as_secs_f64() * 1e3;
            (time, code.source.lines().count())
        })
        .collect();
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (milliseconds, lines) = times[times.len() / 2];
    println!("{size} blocks: {milliseconds:.2} ms, {lines} lines");
    object(&[
        ("blocks", size.to_string()),
        ("milliseconds", format!("{milliseconds:.3}")),
        ("lines", lines.to_string()),
    ])
}

fn savings() -> String {
    let mut before = 0;
    let mut after = 0;
    for seed in 0..1000 {
        let text = random_diagram(4_000_000 + seed, 40);
        let diagram = parse(&text).expect("random diagrams are right");
        let analysis = check(&diagram).expect("random diagrams are right");
        let mut plain = lower(&diagram, &analysis, Precision::Double);
        plain.remove_dead_code();
        before += plain.cost();
        after += compile(&text, Precision::Double).expect("it was right before").program.cost();
    }
    object(&[("before", before.to_string()), ("after", after.to_string())])
}

pub fn run() -> String {
    object(&[
        ("examples", list(EXAMPLES.map(|(name, text)| example(name, text)))),
        ("byHand", hand_written()),
        ("compiler", list([10, 100, 1000, 10_000].map(compile_time))),
        ("savings", savings()),
    ])
}
