//! Plants bugs in compiled programs and counts how many random diagrams notice each of them.

use blocks::generate::Dice;
use blocks::sabotage::{BUGS, Bug, plant};

use crate::fuzz::random_case;
use crate::hosts::{Case, Host, Workspace, run as run_on};
use crate::{in_parallel, list, object, quoted};

const PLANTS: usize = 1000; // of each bug

fn caught(bug: Bug) -> (usize, usize) {
    let space = Workspace::new(&format!("{bug:?}"));
    let mut cases = Vec::new();
    let mut tried = 0;
    while cases.len() < PLANTS {
        tried += 1;
        // Seeds of their own, so these are not the diagrams of the main test.
        let seed = 1_000_000 + tried as u64;
        let (mut compiled, trial) = random_case(seed);
        if plant(&mut compiled.program, bug, &mut Dice::new(seed)) {
            cases.push(Case { program: compiled.program, trial });
        }
    }
    let outputs = run_on(Host::Node, &cases, &space);
    let noticed = cases
        .iter()
        .zip(&outputs)
        .filter(|(case, outputs)| case.trial.first_difference(outputs).is_some())
        .count();
    (tried, noticed)
}

pub fn run() -> String {
    let results = in_parallel(&BUGS, |(bug, _)| caught(*bug));
    let rows = BUGS.iter().zip(results).map(|((_, name), (tried, noticed))| {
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
