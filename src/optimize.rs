//! Bit-exact optimizations only. `x + 0 -> x` is missing on purpose, it breaks -0.

use std::collections::HashMap;

use crate::check::Type;
use crate::program::{Id, Op, Precision, Program};
use crate::ranges::{Interval, ranges};

pub fn optimize(program: &mut Program) {
    loop {
        let before = program.values.len();
        for improve in [fold_constants, remove_dead_clamps, merge_duplicates] {
            improve(program);
            program.remove_dead_code();
        }
        if program.values.len() == before {
            return;
        }
    }
}

enum Replacement {
    Op(Op),
    Same(Id),
}

fn rewrite(
    program: &mut Program,
    mut simplify: impl FnMut(&Program, Id, Op) -> Option<Replacement>,
) {
    let mut now: Vec<Id> = (0..program.values.len()).collect();
    for id in 0..program.values.len() {
        let op = program.values[id].op.with(|id| now[id]);
        program.values[id].op = op;
        match simplify(program, id, op) {
            Some(Replacement::Op(op)) => program.values[id].op = op,
            // Values at different rates change at different ticks.
            Some(Replacement::Same(other)) if can_replace(program, other, id) => now[id] = other,
            _ => {}
        }
    }
    program.states.iter_mut().for_each(|state| state.next = now[state.next]);
    program.outputs.iter_mut().for_each(|(_, id)| *id = now[*id]);
    program.blocks.iter_mut().for_each(|(_, id)| *id = now[*id]);
}

fn can_replace(program: &Program, other: Id, id: Id) -> bool {
    let (other, value) = (&program.values[other], &program.values[id]);
    other.every == value.every || other.op.is_const()
}

fn fold_constants(program: &mut Program) {
    rewrite(program, |program, _, op| {
        // A slow `not` holds its result, so it only mirrors its input at the same rate.
        let opposite = |id: Id| match program.values[id].op {
            Op::Not(inner) if program.values[inner].every == program.values[id].every => {
                Some(inner)
            }
            _ => None,
        };
        let fixed = |id: Id| program.values[id].op;
        if op.reads().next().is_some() && op.reads().all(|id| fixed(id).is_const()) {
            return Some(Replacement::Op(compute(op, fixed, program.precision)));
        }
        match op {
            Op::Mul(a, b) if fixed(b) == Op::Const(1.0) => Some(Replacement::Same(a)),
            Op::Mul(a, b) if fixed(a) == Op::Const(1.0) => Some(Replacement::Same(b)),
            Op::Div(a, b) if fixed(b) == Op::Const(1.0) => Some(Replacement::Same(a)),
            Op::Sub(a, b) if is_plain_zero(fixed(b)) => Some(Replacement::Same(a)),
            Op::And(a, b) | Op::Or(a, b) | Op::Min(a, b) | Op::Max(a, b) if a == b => {
                Some(Replacement::Same(a))
            }
            Op::Select(_, a, b) if a == b => Some(Replacement::Same(a)),
            Op::Select(when, a, b) => match fixed(when) {
                Op::Bool(true) => Some(Replacement::Same(a)),
                Op::Bool(false) => Some(Replacement::Same(b)),
                _ => opposite(when).map(|when| Replacement::Op(Op::Select(when, b, a))),
            },
            Op::Not(a) => opposite(a).map(Replacement::Same),
            _ => None,
        }
    });
}

/// x - 0 is x, but -0 - (-0) is +0.
fn is_plain_zero(op: Op) -> bool {
    matches!(op, Op::Const(value) if value.to_bits() == 0)
}

fn compute(op: Op, operand: impl Fn(Id) -> Op, precision: Precision) -> Op {
    let number = |id: Id| match operand(id) {
        Op::Const(value) => value,
        _ => unreachable!("the checks keep truths out of arithmetic"),
    };
    let truth = |id: Id| operand(id) == Op::Bool(true);
    let result = match op {
        Op::Add(a, b) => number(a) + number(b),
        Op::Sub(a, b) => number(a) - number(b),
        Op::Mul(a, b) => number(a) * number(b),
        Op::Div(a, b) => number(a) / number(b),
        Op::Min(a, b) => {
            if number(a) < number(b) {
                number(a)
            } else {
                number(b)
            }
        }
        Op::Max(a, b) => {
            if number(a) > number(b) {
                number(a)
            } else {
                number(b)
            }
        }
        Op::Abs(a) => number(a).abs(),
        Op::Floor(a) => number(a).floor(),
        Op::Lt(a, b) => return Op::Bool(number(a) < number(b)),
        Op::And(a, b) => return Op::Bool(truth(a) && truth(b)),
        Op::Or(a, b) => return Op::Bool(truth(a) || truth(b)),
        Op::Not(a) => return Op::Bool(!truth(a)),
        Op::Select(when, a, b) => return operand(if truth(when) { a } else { b }),
        Op::Const(_) | Op::Bool(_) | Op::Input(_) | Op::Tunable(_) | Op::State(_) => return op,
    };
    Op::Const(precision.round(result))
}

fn remove_dead_clamps(program: &mut Program) {
    let intervals = ranges(program);
    rewrite(program, |program, id, op| {
        let below = |a: Interval, b: Interval| a.high < b.low && !a.may_be_nan && !b.may_be_nan;
        let fixed = intervals[id].low == intervals[id].high && !intervals[id].may_be_nan;
        match op {
            Op::Min(a, b) if below(intervals[a], intervals[b]) => Some(Replacement::Same(a)),
            Op::Min(a, b) if intervals[a].low >= intervals[b].high => Some(Replacement::Same(b)),
            Op::Max(a, b) if below(intervals[b], intervals[a]) => Some(Replacement::Same(a)),
            Op::Max(a, b) if intervals[a].high <= intervals[b].low => Some(Replacement::Same(b)),
            Op::Bool(_) => None,
            _ if fixed && program.values[id].kind == Type::Bool => {
                Some(Replacement::Op(Op::Bool(intervals[id].low == 1.0)))
            }
            _ => None,
        }
    });
}

/// CSE for ops and states.
fn merge_duplicates(program: &mut Program) {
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
        (first != id).then_some(Replacement::Same(first))
    });
}

/// By bit pattern, so 0 and -0 stay distinct.
fn key(op: Op) -> [u64; 4] {
    let kind = match op {
        Op::Const(value) => return [0, value.to_bits(), 0, 0],
        Op::Bool(value) => return [1, u64::from(value), 0, 0],
        Op::Input(k) => return [2, k as u64, 0, 0],
        Op::Tunable(k) => return [3, k as u64, 0, 0],
        Op::State(k) => return [4, k as u64, 0, 0],
        Op::Add(..) => 5,
        Op::Sub(..) => 6,
        Op::Mul(..) => 7,
        Op::Div(..) => 8,
        Op::Min(..) => 9,
        Op::Max(..) => 10,
        Op::Abs(_) => 11,
        Op::Floor(_) => 12,
        Op::Lt(..) => 13,
        Op::And(..) => 14,
        Op::Or(..) => 15,
        Op::Not(_) => 16,
        Op::Select(..) => 17,
    };
    let mut key = [kind, 0, 0, 0];
    op.reads().zip(&mut key[1..]).for_each(|(id, idx)| *idx = id as u64);
    key
}
