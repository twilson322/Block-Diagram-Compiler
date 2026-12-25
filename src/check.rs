//! Type check, unit inference and algebraic loop detection.

use crate::diagram::{Block, Diagram, Kind, Mistake, Problem, Setting};
use crate::units::Unit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Number,
    Bool,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub types: Vec<Type>,
    pub units: Vec<Unit>,
    /// Topological order.
    pub order: Vec<usize>,
}

pub fn check(diagram: &Diagram) -> Result<Analysis, Vec<Problem>> {
    let mut problems = check_input_counts(diagram);
    if !problems.is_empty() {
        return Err(problems);
    }
    let types = infer_types(diagram, &mut problems);
    if !problems.is_empty() {
        return Err(problems);
    }
    let units = check_all_units(diagram, &types, &mut problems);
    match order(diagram) {
        Ok(order) if problems.is_empty() => Ok(Analysis { types, units, order }),
        Ok(_) => Err(problems),
        Err(cycle) => {
            problems.push(cycle);
            Err(problems)
        }
    }
}

fn problem(diagram: &Diagram, block: usize, mistake: Mistake, text: String) -> Problem {
    Problem { mistake, line: diagram.blocks[block].line, blocks: vec![block], text }
}

fn check_input_counts(diagram: &Diagram) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (idx, block) in diagram.blocks.iter().enumerate() {
        let wanted = match block.kind {
            Kind::Input { .. } | Kind::Tunable { .. } | Kind::Constant(_) => 0..=0,
            Kind::Sum { .. } | Kind::Product { .. } => 1..=usize::MAX,
            Kind::Min | Kind::Max | Kind::Less | Kind::And | Kind::Or => 2..=2,
            Kind::Switch => 3..=3,
            _ => 1..=1,
        };
        if !wanted.contains(&block.inputs.len()) {
            let need = if *wanted.end() == usize::MAX {
                "at least 1".to_string()
            } else {
                wanted.end().to_string()
            };
            let text = format!(
                "{} has {} inputs and a {} needs {need}",
                block.name,
                block.inputs.len(),
                block.kind.word()
            );
            problems.push(problem(diagram, idx, Mistake::Wiring, text));
        }
    }
    problems
}

/// Switches take the type of their inputs, hence the fixpoint.
fn infer_types(diagram: &Diagram, problems: &mut Vec<Problem>) -> Vec<Type> {
    let mut types: Vec<Option<Type>> = vec![None; diagram.blocks.len()];
    loop {
        let before = types.clone();
        for (idx, block) in diagram.blocks.iter().enumerate() {
            types[idx] = match block.kind {
                Kind::Less | Kind::And | Kind::Or | Kind::Not => Some(Type::Bool),
                Kind::Delay { truth, .. } => Some(if truth { Type::Bool } else { Type::Number }),
                Kind::Switch => types[block.inputs[1]].or(types[block.inputs[2]]),
                _ => Some(Type::Number),
            };
        }
        if types == before {
            break;
        }
    }
    let types: Vec<Type> = types.into_iter().map(|found| found.unwrap_or(Type::Number)).collect();
    for (idx, block) in diagram.blocks.iter().enumerate() {
        for (k, &input) in block.inputs.iter().enumerate() {
            let wanted = match block.kind {
                Kind::And | Kind::Or | Kind::Not => Type::Bool,
                Kind::Switch if k == 0 => Type::Bool,
                Kind::Switch | Kind::Delay { .. } => types[idx],
                _ => Type::Number,
            };
            if types[input] != wanted {
                let (is, needs) = match wanted {
                    Type::Number => ("yes or no", "a number"),
                    Type::Bool => ("a number", "yes or no"),
                };
                let source = &diagram.blocks[input].name;
                let text = format!("{source} is {is}, but {} needs {needs}", block.name);
                problems.push(problem(diagram, idx, Mistake::Wiring, text));
            }
        }
    }
    for output in &diagram.outputs {
        if types[output.from] == Type::Bool {
            let text = format!("output {} has to be a number. A switch can make one", output.name);
            problems.push(problem(diagram, output.from, Mistake::Wiring, text));
        }
    }
    types
}

