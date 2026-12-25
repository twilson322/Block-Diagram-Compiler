//! Plain functions for the project page, which runs the compiler in the browser. Text and numbers
//! go through shared lists: the page writes to them, calls a function, and reads the answer.

use std::cell::RefCell;
use std::fmt::Write;

use crate::check::Type;
use crate::compile::{Compiled, compile, with_probes};
use crate::diagram::Problem;
use crate::emit_wasm::Module;
use crate::generate::{Dice, random_diagram};
use crate::lower::lower;
use crate::marble::Marble;
use crate::optimize::optimize;
use crate::program::{Port, Precision, Program};
use crate::ranges::{Span, ranges};
use crate::sabotage::{BUGS, plant};
use crate::trial::Trial;
use crate::{emit_c, emit_wasm};

#[derive(Default)]
struct Shared {
    text: Vec<u8>,
    module: Vec<u8>,
    numbers: Vec<f64>,
    marble: Option<Marble>,
}

thread_local! {
    static SHARED: RefCell<Shared> = RefCell::new(Shared::default());
}

fn with<T>(work: impl FnOnce(&mut Shared) -> T) -> T {
    SHARED.with_borrow_mut(work)
}

/// Makes room for a text of this many bytes, and says where to write it.
#[unsafe(no_mangle)]
pub extern "C" fn text_room(length: usize) -> *mut u8 {
    with(|shared| {
        shared.text.resize(length, 0);
        shared.text.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn text_length() -> usize {
    with(|shared| shared.text.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn module_place() -> *const u8 {
    with(|shared| shared.module.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn module_length() -> usize {
    with(|shared| shared.module.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn numbers_place() -> *const f64 {
    with(|shared| shared.numbers.as_ptr())
}

/// Compiles the diagram in the shared text, and leaves a description of the result there. The
/// module also gives out what every wire carries, so the page can show it.
#[unsafe(no_mangle)]
pub extern "C" fn compile_shared(single: bool) {
    with(|shared| {
        let text = String::from_utf8_lossy(&shared.text).into_owned();
        let precision = if single { Precision::Single } else { Precision::Double };
        let answer = match compile(&text, precision) {
            Ok(compiled) => {
                let (module, names) = probed_module(&compiled);
                let answer = describe(&compiled, &module, &names);
                shared.module = module.bytes;
                answer
            }
            Err(problems) => describe_problems(&text, &problems),
        };
        shared.text = answer.into_bytes();
    });
}

fn probed_module(compiled: &Compiled) -> (Module, Vec<String>) {
    let probed = with_probes(&compiled.diagram, &compiled.checked);
    let mut program = lower(&probed, &compiled.checked, compiled.program.precision);
    optimize(&mut program);
    let names = program.outputs.iter().map(|(name, _)| name.clone()).collect();
    (emit_wasm::emit(&program), names)
}

fn json(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    format!("\"{escaped}\"")
}

fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}

fn describe(compiled: &Compiled, module: &Module, probes: &[String]) -> String {
    let Compiled { diagram, checked, program, .. } = compiled;
    let code = emit_c::emit(program);
    let name_of = |place: &Option<usize>| {
        place.map_or("null".into(), |place| json(&diagram.blocks[place].name))
    };
    let plain = lower(diagram, checked, program.precision);
    let spans = ranges(&plain);
    let blocks = plain.blocks.iter().enumerate().map(|(place, (name, id))| {
        let truth = checked.types[place] == Type::Truth;
        format!(
            "{{\"name\":{},\"unit\":{},\"range\":{}}}",
            json(name),
            json(&if truth { "yes or no".into() } else { checked.units[place].to_string() }),
            describe_span(spans[*id])
        )
    });
    let ports = |program: &Program| {
        let names = |ports: &[Port]| list(ports.iter().map(|p| json(&p.name)));
        (names(&program.inputs), names(&program.tunables))
    };
    let (inputs, tunables) = ports(program);
    let mut out = String::from("{\"works\":true");
    for (name, value) in [
        ("header", json(&code.header)),
        ("source", json(&code.source)),
        ("lines", list(code.blocks.iter().map(name_of))),
        ("blocks", list(blocks)),
        ("inputs", inputs),
        ("tunables", tunables),
        ("probes", list(probes.iter().map(|name| json(name)))),
        ("inputPlace", module.inputs.to_string()),
        ("outputPlace", module.outputs.to_string()),
        ("work", program.work().to_string()),
    ] {
        let _ = write!(out, ",\"{name}\":{value}");
    }
    out + "}"
}

/// JSON has no infinity, so a side without an end is null.
fn describe_span(span: Span) -> String {
    let side = |end: f64| if end.is_finite() { format!("{end:?}") } else { "null".into() };
    format!("[{},{}]", side(span.low), side(span.high))
}

fn describe_problems(text: &str, problems: &[Problem]) -> String {
    // The page points at blocks by name, and the name is the first word of a line.
    let blamed = |problem: &Problem| {
        let line = text.lines().nth(problem.line - 1).unwrap_or_default();
        let declares = ["input ", "tunable ", "output "];
        let line = declares.iter().find_map(|word| line.strip_prefix(word)).unwrap_or(line);
        json(line.split_whitespace().next().unwrap_or_default())
    };
    let problems = problems.iter().map(|problem| {
        format!(
            "{{\"kind\":\"{:?}\",\"block\":{},\"text\":{}}}",
            problem.mistake,
            blamed(problem),
            json(&problem.text)
        )
    });
    format!("{{\"works\":false,\"problems\":{}}}", list(problems))
}

/// Makes a random diagram, and compiles it with one planted bug or, for a number past the last bug,
/// without. The shared text gets the sizes, and the shared numbers get the inputs of every tick and
/// then what must come out.
#[unsafe(no_mangle)]
pub extern "C" fn random_trial(seed: u32, size: usize, bug: usize) {
    const TICKS: usize = 60;
    with(|shared| {
        let seed = u64::from(seed);
        let text = random_diagram(seed, size);
        let mut compiled = compile(&text, Precision::Double).unwrap_or_else(|problems| {
            panic!("random diagram {seed} was refused: {problems:?}");
        });
        let mut dice = Dice::new(seed);
        let trial = Trial::random(&compiled, TICKS, &mut dice);
        let planted =
            BUGS.get(bug).is_some_and(|(bug, _)| plant(&mut compiled.program, *bug, &mut dice));
        let module = emit_wasm::emit(&compiled.program);
        let sizes = [
            usize::from(planted),
            compiled.diagram.blocks.len(),
            TICKS,
            compiled.program.inputs.len(),
            compiled.program.outputs.len(),
            module.inputs,
            module.outputs,
        ];
        shared.text = list(sizes.map(|size| size.to_string())).into_bytes();
        shared.module = module.bytes;
        shared.numbers = trial.inputs.iter().chain(&trial.expected).flatten().copied().collect();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn marble_place(x: f64, y: f64, noise: f64, seed: u32) {
    with(|shared| shared.marble = Some(Marble::at([x, y], noise, u64::from(seed))));
}

#[unsafe(no_mangle)]
pub extern "C" fn marble_flick(x: f64, y: f64) {
    with(|shared| shared.marble.iter_mut().for_each(|marble| marble.flick([x, y])));
}

/// Tilts the plate for one tick. The shared numbers then hold the marble's place, the tilt and the
/// last photo, each in both directions.
#[unsafe(no_mangle)]
pub extern "C" fn marble_step(tilt_x: f64, tilt_y: f64) {
    with(|shared| {
        let Some(marble) = &mut shared.marble else { return };
        marble.step([tilt_x, tilt_y]);
        shared.numbers.clear();
        for pair in [marble.position(), marble.tilt(), marble.photo()] {
            shared.numbers.extend(pair);
        }
    });
}
