//! C99 backend.

use std::collections::HashSet;

use crate::check::Type;
use crate::program::{Id, Op, Port, Precision, Program, Value};
use crate::schedule::{Group, Schedule};

pub struct Code {
    pub header: String,
    pub source: String,
    /// Source line -> block, for highlighting on the project page.
    pub blocks: Vec<Option<usize>>,
}

pub fn emit(program: &Program) -> Code {
    let writer = Emitter::new(program);
    let header = writer.header();
    let mut lines = writer.preamble();
    lines.extend(writer.start());
    lines.push(plain(""));
    lines.extend(writer.step());
    let source = lines.iter().map(|line| format!("{}\n", line.text)).collect();
    Code { header, source, blocks: lines.into_iter().map(|line| line.block).collect() }
}

struct Line {
    text: String,
    block: Option<usize>,
}

fn plain(text: impl Into<String>) -> Line {
    Line { text: text.into(), block: None }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Precedence {
    Ternary,
    Or,
    And,
    Compare,
    Add,
    Multiply,
    Unary,
    Primary,
}

struct Emitter<'a> {
    program: &'a Program,
    schedule: Schedule,
    names: Vec<String>,
    /// Values with a single use, emitted in place.
    inside: Vec<bool>,
}

/// Longer expressions are split for readability.
const LONGEST: usize = 4;

impl<'a> Emitter<'a> {
    fn new(program: &'a Program) -> Self {
        let schedule = Schedule::of(program);
        let names = names(program);
        let inside = inside(program, &schedule);
        Emitter { program, schedule, names, inside }
    }

