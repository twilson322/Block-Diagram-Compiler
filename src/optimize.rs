//! Makes a program shorter without changing a single bit of what it computes. Rules that are only
//! true on paper, such as `x + 0 = x`, are left out, because they fail for negative zero.

use std::collections::HashMap;

use crate::check::Type;
use crate::program::{Id, Op, Precision, Program};
use crate::ranges::{Span, ranges};

pub fn optimize(program: &mut Program) {
    loop {
        let before = program.values.len();
        for improve in [settle_known, drop_idle_limits, share_repeats] {
            improve(program);
            program.sweep();
        }
        if program.values.len() == before {
            return;
        }
    }
}

/// Something simpler that an operation can become.
enum Simpler {
    Op(Op),
    Same(Id),
}

/// Goes through the program once. Later operations read the simpler versions of earlier ones.
fn rewrite(program: &mut Program, mut simplify: impl FnMut(&Program, Id, Op) -> Option<Simpler>) {
    let mut now: Vec<Id> = (0..program.values.len()).collect();
    for id in 0..program.values.len() {
        let op = program.values[id].op.with(|id| now[id]);
        program.values[id].op = op;
        match simplify(program, id, op) {
            Some(Simpler::Op(op)) => program.values[id].op = op,
            // A value that runs at another rate changes at other times, so it cannot stand in.
            Some(Simpler::Same(other)) if can_replace(program, other, id) => now[id] = other,
            _ => {}
        }
    }
    program.states.iter_mut().for_each(|state| state.next = now[state.next]);
    program.outputs.iter_mut().for_each(|(_, id)| *id = now[*id]);
    program.blocks.iter_mut().for_each(|(_, id)| *id = now[*id]);
}

fn can_replace(program: &Program, other: Id, id: Id) -> bool {
    let (other, value) = (&program.values[other], &program.values[id]);
    other.every == value.every || other.op.is_fixed()
}

/// Works out ahead of time whatever does not depend on an input.
fn settle_known(program: &mut Program) {
    rewrite(program, |program, _, op| {
        // A slow block holds its answer, so it is only the opposite of its input on its own ticks.
        let opposite = |id: Id| match program.values[id].op {
            Op::Not(inner) if program.values[inner].every == program.values[id].every => {
                Some(inner)
            }
            _ => None,
        };
        let fixed = |id: Id| program.values[id].op;
        if op.reads().next().is_some() && op.reads().all(|id| fixed(id).is_fixed()) {
            return Some(Simpler::Op(compute(op, fixed, program.precision)));
        }
        match op {
            Op::Multiply(a, b) if fixed(b) == Op::Number(1.0) => Some(Simpler::Same(a)),
            Op::Multiply(a, b) if fixed(a) == Op::Number(1.0) => Some(Simpler::Same(b)),
            Op::Divide(a, b) if fixed(b) == Op::Number(1.0) => Some(Simpler::Same(a)),
            Op::Subtract(a, b) if is_plain_zero(fixed(b)) => Some(Simpler::Same(a)),
            Op::And(a, b) | Op::Or(a, b) | Op::Smaller(a, b) | Op::Larger(a, b) if a == b => {
                Some(Simpler::Same(a))
            }
            Op::Choose(_, a, b) if a == b => Some(Simpler::Same(a)),
            Op::Choose(when, a, b) => match fixed(when) {
                Op::Truth(true) => Some(Simpler::Same(a)),
                Op::Truth(false) => Some(Simpler::Same(b)),
                _ => opposite(when).map(|when| Simpler::Op(Op::Choose(when, b, a))),
            },
            Op::Not(a) => opposite(a).map(Simpler::Same),
            _ => None,
        }
    });
}

/// `x - 0` is `x` for every `x`, but `x - (-0)` turns a negative zero into a positive one.
fn is_plain_zero(op: Op) -> bool {
    matches!(op, Op::Number(value) if value.to_bits() == 0)
}

