//! Lets the compiled marble controller do its job: follow a circle with a noisy, late camera, from
//! many starts, while someone flicks the marble.

use blocks::compile::{Compiled, compile};
use blocks::generate::Dice;
use blocks::interpret::Interpreter;
use blocks::marble::{Marble, TICK};
use blocks::program::Precision;

use crate::{in_parallel, list, object, quoted};

const RUNS: u64 = 300;
const SECONDS: f64 = 20.0;
const SETTLE: f64 = 3.0; // s at the start and after a flick that do not count
const RADIUS: f64 = 0.12; // m
const ROUND: f64 = 8.0; // s
const NOISE: f64 = 0.002; // m
const FLICK: f64 = 0.25; // m/s

struct Run {
    stayed: bool,
    error: f64, // m, the average distance from the target
}

fn target(time: f64) -> [f64; 2] {
    let angle = std::f64::consts::TAU * time / ROUND;
    [RADIUS * angle.cos(), RADIUS * angle.sin()]
}

fn drive(compiled: &Compiled, seed: u64) -> Run {
    let Compiled { diagram, program, .. } = compiled;
    let mut dice = Dice::new(seed);
    let start = [dice.between(-0.2, 0.2), dice.between(-0.2, 0.2)];
    let mut marble = Marble::at(start, NOISE, seed);
    let mut controllers = [0, 1].map(|_| Interpreter::new(diagram, program.precision));
    let tunables: Vec<f64> = program.tunables.iter().map(|port| port.start).collect();
    let (mut sum, mut count) = (0.0, 0);
    let ticks = (SECONDS / TICK) as usize;
    for tick in 0..ticks {
        let time = tick as f64 * TICK;
        let goal = target(time);
        if tick == ticks / 2 {
            let angle = dice.between(0.0, std::f64::consts::TAU);
            marble.flick([FLICK * angle.cos(), FLICK * angle.sin()]);
        }
        let photo = marble.photo();
        let mut control = |axis: usize| {
            let inputs = [photo[axis], goal[axis]].map(|value| program.precision.round(value));
            controllers[axis].step(&inputs, &tunables)[0]
        };
        let wanted = [control(0), control(1)];
        marble.step(wanted);
        if !marble.is_on_plate() {
            return Run { stayed: false, error: f64::NAN };
        }
        let settled = time > SETTLE && !(SECONDS / 2.0..SECONDS / 2.0 + SETTLE).contains(&time);
        if settled {
            let position = marble.position();
            sum += (position[0] - goal[0]).hypot(position[1] - goal[1]);
            count += 1;
        }
    }
    Run { stayed: true, error: sum / f64::from(count) }
}

pub fn run() -> String {
    let text = include_str!("../../../diagrams/marble.diagram");
    let seeds: Vec<u64> = (1..=RUNS).collect();
    let rows =
        [("Double", Precision::Double), ("Single", Precision::Single)].map(|(name, precision)| {
            let compiled = compile(text, precision).expect("the marble diagram is right");
            let runs = in_parallel(&seeds, |&seed| drive(&compiled, seed));
            let stayed: Vec<&Run> = runs.iter().filter(|run| run.stayed).collect();
            let error =
                stayed.iter().map(|run| run.error).sum::<f64>() / stayed.len().max(1) as f64;
            println!("{name}: {} of {RUNS} stayed, {:.1} mm off", stayed.len(), 1e3 * error);
            object(&[
                ("name", quoted(name)),
                ("stayed", stayed.len().to_string()),
                ("millimeters", format!("{:.2}", 1e3 * error)),
            ])
        });
    object(&[("runs", RUNS.to_string()), ("precisions", list(rows))])
}
