//! Differential fuzzing: every target against the interpreter, bit for bit.

use std::collections::BTreeMap;

use blocks::compile::{Compiled, compile};
use blocks::generate::{Rng, random_diagram};
use blocks::program::Precision;
use blocks::vectors::TestVectors;

use crate::targets::{Case, TARGETS, TempDir, run as run_on};
use crate::{list, object, parallel_map, quoted};

const DIAGRAMS: usize = 20_000;
const BATCH: usize = 100;
pub const TICKS: usize = 60;
const LARGEST: usize = 60; // blocks

/// Even seeds are f32, odd seeds f64.
pub fn random_case(seed: u64) -> (Compiled, TestVectors) {
    let mut rng = Rng::new(seed ^ 0xABCD);
    let precision = if seed.is_multiple_of(2) { Precision::Single } else { Precision::Double };
    let text = random_diagram(seed, 5 + rng.below(LARGEST - 5));
    let compiled = compile(&text, precision)
        .unwrap_or_else(|problems| panic!("seed {seed} was refused: {problems:?}\n{text}"));
    let vectors = TestVectors::random(&compiled, TICKS, &mut rng);
    (compiled, vectors)
}

#[derive(Default)]
struct Tally {
    ran: [usize; TARGETS.len()],
    wrong: [usize; TARGETS.len()],
    outputs: usize,
    blocks: BTreeMap<&'static str, usize>,
    several_rates: usize,
    loops: usize,
}

fn batch(first: &usize) -> Tally {
    let dir = TempDir::new(&format!("fuzz-{first}"));
    let mut tally = Tally::default();
    let mut cases = Vec::new();
    for seed in *first..first + BATCH {
        let (compiled, vectors) = random_case(seed as u64);
        let blocks = &compiled.diagram.blocks;
        blocks.iter().for_each(|block| *tally.blocks.entry(block.kind.word()).or_default() += 1);
        tally.several_rates += usize::from(compiled.program.values.iter().any(|v| v.every > 1));
        tally.loops += usize::from(!compiled.program.states.is_empty());
        tally.outputs += vectors.expected.iter().map(Vec::len).sum::<usize>();
        cases.push(Case { program: compiled.program, vectors });
    }
    for (k, (name, target)) in TARGETS.iter().enumerate() {
        let cases: Vec<&Case> = cases.iter().filter(|case| target.supports(case)).collect();
        let outputs = run_on(*target, &cases, &dir);
        tally.ran[k] = cases.len();
        for (case, outputs) in cases.iter().zip(&outputs) {
            if let Some(tick) = case.vectors.first_difference(outputs) {
                println!("{} differs with {name} at tick {tick}", case.program.name);
                tally.wrong[k] += 1;
            }
        }
    }
    tally
}

pub fn run() -> String {
    let starts: Vec<usize> = (0..DIAGRAMS / BATCH).map(|k| 1 + k * BATCH).collect();
    let tallies = parallel_map(&starts, batch);
    let total = |of: fn(&Tally) -> usize| tallies.iter().map(of).sum::<usize>().to_string();
    let mut blocks: BTreeMap<&str, usize> = BTreeMap::new();
    for (word, count) in tallies.iter().flat_map(|tally| &tally.blocks) {
        *blocks.entry(word).or_default() += count;
    }
    let targets = TARGETS.iter().enumerate().map(|(k, (name, _))| {
        let ran: usize = tallies.iter().map(|tally| tally.ran[k]).sum();
        let wrong: usize = tallies.iter().map(|tally| tally.wrong[k]).sum();
        object(&[
            ("name", quoted(name)),
            ("diagrams", ran.to_string()),
            ("wrong", wrong.to_string()),
        ])
    });
    let blocks: Vec<(&str, String)> = blocks.iter().map(|(w, n)| (*w, n.to_string())).collect();
    object(&[
        ("diagrams", DIAGRAMS.to_string()),
        ("outputs", total(|tally| tally.outputs)),
        ("severalRates", total(|tally| tally.several_rates)),
        ("withMemory", total(|tally| tally.loops)),
        ("hosts", list(targets)),
        ("blocks", object(&blocks)),
    ])
}
