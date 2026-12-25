//! Runs a diagram directly, one block at a time. It shares no code with the compiler, not even the
//! order of the blocks, so both have to be right for their results to agree.

use crate::diagram::{Diagram, Kind, Output, Setting};
use crate::lower::{pi_parts, sine_series};
use crate::program::Precision;

pub struct Interpreter<'a> {
    diagram: &'a Diagram,
    precision: Precision,
    /// The last output of each block. Truths are 0 or 1.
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

    /// One tick. The tunables come in the order of the diagram, like the inputs.
    pub fn step(&mut self, inputs: &[f64], tunables: &[f64]) -> Vec<f64> {
        for (place, &value) in self.diagram.inputs().zip(inputs) {
            self.outputs[place] = value;
        }
        for (place, &value) in self.diagram.tunables().zip(tunables) {
            self.outputs[place] = value;
        }
        self.done.fill(false);
        (0..self.diagram.blocks.len()).for_each(|place| self.finish(place));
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

    fn runs_now(&self, place: usize) -> bool {
        self.tick.is_multiple_of(u64::from(self.diagram.blocks[place].every))
    }

    /// Finishes everything that a block reads, and then the block itself.
    fn finish(&mut self, place: usize) {
        if std::mem::replace(&mut self.done[place], true) || !self.runs_now(place) {
            return;
        }
        let diagram = self.diagram;
        let block = &diagram.blocks[place];
        if !block.kind.passes_through() {
            self.outputs[place] = self.memory[place];
            return;
        }
        block.inputs.iter().for_each(|&input| self.finish(input));
        let inputs: Vec<f64> = block.inputs.iter().map(|&input| self.outputs[input]).collect();
        self.outputs[place] = self.result(place, &block.kind, &inputs);
    }

    fn result(&mut self, place: usize, kind: &Kind, u: &[f64]) -> f64 {
        let r = |value: f64| self.precision.round(value);
        let truth = |value: bool| f64::from(u8::from(value));
        match kind {
            Kind::Input { range, scale, .. } | Kind::Tunable { range, scale, .. } => {
                let held = clamp(self.outputs[place], r(range.low), r(range.high));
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
            Kind::Smaller => {
                if u[0] < u[1] {
                    u[0]
                } else {
                    u[1]
                }
            }
            Kind::Larger => {
                if u[0] > u[1] {
                    u[0]
                } else {
                    u[1]
                }
            }
            Kind::Size => u[0].abs(),
            Kind::Sine => sine(u[0], self.precision),
            Kind::Cosine => sine(r(u[0] + r(std::f64::consts::FRAC_PI_2)), self.precision),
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
                let period = self.diagram.period(place);
                let share = r(period / (time.value + period));
                r(r(self.memory[place] * r(1.0 - share)) + r(u[0] * share))
            }
            Kind::Slope => r(r(u[0] - self.memory[place]) * r(1.0 / self.diagram.period(place))),
            Kind::Delay { .. } | Kind::Integrate { .. } => {
                unreachable!("these give out what they remember")
            }
        }
    }

    fn remember(&mut self) {
        for (place, block) in self.diagram.blocks.iter().enumerate() {
            if !self.runs_now(place) {
                continue;
            }
            match &block.kind {
                Kind::Delay { .. } | Kind::Slope => {
                    self.memory[place] = self.outputs[block.inputs[0]];
                }
                Kind::Smooth { .. } => self.memory[place] = self.outputs[place],
                Kind::Integrate { limits, .. } => {
                    let period = self.round(self.diagram.period(place));
                    let change = self.round(self.outputs[block.inputs[0]] * period);
                    let next = self.round(self.memory[place] + change);
                    self.memory[place] = match limits {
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

/// Something that is not a number becomes the lower limit.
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
