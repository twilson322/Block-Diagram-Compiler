//! Adds one mistake to correct diagrams, and checks that the compiler refuses them for the right
//! reason and points at the right line.

use blocks::compile::compile;
use blocks::diagram::{Mistake, Problem};
use blocks::generate::{Dice, random_diagram};
use blocks::program::Precision;

use crate::{in_parallel, list, object, quoted};

const DIAGRAMS: u64 = 1000; // for each mistake

struct Kind {
    name: &'static str,
    mistake: Mistake,
    lines: fn(&mut Dice) -> Vec<String>,
}

const KINDS: [Kind; 6] = [
    Kind { name: "Adds meters to seconds", mistake: Mistake::Unit, lines: mixed_units },
    Kind { name: "Loop without a delay", mistake: Mistake::Loop, lines: ring },
    Kind { name: "Can divide by zero", mistake: Mistake::Zero, lines: zero },
    Kind { name: "Number where yes or no belongs", mistake: Mistake::Wiring, lines: wrong_type },
    Kind { name: "Wire from a block that is missing", mistake: Mistake::Name, lines: missing },
    Kind { name: "Setting left out", mistake: Mistake::Writing, lines: no_setting },
];

fn mixed_units(dice: &mut Dice) -> Vec<String> {
    let (one, other) = *dice.pick(&[("m", "s"), ("rad", "rad/s"), ("N", "N*m"), ("m", "1")]);
    vec![
        format!("one = constant value=1[{one}]"),
        format!("other = constant value=1[{other}]"),
        "wrong = sum one -other".into(),
    ]
}

/// A circle of two to eight blocks, none of which waits a tick.
fn ring(dice: &mut Dice) -> Vec<String> {
    let count = 2 + dice.below(7);
    let line = |k: usize| format!("wrong{k} = sum u0 wrong{}", (k + 1) % count);
    (0..count).map(line).collect()
}

fn zero(dice: &mut Dice) -> Vec<String> {
    let wrong = ["product *full /level", "product /level *full"];
    vec![
        "input level from 0 to 5".into(),
        "full = constant value=5".into(),
        format!("wrong = {}", dice.pick(&wrong)),
    ]
}

fn wrong_type(dice: &mut Dice) -> Vec<String> {
    let wrong = ["not u0", "and u0 u0", "switch u0 u0 u0"];
    vec![format!("wrong = {}", dice.pick(&wrong))]
}

fn missing(dice: &mut Dice) -> Vec<String> {
    let wrong = ["size nobody", "sum u0 -nobody", "delay nobody start=0"];
    vec![format!("wrong = {}", dice.pick(&wrong))]
}

fn no_setting(dice: &mut Dice) -> Vec<String> {
    let wrong = ["gain u0", "limit u0 low=1", "delay u0", "smooth u0", "table u0 x=1,2"];
    vec![format!("wrong = {}", dice.pick(&wrong))]
}

#[derive(Default)]
struct Tally {
    refused: usize,
    right: usize,
}

fn points_at(problems: &[Problem], mistake: Mistake, text: &str) -> bool {
    let blames = |problem: &Problem| {
        let line = text.lines().nth(problem.line - 1).unwrap_or_default();
        problem.mistake == mistake && line.starts_with("wrong")
    };
    problems.iter().all(blames)
}

fn tally(kind: &Kind) -> Tally {
    let mut tally = Tally::default();
    for seed in 0..DIAGRAMS {
        let mut dice = Dice::new(2_000_000 + seed);
        let size = 5 + dice.below(40);
        let mut text = random_diagram(2_000_000 + seed, size);
        (kind.lines)(&mut dice).iter().for_each(|line| text += &format!("{line}\n"));
        if let Err(problems) = compile(&text, Precision::Double) {
            tally.refused += 1;
            tally.right += usize::from(points_at(&problems, kind.mistake, &text));
        }
    }
    tally
}

pub fn run() -> String {
    let rows = KINDS.iter().zip(in_parallel(&KINDS, tally)).map(|(kind, tally)| {
        println!("{}: {} refused, {} for the right reason", kind.name, tally.refused, tally.right);
        object(&[
            ("name", quoted(kind.name)),
            ("refused", tally.refused.to_string()),
            ("right", tally.right.to_string()),
        ])
    });
    let rows = list(rows.collect::<Vec<_>>());
    object(&[("diagrams", DIAGRAMS.to_string()), ("mistakes", rows)])
}
