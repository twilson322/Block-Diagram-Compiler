//! Lowers blocks to SSA ops.

use crate::check::{Analysis, Type};
use crate::diagram::{Block, Diagram, Kind, Range, Setting};
use crate::program::{Id, Op, Port, Precision, Program, State, Value};

/// Cody-Waite split of pi. The first two parts have trailing zeros, so `k * part` is exact.
pub fn pi_parts(precision: Precision) -> [f64; 3] {
    match precision {
        Precision::Single => [3.140_625, 9.675_025_939_941_406e-4, 1.509_957_990_978_376_4e-7],
        Precision::Double => {
            [3.141_592_651_605_606, 1.984_187_147_918_703_4e-9, 1.144_237_745_221_966_4e-17]
        }
    }
}

/// Taylor coefficients, highest power first.
const SINE_SERIES: [f64; 10] = [
    -8.220_635_246_624_33e-18,
    2.811_457_254_345_520_6e-15,
    -7.647_163_731_819_816e-13,
    1.605_904_383_682_161_3e-10,
    -2.505_210_838_544_172e-8,
    2.755_731_922_398_589e-6,
    -1.984_126_984_126_984e-4,
    8.333_333_333_333_333e-3,
    -1.666_666_666_666_666_6e-1,
    1.0,
];

/// f32 cannot resolve the top three terms.
pub fn sine_series(precision: Precision) -> &'static [f64] {
    match precision {
        Precision::Single => &SINE_SERIES[3..],
        Precision::Double => &SINE_SERIES,
    }
}

pub fn lower(diagram: &Diagram, analysis: &Analysis, precision: Precision) -> Program {
    let mut builder = Builder {
        diagram,
        analysis,
        values: Vec::new(),
        states: Vec::new(),
        results: vec![usize::MAX; diagram.blocks.len()],
        inputs: diagram.inputs().collect(),
        tunables: diagram.tunables().collect(),
        block: 0,
        precision,
    };
    let mut remembering = Vec::new();
    for &idx in &analysis.order {
        builder.block = idx;
        builder.results[idx] = builder.block();
        if !diagram.blocks[idx].kind.has_direct_feedthrough() {
            remembering.push((idx, builder.states.len() - 1));
        }
    }
    for (idx, state) in remembering {
        builder.block = idx;
        builder.states[state].next = builder.next_state(state);
    }
    let outputs = diagram
        .outputs
        .iter()
        .map(|output| {
            builder.block = output.from;
            (output.name.clone(), builder.scaled(builder.results[output.from], 1.0 / output.scale))
        })
        .collect();
    let blocks = diagram.blocks.iter().zip(&builder.results);
    Program {
        name: diagram.name.clone(),
        precision,
        blocks: blocks.map(|(block, id)| (block.name.clone(), *id)).collect(),
        inputs: builder.inputs.iter().map(|&idx| port(&diagram.blocks[idx])).collect(),
        tunables: builder.tunables.iter().map(|&idx| port(&diagram.blocks[idx])).collect(),
        outputs,
        values: builder.values,
        states: builder.states,
    }
}

fn port(block: &Block) -> Port {
    let (range, start) = match block.kind {
        Kind::Input { range, .. } => (range, 0.0),
        Kind::Tunable { range, value, .. } => (range, value),
        _ => unreachable!("only inputs and tunables are ports"),
    };
    Port { name: block.name.clone(), range, start }
}

struct Builder<'a> {
    diagram: &'a Diagram,
    analysis: &'a Analysis,
    values: Vec<Value>,
    states: Vec<State>,
    results: Vec<Id>,
    inputs: Vec<usize>,
    tunables: Vec<usize>,
    block: usize,
    precision: Precision,
}

