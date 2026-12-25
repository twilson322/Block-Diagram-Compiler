//! WebAssembly backend. Exports `memory`, `start` and `step`, every slot in memory is 8 bytes.

use crate::check::Type;
use crate::program::{Id, Op, Precision, Program};
use crate::schedule::{Group, Schedule};

pub struct Module {
    pub bytes: Vec<u8>,
    pub inputs: usize, // address of the first one
    pub tunables: usize,
    pub outputs: usize,
}

const SLOT: usize = 8;
const PAGE: usize = 65_536;

const I32: u8 = 0x7F;
const F32: u8 = 0x7D;
const F64: u8 = 0x7C;
const BLOCK_WITHOUT_RESULT: u8 = 0x40;

const IF: u8 = 0x04;
const END: u8 = 0x0B;
const SELECT: u8 = 0x1B;
const LOCAL_GET: u8 = 0x20;
const LOCAL_SET: u8 = 0x21;
const I32_LOAD: u8 = 0x28;
const I32_STORE: u8 = 0x36;
const I32_CONST: u8 = 0x41;
const I32_IS_ZERO: u8 = 0x45;
const I32_EQUAL: u8 = 0x46;
const I32_ADD: u8 = 0x6A;
const I32_AND: u8 = 0x71;
const I32_OR: u8 = 0x72;

struct Codes {
    kind: u8,
    load: u8,
    store: u8,
    constant: u8,
    less: u8,
    greater: u8,
    size: u8,
    round_down: u8,
    add: u8,
    subtract: u8,
    multiply: u8,
    divide: u8,
}

const SINGLE: Codes = Codes {
    kind: F32,
    load: 0x2A,
    store: 0x38,
    constant: 0x43,
    less: 0x5D,
    greater: 0x5E,
    size: 0x8B,
    round_down: 0x8E,
    add: 0x92,
    subtract: 0x93,
    multiply: 0x94,
    divide: 0x95,
};
const DOUBLE: Codes = Codes {
    kind: F64,
    load: 0x2B,
    store: 0x39,
    constant: 0x44,
    less: 0x63,
    greater: 0x64,
    size: 0x99,
    round_down: 0x9C,
    add: 0xA0,
    subtract: 0xA1,
    multiply: 0xA2,
    divide: 0xA3,
};

pub fn emit(program: &Program) -> Module {
    let writer = Emitter::new(program);
    let locals = writer.local_kinds();
    let functions = [function(&[], &writer.start()), function(&locals, &writer.step())];
    let mut bytes = b"\0asm\x01\0\0\0".to_vec();
    section(&mut bytes, 1, &[1, 0x60, 0, 0]); // one type of function, without arguments
    section(&mut bytes, 3, &[2, 0, 0]);
    let mut memory = vec![1, 0];
    unsigned(&mut memory, writer.end.div_ceil(PAGE).max(1));
    section(&mut bytes, 5, &memory);
    let mut exports = vec![3];
    for (name, kind, index) in [("memory", 2, 0), ("start", 0, 0), ("step", 0, 1)] {
        exports.push(name.len() as u8);
        exports.extend(name.bytes());
        exports.extend([kind, index]);
    }
    section(&mut bytes, 7, &exports);
    let mut code = vec![2];
    functions.iter().for_each(|body| code.extend(body));
    section(&mut bytes, 10, &code);
    Module { bytes, inputs: writer.inputs, tunables: writer.tunables, outputs: writer.outputs }
}

fn unsigned(out: &mut Vec<u8>, mut value: usize) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn signed(out: &mut Vec<u8>, mut value: i64) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        let done = (value == 0 && byte & 0x40 == 0) || (value == -1 && byte & 0x40 != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            return;
        }
    }
}

fn section(out: &mut Vec<u8>, id: u8, content: &[u8]) {
    out.push(id);
    unsigned(out, content.len());
    out.extend(content);
}