fn compute(op: Op, operand: impl Fn(Id) -> Op, precision: Precision) -> Op {
    let number = |id: Id| match operand(id) {
        Op::Number(value) => value,
        _ => unreachable!("the checks keep truths out of arithmetic"),
    };
    let truth = |id: Id| operand(id) == Op::Truth(true);
    let result = match op {
        Op::Add(a, b) => number(a) + number(b),
        Op::Subtract(a, b) => number(a) - number(b),
        Op::Multiply(a, b) => number(a) * number(b),
        Op::Divide(a, b) => number(a) / number(b),
        Op::Smaller(a, b) => {
            if number(a) < number(b) {
                number(a)
            } else {
                number(b)
            }
        }
        Op::Larger(a, b) => {
            if number(a) > number(b) {
                number(a)
            } else {
                number(b)
            }
        }
        Op::Size(a) => number(a).abs(),
        Op::RoundDown(a) => number(a).floor(),
        Op::Less(a, b) => return Op::Truth(number(a) < number(b)),
        Op::And(a, b) => return Op::Truth(truth(a) && truth(b)),
        Op::Or(a, b) => return Op::Truth(truth(a) || truth(b)),
        Op::Not(a) => return Op::Truth(!truth(a)),
        Op::Choose(when, a, b) => return operand(if truth(when) { a } else { b }),
        Op::Number(_) | Op::Truth(_) | Op::Input(_) | Op::Tunable(_) | Op::State(_) => return op,
    };
    Op::Number(precision.round(result))
}

/// Takes out limits and choices that can never act.
fn drop_idle_limits(program: &mut Program) {
    let spans = ranges(program);
    rewrite(program, |program, id, op| {
        let below = |a: Span, b: Span| a.high < b.low && !a.undefined && !b.undefined;
        let fixed = spans[id].low == spans[id].high && !spans[id].undefined;
        match op {
            Op::Smaller(a, b) if below(spans[a], spans[b]) => Some(Simpler::Same(a)),
            Op::Smaller(a, b) if spans[a].low >= spans[b].high => Some(Simpler::Same(b)),
            Op::Larger(a, b) if below(spans[b], spans[a]) => Some(Simpler::Same(a)),
            Op::Larger(a, b) if spans[a].high <= spans[b].low => Some(Simpler::Same(b)),
            Op::Truth(_) => None,
            _ if fixed && program.values[id].kind == Type::Truth => {
                Some(Simpler::Op(Op::Truth(spans[id].low == 1.0)))
            }
            _ => None,
        }
    });
}

/// Lets equal operations share one result, and states that always agree share one place.
fn share_repeats(program: &mut Program) {
    let mut kept: HashMap<(Id, u64, u32), usize> = HashMap::new();
    let states = program.states.iter().enumerate();
    let same: Vec<usize> = states
        .map(|(k, state)| {
            *kept.entry((state.next, state.start.to_bits(), state.every)).or_insert(k)
        })
        .collect();
    for value in &mut program.values {
        if let Op::State(state) = &mut value.op {
            *state = same[*state];
        }
    }
    let mut seen: HashMap<([u64; 4], u32), Id> = HashMap::new();
    rewrite(program, |program, id, op| {
        let first = *seen.entry((key(op), program.values[id].every)).or_insert(id);
        (first != id).then_some(Simpler::Same(first))
    });
}

/// Tells operations apart by their bits, so 0 and -0 stay different.
fn key(op: Op) -> [u64; 4] {
    let kind = match op {
        Op::Number(value) => return [0, value.to_bits(), 0, 0],
        Op::Truth(value) => return [1, u64::from(value), 0, 0],
        Op::Input(k) => return [2, k as u64, 0, 0],
        Op::Tunable(k) => return [3, k as u64, 0, 0],
        Op::State(k) => return [4, k as u64, 0, 0],
        Op::Add(..) => 5,
        Op::Subtract(..) => 6,
        Op::Multiply(..) => 7,
        Op::Divide(..) => 8,
        Op::Smaller(..) => 9,
        Op::Larger(..) => 10,
        Op::Size(_) => 11,
        Op::RoundDown(_) => 12,
        Op::Less(..) => 13,
        Op::And(..) => 14,
        Op::Or(..) => 15,
        Op::Not(_) => 16,
        Op::Choose(..) => 17,
    };
    let mut key = [kind, 0, 0, 0];
    op.reads().zip(&mut key[1..]).for_each(|(id, place)| *place = id as u64);
    key
}