impl Builder<'_> {
    fn push(&mut self, op: Op) -> Id {
        let kind = match op {
            Op::Bool(_) | Op::Lt(..) | Op::And(..) | Op::Or(..) | Op::Not(_) => Type::Bool,
            Op::State(state) => self.states[state].kind,
            Op::Select(_, a, _) => self.values[a].kind,
            _ => Type::Number,
        };
        let every = self.diagram.blocks[self.block].every;
        self.values.push(Value { op, kind, every, block: self.block });
        self.values.len() - 1
    }

    fn number(&mut self, value: f64) -> Id {
        let value = self.precision.round(value);
        self.push(Op::Const(value))
    }

    fn remember(&mut self, suffix: &str, start: f64) -> usize {
        let block = &self.diagram.blocks[self.block];
        self.states.push(State {
            name: format!("{}{suffix}", block.name),
            kind: Type::Number,
            every: block.every,
            start: self.precision.round(start),
            next: usize::MAX,
            block: self.block,
        });
        self.states.len() - 1
    }

    fn scaled(&mut self, value: Id, scale: f64) -> Id {
        if scale == 1.0 {
            return value;
        }
        let scale = self.number(scale);
        self.push(Op::Mul(value, scale))
    }

    fn limited(&mut self, value: Id, low: f64, high: f64) -> Id {
        let (low, high) = (self.number(low), self.number(high));
        let above = self.push(Op::Max(value, low));
        self.push(Op::Min(above, high))
    }

    /// Clamped on entry, which is what makes the interval analysis sound for any input.
    fn outside_value(&mut self, op: Op, range: Range, scale: f64) -> Id {
        let raw = self.push(op);
        let limited = self.limited(raw, range.low, range.high);
        self.scaled(limited, scale)
    }

    fn chain(
        &mut self,
        inputs: &[Id],
        inverse: &[bool],
        neutral: f64,
        forward: fn(Id, Id) -> Op,
        backward: fn(Id, Id) -> Op,
    ) -> Id {
        let mut total = inputs[0];
        if inverse[0] {
            let neutral = self.number(neutral);
            total = self.push(backward(neutral, total));
        }
        for (&input, &inverse) in inputs.iter().zip(inverse).skip(1) {
            total = self.push(if inverse { backward(total, input) } else { forward(total, input) });
        }
        total
    }

    fn block(&mut self) -> Id {
        let block = &self.diagram.blocks[self.block];
        let input: Vec<Id> = if block.kind.has_direct_feedthrough() {
            block.inputs.iter().map(|&idx| self.results[idx]).collect()
        } else {
            Vec::new() // possibly not lowered yet
        };
        match &block.kind {
            Kind::Input { range, scale, .. } => {
                let index = place_in(&self.inputs, self.block);
                self.outside_value(Op::Input(index), *range, *scale)
            }
            Kind::Tunable { range, scale, .. } => {
                let index = place_in(&self.tunables, self.block);
                self.outside_value(Op::Tunable(index), *range, *scale)
            }
            Kind::Constant(value) => self.number(value.value),
            Kind::Gain(by) => {
                let by = self.number(by.value);
                self.push(Op::Mul(input[0], by))
            }
            Kind::Sum { minus } => self.chain(&input, minus, 0.0, Op::Add, Op::Sub),
            Kind::Product { divides } => self.chain(&input, divides, 1.0, Op::Mul, Op::Div),
            Kind::Limit { low, high } => self.limited(input[0], low.value, high.value),
            Kind::Min => self.push(Op::Min(input[0], input[1])),
            Kind::Max => self.push(Op::Max(input[0], input[1])),
            Kind::Abs => self.push(Op::Abs(input[0])),
            Kind::Sin => self.sine(input[0]),
            Kind::Cos => {
                let quarter = self.number(std::f64::consts::FRAC_PI_2);
                let shifted = self.push(Op::Add(input[0], quarter));
                self.sine(shifted)
            }
            Kind::Less => self.push(Op::Lt(input[0], input[1])),
            Kind::And => self.push(Op::And(input[0], input[1])),
            Kind::Or => self.push(Op::Or(input[0], input[1])),
            Kind::Not => self.push(Op::Not(input[0])),
            Kind::Switch => self.push(Op::Select(input[0], input[1], input[2])),
            Kind::Table { x, y } => self.table(input[0], x, y),
            Kind::Delay { start, .. } | Kind::Integrate { start, .. } => {
                let state = self.remember("", start.value);
                self.states[state].kind = self.analysis.types[self.block];
                self.push(Op::State(state))
            }
            Kind::Smooth { time } => self.smooth(input[0], time.value),
            Kind::Slope => {
                let state = self.remember("_before", 0.0);
                self.states[state].next = input[0];
                let before = self.push(Op::State(state));
                let change = self.push(Op::Sub(input[0], before));
                let rate = self.number(1.0 / self.diagram.period(self.block));
                self.push(Op::Mul(change, rate))
            }
        }
    }

    /// Convex combination, so the output stays inside the input's range.
    fn smooth(&mut self, input: Id, time: f64) -> Id {
        let period = self.diagram.period(self.block);
        let share = self.precision.round(period / (time + period));
        let state = self.remember("_before", 0.0);
        let before = self.push(Op::State(state));
        let (keep, take) = (self.number(1.0 - share), self.number(share));
        let old = self.push(Op::Mul(before, keep));
        let new = self.push(Op::Mul(input, take));
        let result = self.push(Op::Add(old, new));
        self.states[state].next = result;
        result
    }

    fn next_state(&mut self, state: usize) -> Id {
        let block = &self.diagram.blocks[self.block];
        let input = self.results[block.inputs[0]];
        let Kind::Integrate { limits, .. } = &block.kind else {
            return input;
        };
        let period = self.number(self.diagram.period(self.block));
        let change = self.push(Op::Mul(input, period));
        let now = self.results[self.block];
        debug_assert_eq!(self.values[now].op, Op::State(state));
        let next = self.push(Op::Add(now, change));
        match limits {
            Some([low, high]) => self.limited(next, low.value, high.value),
            None => next,
        }
    }

    /// Not libm's sine, which differs between platforms in the last bit.
    fn sine(&mut self, angle: Id) -> Id {
        let per_half_turn = self.number(std::f64::consts::FRAC_1_PI);
        let scaled = self.push(Op::Mul(angle, per_half_turn));
        let half = self.number(0.5);
        let shifted = self.push(Op::Add(scaled, half));
        let half_turns = self.push(Op::Floor(shifted));
        let mut rest = angle;
        for part in pi_parts(self.precision) {
            let part = self.number(part);
            let turned = self.push(Op::Mul(half_turns, part));
            rest = self.push(Op::Sub(rest, turned));
        }
        let square = self.push(Op::Mul(rest, rest));
        let factors = sine_series(self.precision);
        let mut series = self.number(factors[0]);
        for factor in &factors[1..] {
            let factor = self.number(*factor);
            let higher = self.push(Op::Mul(series, square));
            series = self.push(Op::Add(higher, factor));
        }
        let up = self.push(Op::Mul(series, rest));
        // sin(x + pi) = -sin(x)
        let halved = self.push(Op::Mul(half_turns, half));
        let whole = self.push(Op::Floor(halved));
        let odd = self.push(Op::Lt(whole, halved));
        let zero = self.number(0.0);
        let down = self.push(Op::Sub(zero, up));
        self.push(Op::Select(odd, down, up))
    }

    fn table(&mut self, input: Id, x: &[Setting], y: &[Setting]) -> Id {
        let last = x.len() - 1;
        let inside = self.limited(input, x[0].value, x[last].value);
        let mut result = None;
        for k in (0..last).rev() {
            let slope = (y[k + 1].value - y[k].value) / (x[k + 1].value - x[k].value);
            let (from, slope, height) =
                (self.number(x[k].value), self.number(slope), self.number(y[k].value));
            let along = self.push(Op::Sub(inside, from));
            let rise = self.push(Op::Mul(along, slope));
            let line = self.push(Op::Add(rise, height));
            result = Some(match result {
                None => line,
                Some(later) => {
                    let end = self.number(x[k + 1].value);
                    let here = self.push(Op::Lt(inside, end));
                    self.push(Op::Select(here, line, later))
                }
            });
        }
        result.expect("a table has at least two points")
    }
}

fn place_in(list: &[usize], block: usize) -> usize {
    list.iter().position(|&idx| idx == block).expect("every port is in its list")
}
