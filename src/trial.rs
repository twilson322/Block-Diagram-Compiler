//! One test of the compiler: a diagram, the signals that go in, and what the interpreter says must
//! come out.

use crate::compile::Compiled;
use crate::diagram::Diagram;
use crate::generate::Dice;
use crate::interpret::Interpreter;
use crate::program::Precision;

pub struct Trial {
    /// One row per tick.
    pub inputs: Vec<Vec<f64>>,
    pub tunables: Vec<f64>,
    pub expected: Vec<Vec<f64>>,
}

impl Trial {
    pub fn random(compiled: &Compiled, ticks: usize, dice: &mut Dice) -> Trial {
        let Compiled { diagram, program, .. } = compiled;
        let precision = program.precision;
        let mut held: Vec<f64> = vec![0.0; program.inputs.len()];
        let inputs = (0..ticks)
            .map(|_| {
                for (value, port) in held.iter_mut().zip(&program.inputs) {
                    *value = precision.round(sensor(*value, port.range.low, port.range.high, dice));
                }
                held.clone()
            })
            .collect();
        let tunables = program.tunables.iter().map(|port| precision.round(port.start)).collect();
        Trial::new(diagram, precision, inputs, tunables)
    }

    fn new(
        diagram: &Diagram,
        precision: Precision,
        inputs: Vec<Vec<f64>>,
        tunables: Vec<f64>,
    ) -> Trial {
        let mut interpreter = Interpreter::new(diagram, precision);
        let expected = inputs.iter().map(|row| interpreter.step(row, &tunables)).collect();
        Trial { inputs, tunables, expected }
    }

    /// The first tick at which the outputs differ from what they must be.
    pub fn first_difference(&self, outputs: &[Vec<f64>]) -> Option<usize> {
        let same = |a: &f64, b: &f64| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan());
        let rows = self.expected.iter().zip(outputs);
        let mut same_rows =
            rows.map(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)));
        same_rows.position(|same| !same)
    }
}

/// Holds, jumps, and sometimes breaks, as sensors do.
fn sensor(before: f64, low: f64, high: f64, dice: &mut Dice) -> f64 {
    const BROKEN: [f64; 5] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e30, -0.0];
    match dice.between(0.0, 1.0) {
        ..0.3 => before,
        0.3..0.35 => *dice.pick(&BROKEN),
        0.35..0.45 => *dice.pick(&[low, high, 0.0]),
        _ => dice.between(low, high),
    }
}