fn function(locals: &[u8], code: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    unsigned(&mut body, locals.len());
    locals.iter().for_each(|&kind| body.extend([1, kind]));
    body.extend(code);
    body.push(END);
    let mut out = Vec::new();
    unsigned(&mut out, body.len());
    out.extend(body);
    out
}

struct Emitter<'a> {
    program: &'a Program,
    schedule: Schedule,
    codes: Codes,
    inputs: usize,
    tunables: usize,
    outputs: usize,
    states: usize,
    held: usize,
    counters: usize,
    end: usize,
    locals: Vec<usize>,
}

impl<'a> Emitter<'a> {
    fn new(program: &'a Program) -> Self {
        let schedule = Schedule::of(program);
        let mut end = 0;
        let mut reserve = |count: usize| {
            let start = end;
            end += count * SLOT;
            start
        };
        let mut next = 0;
        let locals = program
            .values
            .iter()
            .map(|value| {
                next += usize::from(!value.op.is_leaf());
                next.wrapping_sub(1)
            })
            .collect();
        Emitter {
            codes: if program.precision == Precision::Single { SINGLE } else { DOUBLE },
            inputs: reserve(program.inputs.len()),
            tunables: reserve(program.tunables.len()),
            outputs: reserve(program.outputs.len()),
            states: reserve(program.states.len()),
            held: reserve(schedule.held.len()),
            counters: reserve(schedule.counters.len()),
            end,
            program,
            schedule,
            locals,
        }
    }

    fn code_of(&self, kind: Type) -> u8 {
        if kind == Type::Bool { I32 } else { self.codes.kind }
    }

    fn local_kinds(&self) -> Vec<u8> {
        let values = self.program.values.iter().filter(|value| !value.op.is_leaf());
        values.map(|value| self.code_of(value.kind)).collect()
    }

    fn start(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (k, port) in self.program.tunables.iter().enumerate() {
            self.set_number(&mut out, self.tunables + k * SLOT, port.start);
        }
        for (k, state) in self.program.states.iter().enumerate() {
            let address = self.states + k * SLOT;
            match state.kind {
                Type::Number => self.set_number(&mut out, address, state.start),
                Type::Bool => set_whole(&mut out, address, i64::from(state.start != 0.0)),
            }
        }
        for (k, &id) in self.schedule.held.iter().enumerate() {
            let address = self.held + k * SLOT;
            match self.program.values[id].kind {
                Type::Number => self.set_number(&mut out, address, 0.0),
                Type::Bool => set_whole(&mut out, address, 0),
            }
        }
        for k in 0..self.schedule.counters.len() {
            set_whole(&mut out, self.counters + k * SLOT, 0);
        }
        out
    }

    fn step(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for group in &self.schedule.groups {
            if group.every == 1 {
                self.group(&mut out, group);
            } else {
                self.load(&mut out, self.counter(group.every), Type::Bool);
                out.extend([I32_IS_ZERO, IF, BLOCK_WITHOUT_RESULT]);
                self.group(&mut out, group);
                out.push(END);
            }
        }
        for &every in &self.schedule.counters {
            self.count(&mut out, every);
        }
        out
    }

    fn counter(&self, every: u32) -> usize {
        let idx = self.schedule.counters.iter().position(|&counter| counter == every);
        self.counters + idx.expect("every slow rate has a counter") * SLOT
    }

    fn count(&self, out: &mut Vec<u8>, every: u32) {
        let address = self.counter(every);
        whole(out, 0);
        whole(out, 0);
        self.load(out, address, Type::Bool);
        whole(out, 1);
        out.push(I32_ADD);
        self.load(out, address, Type::Bool);
        whole(out, i64::from(every) - 1);
        out.extend([I32_EQUAL, SELECT]);
        access(out, I32_STORE, address);
    }

