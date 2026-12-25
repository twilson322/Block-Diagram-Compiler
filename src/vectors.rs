use crate::compile::Compiled;
use crate::diagram::Diagram;
use crate::generate::Rng;
use crate::interpret::Interpreter;
use crate::program::Precision;

pub struct TestVectors {
    pub inputs: Vec<Vec<f64>>,
    pub tunables: Vec<f64>,
    pub expected: Vec<Vec<f64>>,
}

impl TestVectors {
    pub fn random(compiled: &Compiled, ticks: usize, rng: &mut Rng) -> TestVectors {
        let Compiled { diagram, program, .. } = compiled;
        let precision = program.precision;
        let mut held: Vec<f64> = vec![0.0; program.inputs.len()];
        let inputs = (0..ticks)
            .map(|_| {
                for (value, port) in held.iter_mut().zip(&program.inputs) {
                    *value = precision.round(sensor(*value, port.range.low, port.range.high, rng));
                }
                held.clone()
            })
            .collect();
        let tunables = program.tunables.iter().map(|port| precision.round(port.start)).collect();
        TestVectors::new(diagram, precision, inputs, tunables)
    }

    fn new(
        diagram: &Diagram,
        precision: Precision,
        inputs: Vec<Vec<f64>>,
        tunables: Vec<f64>,
    ) -> TestVectors {
        let mut interpreter = Interpreter::new(diagram, precision);
        let expected = inputs.iter().map(|row| interpreter.step(row, &tunables)).collect();
        TestVectors { inputs, tunables, expected }
    }

    pub fn first_difference(&self, outputs: &[Vec<f64>]) -> Option<usize> {
        let same = |a: &f64, b: &f64| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan());
        let rows = self.expected.iter().zip(outputs);
        let mut same_rows =
            rows.map(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)));
        same_rows.position(|same| !same)
    }
}

/// Mostly plausible readings, plus held samples, range ends, NaN and infinities.
fn sensor(before: f64, low: f64, high: f64, rng: &mut Rng) -> f64 {
    const BROKEN: [f64; 5] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e30, -0.0];
    match rng.between(0.0, 1.0) {
        ..0.3 => before,
        0.3..0.35 => *rng.pick(&BROKEN),
        0.35..0.45 => *rng.pick(&[low, high, 0.0]),
        _ => rng.between(low, high),
    }
}
