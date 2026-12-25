//! Reference interpreter for the differential tests. It deliberately walks the diagram itself and
//! shares no lowering or scheduling with the compiler.

use crate::diagram::{Diagram, Kind, Output, Setting};
use crate::lower::{pi_parts, sine_series};
use crate::program::Precision;

pub struct Interpreter<'a> {
    diagram: &'a Diagram,
    precision: Precision,
    outputs: Vec<f64>,
    memory: Vec<f64>,
    tick: u64,
    done: Vec<bool>,
}

impl<'a> Interpreter<'a> {
    pub fn new(diagram: &'a Diagram, precision: Precision) -> Self {
        let start = |kind: &Kind| match kind {
            Kind::Delay { start, .. } | Kind::Integrate { start, .. } => {
                precision.round(start.value)
            }
            _ => 0.0,
        };
        let count = diagram.blocks.len();
        Interpreter {
            diagram,
            precision,
            outputs: vec![0.0; count],
            memory: diagram.blocks.iter().map(|block| start(&block.kind)).collect(),
            tick: 0,
            done: vec![false; count],
        }
    }

    pub fn step(&mut self, inputs: &[f64], tunables: &[f64]) -> Vec<f64> {
        for (idx, &value) in self.diagram.inputs().zip(inputs) {
            self.outputs[idx] = value;
        }
        for (idx, &value) in self.diagram.tunables().zip(tunables) {
            self.outputs[idx] = value;
        }
        self.done.fill(false);
        (0..self.diagram.blocks.len()).for_each(|idx| self.evaluate(idx));
        self.remember();
        self.tick += 1;
        let read = |output: &Output| {
            let value = self.outputs[output.from];
            if output.scale == 1.0 {
                value
            } else {
                self.round(value * self.round(1.0 / output.scale))
            }
        };
        self.diagram.outputs.iter().map(read).collect()
    }

    pub fn output_of(&self, block: usize) -> f64 {
        self.outputs[block]
    }

    fn round(&self, value: f64) -> f64 {
        self.precision.round(value)
    }

    fn runs_now(&self, idx: usize) -> bool {
        self.tick.is_multiple_of(u64::from(self.diagram.blocks[idx].every))
    }

    fn evaluate(&mut self, idx: usize) {
        if std::mem::replace(&mut self.done[idx], true) || !self.runs_now(idx) {
            return;
        }
        let diagram = self.diagram;
        let block = &diagram.blocks[idx];
        if !block.kind.has_direct_feedthrough() {
            self.outputs[idx] = self.memory[idx];
            return;
        }
        block.inputs.iter().for_each(|&input| self.evaluate(input));
        let inputs: Vec<f64> = block.inputs.iter().map(|&input| self.outputs[input]).collect();
        self.outputs[idx] = self.result(idx, &block.kind, &inputs);
    }

    fn result(&mut self, idx: usize, kind: &Kind, u: &[f64]) -> f64 {
        let r = |value: f64| self.precision.round(value);
        let truth = |value: bool| f64::from(u8::from(value));
        match kind {
            Kind::Input { range, scale, .. } | Kind::Tunable { range, scale, .. } => {
                let held = clamp(self.outputs[idx], r(range.low), r(range.high));
                if *scale == 1.0 { held } else { r(held * r(*scale)) }
            }
            Kind::Constant(value) => r(value.value),
            Kind::Gain(by) => r(u[0] * r(by.value)),
            Kind::Sum { minus } => {
                let first = if minus[0] { 0.0 - u[0] } else { u[0] };
                u.iter().zip(minus).skip(1).fold(first, |sum, (&next, &minus)| {
                    r(if minus { sum - next } else { sum + next })
                })
            }
            Kind::Product { divides } => {
                let first = if divides[0] { r(1.0 / u[0]) } else { u[0] };
                u.iter().zip(divides).skip(1).fold(first, |product, (&next, &divides)| {
                    r(if divides { product / next } else { product * next })
                })
            }
            Kind::Limit { low, high } => clamp(u[0], r(low.value), r(high.value)),
            Kind::Min => {
                if u[0] < u[1] {
                    u[0]
                } else {
                    u[1]
                }
            }
            Kind::Max => {
                if u[0] > u[1] {
                    u[0]
                } else {
                    u[1]
                }
            }
            Kind::Abs => u[0].abs(),
            Kind::Sin => sine(u[0], self.precision),
            Kind::Cos => sine(r(u[0] + r(std::f64::consts::FRAC_PI_2)), self.precision),
            Kind::Less => truth(u[0] < u[1]),
            Kind::And => truth(u[0] == 1.0 && u[1] == 1.0),
            Kind::Or => truth(u[0] == 1.0 || u[1] == 1.0),
            Kind::Not => truth(u[0] == 0.0),
            Kind::Switch => {
                if u[0] == 1.0 {
                    u[1]
                } else {
                    u[2]
                }
            }
            Kind::Table { x, y } => table(u[0], x, y, self.precision),
            Kind::Smooth { time } => {
                let period = self.diagram.period(idx);
                let share = r(period / (time.value + period));
                r(r(self.memory[idx] * r(1.0 - share)) + r(u[0] * share))
            }
            Kind::Slope => r(r(u[0] - self.memory[idx]) * r(1.0 / self.diagram.period(idx))),
            Kind::Delay { .. } | Kind::Integrate { .. } => {
                unreachable!("these give out what they remember")
            }
        }
    }

    fn remember(&mut self) {
        for (idx, block) in self.diagram.blocks.iter().enumerate() {
            if !self.runs_now(idx) {
                continue;
            }
            match &block.kind {
                Kind::Delay { .. } | Kind::Slope => {
                    self.memory[idx] = self.outputs[block.inputs[0]];
                }
                Kind::Smooth { .. } => self.memory[idx] = self.outputs[idx],
                Kind::Integrate { limits, .. } => {
                    let period = self.round(self.diagram.period(idx));
                    let change = self.round(self.outputs[block.inputs[0]] * period);
                    let next = self.round(self.memory[idx] + change);
                    self.memory[idx] = match limits {
                        Some([low, high]) => {
                            clamp(next, self.round(low.value), self.round(high.value))
                        }
                        None => next,
                    };
                }
                _ => {}
            }
        }
    }
}

/// NaN clamps to `low`, same as the generated code.
fn clamp(value: f64, low: f64, high: f64) -> f64 {
    let above = if value > low { value } else { low };
    if above < high { above } else { high }
}

fn sine(angle: f64, precision: Precision) -> f64 {
    let r = |value: f64| precision.round(value);
    let half_turns = r(r(angle * r(std::f64::consts::FRAC_1_PI)) + 0.5).floor();
    let rest =
        pi_parts(precision).iter().fold(angle, |rest, part| r(rest - r(half_turns * r(*part))));
    let square = r(rest * rest);
    let factors = sine_series(precision);
    let series = factors[1..]
        .iter()
        .fold(r(factors[0]), |series, factor| r(r(series * square) + r(*factor)));
    let up = r(series * rest);
    if half_turns.rem_euclid(2.0) == 1.0 { 0.0 - up } else { up }
}

fn table(input: f64, x: &[Setting], y: &[Setting], precision: Precision) -> f64 {
    let r = |value: f64| precision.round(value);
    let last = x.len() - 1;
    let input = clamp(input, r(x[0].value), r(x[last].value));
    let piece = (1..last).find(|&k| input < r(x[k].value)).unwrap_or(last) - 1;
    let slope = (y[piece + 1].value - y[piece].value) / (x[piece + 1].value - x[piece].value);
    r(r(r(input - r(x[piece].value)) * r(slope)) + r(y[piece].value))
}