    fn number_type(&self) -> &'static str {
        match self.program.precision {
            Precision::Single => "float",
            Precision::Double => "double",
        }
    }

    fn type_name(&self, kind: Type) -> &'static str {
        if kind == Type::Bool { "bool" } else { self.number_type() }
    }

    fn math(&self, function: &str) -> String {
        let ending = if self.program.precision == Precision::Single { "f" } else { "" };
        format!("{function}{ending}")
    }

    fn has_state(&self) -> bool {
        !(self.program.states.is_empty()
            && self.schedule.held.is_empty()
            && self.schedule.counters.is_empty())
    }

    fn parameters(&self, for_step: bool) -> String {
        let name = &self.program.name;
        let mut parameters = Vec::new();
        if for_step && !self.program.inputs.is_empty() {
            parameters.push(format!("const {name}_inputs *inputs"));
        }
        if !self.program.tunables.is_empty() {
            let access = if for_step { "const " } else { "" };
            parameters.push(format!("{access}{name}_tunables *tunables"));
        }
        if self.has_state() {
            parameters.push(format!("{name}_state *state"));
        }
        if for_step {
            parameters.push(format!("{name}_outputs *outputs"));
        }
        if parameters.is_empty() { "void".into() } else { parameters.join(", ") }
    }

    fn header(&self) -> String {
        let name = &self.program.name;
        let guard = format!("{}_H", name.to_uppercase());
        let number = self.number_type();
        let ports = |ports: &[Port]| -> Vec<String> {
            ports.iter().map(|port| format!("{number} {}", port.name)).collect()
        };
        let mut state = Vec::new();
        for field in &self.program.states {
            state.push(format!("{} {}", self.type_name(field.kind), field.name));
        }
        for &id in &self.schedule.held {
            let kind = self.type_name(self.program.values[id].kind);
            state.push(format!("{kind} held_{}", self.names[id]));
        }
        state
            .extend(self.schedule.counters.iter().map(|every| format!("unsigned tick_of_{every}")));
        let outputs: Vec<String> =
            self.program.outputs.iter().map(|(port, _)| format!("{number} {port}")).collect();
        let mut text = format!("#ifndef {guard}\n#define {guard}\n\n");
        if state.iter().any(|field| field.starts_with("bool")) {
            text += "#include <stdbool.h>\n\n";
        }
        let structs = [
            ("inputs", ports(&self.program.inputs)),
            ("tunables", ports(&self.program.tunables)),
            ("state", state),
            ("outputs", outputs),
        ];
        for (kind, fields) in structs.into_iter().filter(|(_, fields)| !fields.is_empty()) {
            let fields: String = fields.iter().map(|field| format!("  {field};\n")).collect();
            text += &format!("typedef struct {{\n{fields}}} {name}_{kind};\n\n");
        }
        text += &format!("void {name}_start({});\n", self.parameters(false));
        text += &format!("void {name}_step({});\n\n#endif\n", self.parameters(true));
        text
    }

    fn preamble(&self) -> Vec<Line> {
        let uses = |wanted: fn(&Op) -> bool| self.program.values.iter().any(|v| wanted(&v.op));
        let mut lines = vec![plain(format!("#include \"{}.h\"", self.program.name)), plain("")];
        let odd = |op: &Op| matches!(op, Op::Const(value) if !value.is_finite());
        if uses(|op| matches!(op, Op::Abs(_) | Op::Floor(_))) || uses(odd) {
            lines.extend([plain("#include <math.h>"), plain("")]);
        }
        if self.program.values.iter().any(|value| value.kind == Type::Bool) {
            lines.extend([plain("#include <stdbool.h>"), plain("")]);
        }
        let number = self.number_type();
        for (name, sign, used) in [
            ("smaller", "<", uses(|op| matches!(op, Op::Min(..)))),
            ("larger", ">", uses(|op| matches!(op, Op::Max(..)))),
        ] {
            if used {
                lines.push(plain(format!("static {number} {name}({number} a, {number} b) {{")));
                lines.push(plain(format!("  return a {sign} b ? a : b;")));
                lines.extend([plain("}"), plain("")]);
            }
        }
        lines
    }

    fn start(&self) -> Vec<Line> {
        let mut lines =
            vec![plain(format!("void {}_start({}) {{", self.program.name, self.parameters(false)))];
        for port in &self.program.tunables {
            lines.push(plain(format!("  tunables->{} = {};", port.name, self.literal(port.start))));
        }
        for state in &self.program.states {
            let start = match state.kind {
                Type::Number => self.literal(state.start),
                Type::Bool => (state.start != 0.0).to_string(),
            };
            let text = format!("  state->{} = {start};", state.name);
            lines.push(Line { text, block: Some(state.block) });
        }
        for &id in &self.schedule.held {
            let zero = match self.program.values[id].kind {
                Type::Number => self.literal(0.0),
                Type::Bool => "0".into(),
            };
            lines.push(plain(format!("  state->held_{} = {zero};", self.names[id])));
        }
        for every in &self.schedule.counters {
            lines.push(plain(format!("  state->tick_of_{every} = 0;")));
        }
        lines.push(plain("}"));
        lines
    }

    fn step(&self) -> Vec<Line> {
        let mut lines =
            vec![plain(format!("void {}_step({}) {{", self.program.name, self.parameters(true)))];
        let values = &self.program.values;
        let reads = |port: fn(&Op) -> bool| values.iter().any(|value| port(&value.op));
        for (name, declared, used) in [
            ("inputs", !self.program.inputs.is_empty(), reads(|op| matches!(op, Op::Input(_)))),
            (
                "tunables",
                !self.program.tunables.is_empty(),
                reads(|op| matches!(op, Op::Tunable(_))),
            ),
        ] {
            if declared && !used {
                lines.push(plain(format!("  (void)({name});")));
            }
        }
        for group in &self.schedule.groups {
            if group.every == 1 {
                self.group(group, "  ", &mut lines);
            } else {
                lines.push(plain(format!("  if (state->tick_of_{} == 0) {{", group.every)));
                self.group(group, "    ", &mut lines);
                lines.push(plain("  }"));
            }
        }
        for every in &self.schedule.counters {
            let tick = format!("state->tick_of_{every}");
            lines.push(plain(format!("  {tick} = {tick} == {} ? 0 : {tick} + 1;", every - 1)));
        }
        lines.push(plain("}"));
        lines
    }

    fn group(&self, group: &Group, indent: &str, lines: &mut Vec<Line>) {
        let mut push = |text: String, block: usize| {
            lines.push(Line { text: format!("{indent}{text}"), block: Some(block) });
        };
        for &id in group.values.iter().filter(|&&id| !self.inside[id]) {
            let Value { kind, op, block, .. } = self.program.values[id];
            let (name, right) = (&self.names[id], self.expression(op, group).0);
            push(format!("const {} {name} = {right};", self.type_name(kind)), block);
            if self.schedule.holds(id) {
                push(format!("state->held_{name} = {name};"), block);
            }
        }
        if group.writes_outputs {
            for (name, id) in &self.program.outputs {
                let block = self.program.values[*id].block;
                push(format!("outputs->{name} = {};", self.read(*id, group).0), block);
            }
        }
        for &state in &group.updates {
            let state = &self.program.states[state];
            push(
                format!("state->{} = {};", state.name, self.read(state.next, group).0),
                state.block,
            );
        }
    }

    fn read(&self, id: Id, group: &Group) -> (String, Precedence) {
        let op = self.program.values[id].op;
        if op.is_leaf() || self.inside[id] {
            self.expression(op, group)
        } else if self.schedule.holds(id) && group.values.binary_search(&id).is_err() {
            (format!("state->held_{}", self.names[id]), Precedence::Primary)
        } else {
            (self.names[id].clone(), Precedence::Primary)
        }
    }

    fn expression(&self, op: Op, group: &Group) -> (String, Precedence) {
        let at_least = |id: Id, strength: Precedence| {
            let (text, own) = self.read(id, group);
            if own >= strength { text } else { format!("({text})") }
        };
        // Binary operators are left associative, so only the right operand needs parentheses.
        let between = |a: Id, sign: &str, b: Id, own: Precedence, next: Precedence| {
            (format!("{} {sign} {}", at_least(a, own), at_least(b, next)), own)
        };
        let call = |name: &str, ids: &[Id]| {
            let ids: Vec<String> = ids.iter().map(|&id| self.read(id, group).0).collect();
            (format!("{name}({})", ids.join(", ")), Precedence::Primary)
        };
        use Precedence::{Add, And, Compare, Multiply, Or, Primary, Ternary, Unary};
        match op {
            Op::Const(value) if value.is_sign_negative() => (self.literal(value), Unary),
            Op::Const(value) => (self.literal(value), Primary),
            Op::Bool(value) => (value.to_string(), Primary),
            Op::Input(k) => (format!("inputs->{}", self.program.inputs[k].name), Primary),
            Op::Tunable(k) => (format!("tunables->{}", self.program.tunables[k].name), Primary),
            Op::State(k) => (format!("state->{}", self.program.states[k].name), Primary),
            Op::Add(a, b) => between(a, "+", b, Add, Multiply),
            Op::Sub(a, b) => between(a, "-", b, Add, Multiply),
            Op::Mul(a, b) => between(a, "*", b, Multiply, Unary),
            Op::Div(a, b) => between(a, "/", b, Multiply, Unary),
            Op::Min(a, b) => call("smaller", &[a, b]),
            Op::Max(a, b) => call("larger", &[a, b]),
            Op::Abs(a) => call(&self.math("fabs"), &[a]),
            Op::Floor(a) => call(&self.math("floor"), &[a]),
            Op::Lt(a, b) => between(a, "<", b, Add, Add).with(Compare),
            Op::And(a, b) => between(a, "&&", b, And, Compare),
            Op::Or(a, b) => between(a, "||", b, Compare, Compare).with(Or),
            Op::Not(a) => (format!("!{}", at_least(a, Primary)), Unary),
            Op::Select(when, a, b) => {
                let [when, a, b] = [when, a, b].map(|id| at_least(id, Or));
                (format!("{when} ? {a} : {b}"), Ternary)
            }
        }
    }

    fn literal(&self, value: f64) -> String {
        match self.program.precision {
            _ if value.is_nan() => "NAN".into(),
            _ if value.is_infinite() => {
                if value > 0.0 {
                    "INFINITY".into()
                } else {
                    "-INFINITY".into()
                }
            }
            Precision::Single => format!("{:?}f", value as f32),
            Precision::Double => format!("{value:?}"),
        }
    }
}

