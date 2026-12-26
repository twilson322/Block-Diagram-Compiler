//! Mutation testing: inject typical compiler bugs and see whether the fuzzer notices.

use crate::generate::Rng;
use crate::program::{Id, Op, Program};
use crate::ranges::{Interval, ranges};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutation {
    /// Swapped operands of `-` or `/`.
    SwappedSides,
    /// `<=` instead of `<`.
    LessOrEqual,
    /// Reassociated addition.
    OtherOrder,
    /// Delay without the delay.
    EarlyDelay,
    /// Ignored initial state.
    ForgottenStart,
    /// Ignored `every`.
    WrongRate,
    /// Clamp removed although it can act.
    LostLimit,
    /// `x + 0` folded to `x`, wrong for -0.
    PlusZero,
    /// Constant truncated to f32.
    ShortConstant,
    /// Two states swapped.
    WrongMemory,
}

pub const MUTATIONS: [(Mutation, &str); 10] = [
    (Mutation::SwappedSides, "Subtracts the wrong way around"),
    (Mutation::LessOrEqual, "Treats equal as less"),
    (Mutation::OtherOrder, "Adds in another order"),
    (Mutation::EarlyDelay, "Updates a delay too early"),
    (Mutation::ForgottenStart, "Forgets a start value"),
    (Mutation::WrongRate, "Runs a slow block too often"),
    (Mutation::LostLimit, "Removes a limit that is needed"),
    (Mutation::PlusZero, "Simplifies x + 0 to x"),
    (Mutation::ShortConstant, "Rounds a constant"),
    (Mutation::WrongMemory, "Mixes up two stored values"),
];

/// Returns false if the program has nothing to mutate.
pub fn mutate(program: &mut Program, bug: Mutation, rng: &mut Rng) -> bool {
    match bug {
        Mutation::ForgottenStart => {
            let places = fitting(program.states.len(), |k| program.states[k].start != 0.0);
            choose(&places, rng).map(|k| program.states[k].start = 0.0)
        }
        Mutation::WrongRate => {
            let places = fitting(program.states.len(), |k| program.states[k].every > 1);
            choose(&places, rng).map(|k| run_on_every_tick(program, program.states[k].block))
        }
        _ => {
            let intervals = ranges(program);
            let places = fitting(program.values.len(), |id| fits(program, &intervals, bug, id));
            choose(&places, rng).map(|id| change(program, bug, id))
        }
    }
    .is_some()
}

fn fitting(count: usize, fits: impl Fn(usize) -> bool) -> Vec<usize> {
    (0..count).filter(|&k| fits(k)).collect()
}

fn choose(places: &[usize], rng: &mut Rng) -> Option<usize> {
    (!places.is_empty()).then(|| *rng.pick(places))
}

fn run_on_every_tick(program: &mut Program, block: usize) {
    program.values.iter_mut().filter(|value| value.block == block).for_each(|v| v.every = 1);
    program.states.iter_mut().filter(|state| state.block == block).for_each(|s| s.every = 1);
}

fn fits(program: &Program, intervals: &[Interval], bug: Mutation, id: Id) -> bool {
    let op = |id: Id| program.values[id].op;
    match (bug, op(id)) {
        (Mutation::SwappedSides, Op::Sub(a, b) | Op::Div(a, b)) => a != b,
        (Mutation::LessOrEqual, Op::Lt(a, b)) => a != b,
        (Mutation::OtherOrder, Op::Add(a, _)) => matches!(op(a), Op::Add(..)),
        (Mutation::EarlyDelay, Op::State(k)) => program.states[k].next < id,
        // Only clamps that barely act, as if the interval analysis were slightly off.
        (Mutation::LostLimit, Op::Min(a, b)) => {
            let (reach, limit) = (intervals[a].high, intervals[b].high);
            op(b).is_const() && reach > limit && reach < limit + 1.0
        }
        (Mutation::PlusZero, Op::Add(_, b)) => op(b) == Op::Const(0.0),
        (Mutation::ShortConstant, Op::Const(value)) => f64::from(value as f32) != value,
        (Mutation::WrongMemory, Op::State(k)) => other_state(program, k).is_some(),
        _ => false,
    }
}

fn other_state(program: &Program, k: usize) -> Option<usize> {
    let kind = program.states[k].kind;
    fitting(program.states.len(), |other| other != k && program.states[other].kind == kind)
        .first()
        .copied()
}

fn change(program: &mut Program, bug: Mutation, id: Id) {
    let op = program.values[id].op;
    let changed = match (bug, op) {
        (Mutation::SwappedSides, Op::Sub(a, b)) => Op::Sub(b, a),
        (Mutation::SwappedSides, Op::Div(a, b)) => Op::Div(b, a),
        (Mutation::EarlyDelay, Op::State(k)) => program.values[program.states[k].next].op,
        (Mutation::LostLimit, Op::Min(a, _)) => Op::Min(a, a),
        (Mutation::PlusZero, Op::Add(a, b)) => Op::Sub(a, b), // x - 0 is always x
        (Mutation::ShortConstant, Op::Const(value)) => Op::Const(f64::from(value as f32)),
        (Mutation::WrongMemory, Op::State(k)) => Op::State(other_state(program, k).unwrap_or(k)),
        // a <= b is !(b < a)
        (Mutation::LessOrEqual, Op::Lt(a, b)) => return split(program, id, Op::Lt(b, a), Op::Not),
        // (a + b) + c -> a + (b + c)
        (Mutation::OtherOrder, Op::Add(sum, c)) => match program.values[sum].op {
            Op::Add(a, b) => return split(program, id, Op::Add(b, c), |rest| Op::Add(a, rest)),
            _ => op,
        },
        _ => op,
    };
    program.values[id].op = changed;
}

fn split(program: &mut Program, id: Id, first: Op, second: impl Fn(Id) -> Op) {
    let moved = |other: Id| if other >= id { other + 1 } else { other };
    let mut value = program.values[id].clone();
    program.values[id].op = second(id);
    // Everything from `id` on moves up by one.
    for (idx, later) in program.values.iter_mut().enumerate().skip(id) {
        if idx > id {
            later.op = later.op.with(moved);
        }
    }
    value.op = first;
    program.values.insert(id, value);
    program.states.iter_mut().for_each(|state| state.next = moved(state.next));
    program.outputs.iter_mut().for_each(|(_, output)| *output = moved(*output));
    program.blocks.iter_mut().for_each(|(_, result)| *result = moved(*result));
}
