//! How many random diagrams it takes to notice each mutation.

use blocks::generate::Rng;
use blocks::mutation::{MUTATIONS, Mutation, mutate};

use crate::fuzz::random_case;
use crate::targets::{Case, Target, TempDir, run as run_on};
use crate::{list, object, parallel_map, quoted};

const PLANTS: usize = 1000; // of each bug

fn detected(bug: Mutation) -> (usize, usize) {
    let dir = TempDir::new(&format!("{bug:?}"));
    let mut cases = Vec::new();
    let mut tried = 0;
    while cases.len() < PLANTS {
        tried += 1;
        // Disjoint from the fuzzing seeds.
        let seed = 1_000_000 + tried as u64;
        let (mut compiled, vectors) = random_case(seed);
        if mutate(&mut compiled.program, bug, &mut Rng::new(seed)) {
            cases.push(Case { program: compiled.program, vectors });
        }
    }
    let cases: Vec<&Case> = cases.iter().collect();
    let outputs = run_on(Target::Node, &cases, &dir);
    let noticed = cases
        .iter()
        .zip(&outputs)
        .filter(|(case, outputs)| case.vectors.first_difference(outputs).is_some())
        .count();
    (tried, noticed)
}

pub fn run() -> String {
    let results = parallel_map(&MUTATIONS, |(bug, _)| detected(*bug));
    let rows = MUTATIONS.iter().zip(results).map(|((_, name), (tried, noticed))| {
        println!("{name}: {noticed} of {PLANTS} noticed, {tried} diagrams");
        object(&[
            ("name", quoted(name)),
            ("diagrams", tried.to_string()),
            ("noticed", noticed.to_string()),
        ])
    });
    let rows = list(rows.collect::<Vec<_>>());
    object(&[("plants", PLANTS.to_string()), ("bugs", rows)])
}
