//! Plants the kinds of bugs that compilers have, one at a time, to find out whether the tests would
//! notice them.

use crate::generate::Dice;
use crate::program::{Id, Op, Program};
use crate::ranges::{Span, ranges};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bug {
    /// Subtracts or divides the wrong way around.
    SwappedSides,
    /// Tests for less or equal where the diagram says less.
    LessOrEqual,
    /// Adds three numbers in another order, which changes the last digits.
    OtherOrder,
    /// Gives a delay the value of this tick.
    EarlyDelay,
    /// Starts a memory at zero.
    ForgottenStart,
    /// Runs a slow block as often as the others.
    WrongRate,
    /// Takes out a limit that looks as if it never acted.
    LostLimit,
    /// Treats x + 0 as x, which is wrong for negative zero.
    PlusZero,
    /// Rounds a constant to single precision.
    ShortConstant,
    /// Mixes up two memories.
    WrongMemory,
}

pub const BUGS: [(Bug, &str); 10] = [
    (Bug::SwappedSides, "Subtracts the wrong way around"),
    (Bug::LessOrEqual, "Treats equal as less"),
    (Bug::OtherOrder, "Adds in another order"),
    (Bug::EarlyDelay, "Updates a delay too early"),
    (Bug::ForgottenStart, "Forgets a start value"),
    (Bug::WrongRate, "Runs a slow block too often"),
    (Bug::LostLimit, "Removes a limit that is needed"),
    (Bug::PlusZero, "Simplifies x + 0 to x"),
    (Bug::ShortConstant, "Rounds a constant"),
    (Bug::WrongMemory, "Mixes up two memories"),
];

/// Changes one fitting place in the program. Returns false if there is none.
pub fn plant(program: &mut Program, bug: Bug, dice: &mut Dice) -> bool {
    match bug {
        Bug::ForgottenStart => {
            let places = fitting(program.states.len(), |k| program.states[k].start != 0.0);
            choose(&places, dice).map(|k| program.states[k].start = 0.0)
        }
        Bug::WrongRate => {
            let places = fitting(program.states.len(), |k| program.states[k].every > 1);
            choose(&places, dice).map(|k| run_on_every_tick(program, program.states[k].block))
        }
        _ => {
            let spans = ranges(program);
            let places = fitting(program.values.len(), |id| fits(program, &spans, bug, id));
            choose(&places, dice).map(|id| change(program, bug, id))
        }
    }
    .is_some()
}

fn fitting(count: usize, fits: impl Fn(usize) -> bool) -> Vec<usize> {
    (0..count).filter(|&k| fits(k)).collect()
}

fn choose(places: &[usize], dice: &mut Dice) -> Option<usize> {
    (!places.is_empty()).then(|| *dice.pick(places))
}

fn run_on_every_tick(program: &mut Program, block: usize) {
    program.values.iter_mut().filter(|value| value.block == block).for_each(|v| v.every = 1);
    program.states.iter_mut().filter(|state| state.block == block).for_each(|s| s.every = 1);
}

fn fits(program: &Program, spans: &[Span], bug: Bug, id: Id) -> bool {
    let op = |id: Id| program.values[id].op;
    match (bug, op(id)) {
        (Bug::SwappedSides, Op::Subtract(a, b) | Op::Divide(a, b)) => a != b,
        (Bug::LessOrEqual, Op::Less(a, b)) => a != b,
        (Bug::OtherOrder, Op::Add(a, _)) => matches!(op(a), Op::Add(..)),
        (Bug::EarlyDelay, Op::State(k)) => program.states[k].next < id,
        // Only limits that act a little, as if a proof about ranges were slightly wrong.
        (Bug::LostLimit, Op::Smaller(a, b)) => {
            let (reach, limit) = (spans[a].high, spans[b].high);
            op(b).is_fixed() && reach > limit && reach < limit + 1.0
        }
        (Bug::PlusZero, Op::Add(_, b)) => op(b) == Op::Number(0.0),
        (Bug::ShortConstant, Op::Number(value)) => f64::from(value as f32) != value,
        (Bug::WrongMemory, Op::State(k)) => other_state(program, k).is_some(),
        _ => false,
    }
}

fn other_state(program: &Program, k: usize) -> Option<usize> {
    let kind = program.states[k].kind;
    fitting(program.states.len(), |other| other != k && program.states[other].kind == kind)
        .first()
        .copied()
}

fn change(program: &mut Program, bug: Bug, id: Id) {
    let op = program.values[id].op;
    let changed = match (bug, op) {
        (Bug::SwappedSides, Op::Subtract(a, b)) => Op::Subtract(b, a),
        (Bug::SwappedSides, Op::Divide(a, b)) => Op::Divide(b, a),
        (Bug::EarlyDelay, Op::State(k)) => program.values[program.states[k].next].op,
        (Bug::LostLimit, Op::Smaller(a, _)) => Op::Smaller(a, a),
        (Bug::PlusZero, Op::Add(a, b)) => Op::Subtract(a, b), // x - 0 is always x
        (Bug::ShortConstant, Op::Number(value)) => Op::Number(f64::from(value as f32)),
        (Bug::WrongMemory, Op::State(k)) => Op::State(other_state(program, k).unwrap_or(k)),
        // Not (b < a) is the same as a <= b.
        (Bug::LessOrEqual, Op::Less(a, b)) => return split(program, id, Op::Less(b, a), Op::Not),
        // (a + b) + c becomes a + (b + c).
        (Bug::OtherOrder, Op::Add(sum, c)) => match program.values[sum].op {
            Op::Add(a, b) => return split(program, id, Op::Add(b, c), |rest| Op::Add(a, rest)),
            _ => op,
        },
        _ => op,
    };
    program.values[id].op = changed;
}

/// Replaces one operation by two, of which the second reads the first.
fn split(program: &mut Program, id: Id, first: Op, second: impl Fn(Id) -> Op) {
    let moved = |other: Id| if other >= id { other + 1 } else { other };
    let mut value = program.values[id].clone();
    program.values[id].op = second(id);
    // The new operation goes in at `id`, so everything from there on moves up by one.
    for (place, later) in program.values.iter_mut().enumerate().skip(id) {
        if place > id {
            later.op = later.op.with(moved);
        }
    }
    value.op = first;
    program.values.insert(id, value);
    program.states.iter_mut().for_each(|state| state.next = moved(state.next));
    program.outputs.iter_mut().for_each(|(_, output)| *output = moved(*output));
    program.blocks.iter_mut().for_each(|(_, result)| *result = moved(*result));
}