fn unit_of(diagram: &Diagram, idx: usize, units: &[Option<Unit>]) -> Option<Unit> {
    let block = &diagram.blocks[idx];
    let of = |k: usize| units[block.inputs[k]];
    let first_known = || block.inputs.iter().find_map(|&input| units[input]);
    match &block.kind {
        Kind::Input { unit, .. } | Kind::Tunable { unit, .. } => Some(*unit),
        Kind::Constant(value) => Some(value.unit),
        Kind::Gain(by) => of(0).map(|unit| unit.times(by.unit)),
        Kind::Product { divides } => {
            let mut unit = Unit::NONE;
            for (k, &divides) in divides.iter().enumerate() {
                unit = if divides { unit.per(of(k)?) } else { unit.times(of(k)?) };
            }
            Some(unit)
        }
        Kind::Limit { low, high } => of(0).or(unit_if_nonzero(low)).or(unit_if_nonzero(high)),
        Kind::Sum { .. } | Kind::Min | Kind::Max | Kind::Abs | Kind::Smooth { .. } => first_known(),
        Kind::Sin | Kind::Cos | Kind::Less | Kind::And | Kind::Or | Kind::Not => Some(Unit::NONE),
        Kind::Switch => of(1).or(of(2)),
        Kind::Table { y, .. } => Some(y[0].unit),
        Kind::Delay { start, .. } => of(0).or(unit_if_nonzero(start)),
        Kind::Integrate { start, limits } => {
            let settings = limits.iter().flatten().chain([start]);
            let written = settings.filter_map(unit_if_nonzero).next();
            of(0).map(|unit| unit.times(Unit::SECOND)).or(written)
        }
        Kind::Slope => of(0).map(|unit| unit.per(Unit::SECOND)),
    }
}

/// A bare 0 fits any unit.
fn unit_if_nonzero(setting: &Setting) -> Option<Unit> {
    let plain_zero = setting.value == 0.0 && setting.unit == Unit::NONE;
    (!plain_zero).then_some(setting.unit)
}

fn infer_units(diagram: &Diagram) -> Vec<Unit> {
    let mut units: Vec<Option<Unit>> = vec![None; diagram.blocks.len()];
    loop {
        let mut changed = false;
        for idx in 0..units.len() {
            if units[idx].is_none() {
                units[idx] = unit_of(diagram, idx, &units);
                changed |= units[idx].is_some();
            }
        }
        if changed {
            continue;
        }
        // Underdetermined loop: make one state dimensionless and continue.
        let unknown = |idx: &usize| units[*idx].is_none();
        let remembers = |idx: &usize| !diagram.blocks[*idx].kind.has_direct_feedthrough();
        let memory = (0..units.len()).filter(unknown).find(remembers);
        match memory.or_else(|| (0..units.len()).find(unknown)) {
            Some(idx) => units[idx] = Some(Unit::NONE),
            None => return units.into_iter().flatten().collect(),
        }
    }
}

fn check_all_units(diagram: &Diagram, types: &[Type], problems: &mut Vec<Problem>) -> Vec<Unit> {
    let units = infer_units(diagram);
    for (idx, block) in diagram.blocks.iter().enumerate() {
        if types[idx] == Type::Number || matches!(block.kind, Kind::Less) {
            check_units(diagram, idx, &units, problems);
        }
    }
    for output in &diagram.outputs {
        if units[output.from] != output.unit && types[output.from] == Type::Number {
            let text = format!(
                "output {} is in {}, but {} is in {}",
                output.name, output.unit, diagram.blocks[output.from].name, units[output.from]
            );
            let mut found = problem(diagram, output.from, Mistake::Unit, text);
            found.line = output.line;
            problems.push(found);
        }
    }
    units
}