trait With {
    fn with(self, strength: Precedence) -> Self;
}

impl With for (String, Precedence) {
    fn with(self, strength: Precedence) -> Self {
        (self.0, strength)
    }
}

/// Block results keep the block's name, intermediates get a numeric suffix.
fn names(program: &Program) -> Vec<String> {
    let mut names: Vec<Option<String>> = vec![None; program.values.len()];
    let mut taken: HashSet<String> = program.blocks.iter().map(|(name, _)| name.clone()).collect();
    for (name, id) in &program.blocks {
        names[*id].get_or_insert_with(|| name.clone());
    }
    let mut last: Vec<usize> = Vec::new();
    for (id, value) in program.values.iter().enumerate() {
        if names[id].is_some() || value.op.is_leaf() {
            continue;
        }
        last.resize(last.len().max(value.block + 1), 1);
        let base = block_name(program, value.block);
        names[id] = std::iter::repeat_with(|| {
            last[value.block] += 1;
            format!("{base}_{}", last[value.block])
        })
        .find(|name| taken.insert(name.clone()));
    }
    names.into_iter().map(Option::unwrap_or_default).collect()
}

fn block_name(program: &Program, block: usize) -> &str {
    let own = |id: &Id| program.values[*id].block == block;
    program.blocks.iter().find(|(_, id)| own(id)).map_or("part", |(name, _)| name)
}

fn inside(program: &Program, schedule: &Schedule) -> Vec<bool> {
    let mut readers = vec![0; program.values.len()];
    let mut together = vec![true; program.values.len()];
    for (id, value) in program.values.iter().enumerate() {
        for read in value.op.reads() {
            readers[read] += 1;
            together[read] &=
                !schedule.holds(read) && program.values[id].every == program.values[read].every;
        }
    }
    let results = program.blocks.iter().chain(&program.outputs).map(|(_, id)| *id);
    results
        .chain(program.states.iter().map(|state| state.next))
        .for_each(|id| together[id] = false);
    let mut length = vec![0; program.values.len()];
    let mut inside = vec![false; program.values.len()];
    for (id, value) in program.values.iter().enumerate() {
        if value.op.is_leaf() {
            continue;
        }
        length[id] =
            1 + value.op.reads().filter(|&id| inside[id]).map(|id| length[id]).sum::<usize>();
        inside[id] = readers[id] == 1 && together[id] && length[id] < LONGEST;
    }
    inside
}
