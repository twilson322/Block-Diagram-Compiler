//! Runs random diagrams on every host and compares each output, bit for bit, with the interpreter.

use std::collections::BTreeMap;

use blocks::compile::{Compiled, compile};
use blocks::generate::{Dice, random_diagram};
use blocks::program::Precision;
use blocks::trial::Trial;

use crate::hosts::{Case, HOSTS, Workspace, run as run_on};
use crate::{in_parallel, list, object, quoted};

const DIAGRAMS: usize = 20_000;
const BATCH: usize = 100;
pub const TICKS: usize = 60;
const LARGEST: usize = 60; // blocks

/// Every seed makes the same diagram again, half of them in single precision.
pub fn random_case(seed: u64) -> (Compiled, Trial) {
    let mut dice = Dice::new(seed ^ 0xABCD);
    let precision = if seed.is_multiple_of(2) { Precision::Single } else { Precision::Double };
    let text = random_diagram(seed, 5 + dice.below(LARGEST - 5));
    let compiled = compile(&text, precision)
        .unwrap_or_else(|problems| panic!("seed {seed} was refused: {problems:?}\n{text}"));
    let trial = Trial::random(&compiled, TICKS, &mut dice);
    (compiled, trial)
}

#[derive(Default)]
struct Tally {
    wrong: [usize; HOSTS.len()],
    outputs: usize,
    blocks: BTreeMap<&'static str, usize>,
    several_rates: usize,
    loops: usize,
}

fn batch(first: &usize) -> Tally {
    let space = Workspace::new(&format!("fuzz-{first}"));
    let mut tally = Tally::default();
    let mut cases = Vec::new();
    for seed in *first..first + BATCH {
        let (compiled, trial) = random_case(seed as u64);
        let blocks = &compiled.diagram.blocks;
        blocks.iter().for_each(|block| *tally.blocks.entry(block.kind.word()).or_default() += 1);
        tally.several_rates += usize::from(compiled.program.values.iter().any(|v| v.every > 1));
        tally.loops += usize::from(!compiled.program.states.is_empty());
        tally.outputs += trial.expected.iter().map(Vec::len).sum::<usize>();
        cases.push(Case { program: compiled.program, trial });
    }
    for (k, (name, host)) in HOSTS.iter().enumerate() {
        let outputs = run_on(*host, &cases, &space);
        for (case, outputs) in cases.iter().zip(&outputs) {
            if let Some(tick) = case.trial.first_difference(outputs) {
                println!("{} differs with {name} at tick {tick}", case.program.name);
                tally.wrong[k] += 1;
            }
        }
    }
    tally
}

pub fn run() -> String {
    let starts: Vec<usize> = (0..DIAGRAMS / BATCH).map(|k| 1 + k * BATCH).collect();
    let tallies = in_parallel(&starts, batch);
    let total = |of: fn(&Tally) -> usize| tallies.iter().map(of).sum::<usize>().to_string();
    let mut blocks: BTreeMap<&str, usize> = BTreeMap::new();
    for (word, count) in tallies.iter().flat_map(|tally| &tally.blocks) {
        *blocks.entry(word).or_default() += count;
    }
    let hosts = HOSTS.iter().enumerate().map(|(k, (name, _))| {
        let wrong: usize = tallies.iter().map(|tally| tally.wrong[k]).sum();
        object(&[("name", quoted(name)), ("wrong", wrong.to_string())])
    });
    let blocks: Vec<(&str, String)> = blocks.iter().map(|(w, n)| (*w, n.to_string())).collect();
    object(&[
        ("diagrams", DIAGRAMS.to_string()),
        ("outputs", total(|tally| tally.outputs)),
        ("severalRates", total(|tally| tally.several_rates)),
        ("withMemory", total(|tally| tally.loops)),
        ("hosts", list(hosts)),
        ("blocks", object(&blocks)),
    ])
}