fn check_units(diagram: &Diagram, idx: usize, units: &[Unit], problems: &mut Vec<Problem>) {
    let block = &diagram.blocks[idx];
    let own = units[idx];
    let mut wrong = |blocks: Vec<usize>, text: String| {
        problems.push(Problem { mistake: Mistake::Unit, line: block.line, blocks, text });
    };
    let same_inputs: &[usize] = match block.kind {
        Kind::Sum { .. } | Kind::Min | Kind::Max | Kind::Less => &block.inputs,
        Kind::Switch => &block.inputs[1..],
        _ => &[],
    };
    for pair in same_inputs.windows(2) {
        if units[pair[0]] != units[pair[1]] {
            let text = format!(
                "{} mixes {} in {} with {} in {}",
                block.name,
                diagram.blocks[pair[0]].name,
                units[pair[0]],
                diagram.blocks[pair[1]].name,
                units[pair[1]]
            );
            wrong(vec![idx, pair[0], pair[1]], text);
        }
    }
    let input = |k: usize| units[block.inputs[k]];
    let setting = |name: &str, setting: &Setting, wanted: Unit| {
        let found = unit_if_nonzero(setting)?;
        (found != wanted)
            .then(|| format!("{name} of {} is in {found}, and it needs {wanted}", block.name))
    };
    let found: Vec<Option<String>> = match &block.kind {
        Kind::Limit { low, high } => {
            vec![setting("low", low, input(0)), setting("high", high, input(0))]
        }
        Kind::Table { x, .. } => vec![setting("x", &x[x.len() - 1], input(0))],
        Kind::Delay { start, .. } => {
            vec![setting("start", start, own), changed_in_loop(block, own, input(0))]
        }
        Kind::Integrate { start, limits } => {
            let mut found = vec![
                setting("start", start, own),
                changed_in_loop(block, own, input(0).times(Unit::SECOND)),
            ];
            if let Some([low, high]) = limits {
                found.extend([setting("low", low, own), setting("high", high, own)]);
            }
            found
        }
        Kind::Smooth { time } => vec![setting("time", time, Unit::SECOND)],
        Kind::Sin | Kind::Cos => vec![
            (input(0) != Unit::RADIAN)
                .then(|| format!("{} needs an angle in rad, and it gets {}", block.name, input(0))),
        ],
        _ => Vec::new(),
    };
    found.into_iter().flatten().for_each(|text| wrong(vec![idx], text));
}

fn changed_in_loop(block: &Block, own: Unit, back: Unit) -> Option<String> {
    (own != back).then(|| format!("{} is in {own}, but its loop brings back {back}", block.name))
}

fn order(diagram: &Diagram) -> Result<Vec<usize>, Problem> {
    let count = diagram.blocks.len();
    let mut waits_for = vec![0; count];
    let mut readers = vec![Vec::new(); count];
    for (idx, block) in diagram.blocks.iter().enumerate() {
        if block.kind.has_direct_feedthrough() {
            waits_for[idx] = block.inputs.len();
            block.inputs.iter().for_each(|&input| readers[input].push(idx));
        }
    }
    let mut ready: Vec<usize> = (0..count).rev().filter(|&idx| waits_for[idx] == 0).collect();
    let mut order = Vec::with_capacity(count);
    while let Some(idx) = pop_ready(diagram, &mut ready, order.last().copied()) {
        order.push(idx);
        for &reader in &readers[idx] {
            waits_for[reader] -= 1;
            if waits_for[reader] == 0 {
                ready.push(reader);
            }
        }
    }
    if order.len() == count { Ok(order) } else { Err(cycle(diagram, &waits_for)) }
}

/// Keeps blocks of one rate together so they share a single `if`.
fn pop_ready(diagram: &Diagram, ready: &mut Vec<usize>, previous: Option<usize>) -> Option<usize> {
    let every = previous.map(|idx| diagram.blocks[idx].every);
    let same = ready.iter().rposition(|&idx| Some(diagram.blocks[idx].every) == every);
    same.map(|k| ready.remove(k)).or_else(|| ready.pop())
}

/// Each remaining block waits on another remaining one, so following inputs must close a cycle.
fn cycle(diagram: &Diagram, waits_for: &[usize]) -> Problem {
    let stuck = |idx: usize| {
        let inputs = &diagram.blocks[idx].inputs;
        *inputs.iter().find(|&&input| waits_for[input] > 0).expect("a stuck block waits for one")
    };
    let mut path = vec![waits_for.iter().position(|&count| count > 0).expect("a block is left")];
    let start = loop {
        let next = stuck(path[path.len() - 1]);
        if let Some(start) = path.iter().position(|&idx| idx == next) {
            break start;
        }
        path.push(next);
    };
    let mut blocks = path.split_off(start);
    blocks.reverse();
    let names: Vec<&str> =
        blocks.iter().chain(&blocks[..1]).map(|&k| diagram.blocks[k].name.as_str()).collect();
    let text = format!(
        "{} wait for each other in the same tick. A delay in the loop fixes that",
        names.join(" > ")
    );
    Problem { mistake: Mistake::Loop, line: diagram.blocks[blocks[0]].line, blocks, text }
}