    fn group(&self, out: &mut Vec<u8>, group: &Group) {
        for &id in &group.values {
            self.compute(out, self.program.values[id].op, group);
            out.push(LOCAL_SET);
            unsigned(out, self.locals[id]);
            if let Ok(idx) = self.schedule.held.binary_search(&id) {
                self.store(out, self.held + idx * SLOT, id, group);
            }
        }
        if group.writes_outputs {
            for (k, (_, id)) in self.program.outputs.iter().enumerate() {
                self.store(out, self.outputs + k * SLOT, *id, group);
            }
        }
        for &state in &group.updates {
            self.store(out, self.states + state * SLOT, self.program.states[state].next, group);
        }
    }

    fn compute(&self, out: &mut Vec<u8>, op: Op, group: &Group) {
        let codes = &self.codes;
        match op {
            Op::State(k) => {
                return self.load(out, self.states + k * SLOT, self.program.states[k].kind);
            }
            // Not f64.min/f64.max, their NaN and -0 rules differ from the C code.
            Op::Min(a, b) | Op::Max(a, b) => {
                for id in [a, b, a, b] {
                    self.read(out, id, group);
                }
                let test = if matches!(op, Op::Min(..)) { codes.less } else { codes.greater };
                return out.extend([test, SELECT]);
            }
            Op::Select(when, a, b) => {
                for id in [a, b, when] {
                    self.read(out, id, group);
                }
                return out.push(SELECT);
            }
            _ => op.reads().for_each(|id| self.read(out, id, group)),
        }
        out.push(match op {
            Op::Add(..) => codes.add,
            Op::Sub(..) => codes.subtract,
            Op::Mul(..) => codes.multiply,
            Op::Div(..) => codes.divide,
            Op::Abs(_) => codes.size,
            Op::Floor(_) => codes.round_down,
            Op::Lt(..) => codes.less,
            Op::And(..) => I32_AND,
            Op::Or(..) => I32_OR,
            Op::Not(_) => I32_IS_ZERO,
            _ => unreachable!("the others were handled above"),
        });
    }

    fn read(&self, out: &mut Vec<u8>, id: Id, group: &Group) {
        let value = &self.program.values[id];
        match value.op {
            Op::Const(number) => self.number(out, number),
            Op::Bool(truth) => whole(out, i64::from(truth)),
            Op::Input(k) => self.load(out, self.inputs + k * SLOT, Type::Number),
            Op::Tunable(k) => self.load(out, self.tunables + k * SLOT, Type::Number),
            _ => match self.schedule.held.binary_search(&id) {
                Ok(idx) if group.values.binary_search(&id).is_err() => {
                    self.load(out, self.held + idx * SLOT, value.kind);
                }
                _ => {
                    out.push(LOCAL_GET);
                    unsigned(out, self.locals[id]);
                }
            },
        }
    }

    fn number(&self, out: &mut Vec<u8>, value: f64) {
        out.push(self.codes.constant);
        match self.program.precision {
            Precision::Single => out.extend((value as f32).to_le_bytes()),
            Precision::Double => out.extend(value.to_le_bytes()),
        }
    }

    fn load(&self, out: &mut Vec<u8>, address: usize, kind: Type) {
        whole(out, 0);
        access(out, if kind == Type::Bool { I32_LOAD } else { self.codes.load }, address);
    }

    fn store(&self, out: &mut Vec<u8>, address: usize, id: Id, group: &Group) {
        whole(out, 0);
        self.read(out, id, group);
        let truth = self.program.values[id].kind == Type::Bool;
        access(out, if truth { I32_STORE } else { self.codes.store }, address);
    }

    fn set_number(&self, out: &mut Vec<u8>, address: usize, value: f64) {
        whole(out, 0);
        self.number(out, value);
        access(out, self.codes.store, address);
    }
}

fn whole(out: &mut Vec<u8>, value: i64) {
    out.push(I32_CONST);
    signed(out, value);
}

fn access(out: &mut Vec<u8>, code: u8, address: usize) {
    const ALIGNED_TO_4: u8 = 2;
    out.extend([code, ALIGNED_TO_4]);
    unsigned(out, address);
}

fn set_whole(out: &mut Vec<u8>, address: usize, value: i64) {
    whole(out, 0);
    whole(out, value);
    access(out, I32_STORE, address);
}
