//! Interval analysis over the lowered program. Used for dead clamp removal and for rejecting
//! possible divisions by zero.

use crate::program::{Op, Program};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub low: f64,
    pub high: f64,
    pub may_be_nan: bool,
}

impl Interval {
    pub fn new(low: f64, high: f64) -> Interval {
        Interval { low, high, may_be_nan: false }
    }

    pub fn point(value: f64) -> Interval {
        Interval::new(value, value)
    }

    pub fn contains(&self, value: f64) -> bool {
        if value.is_nan() { self.may_be_nan } else { (self.low..=self.high).contains(&value) }
    }

    fn join(self, other: Interval) -> Interval {
        Interval {
            low: self.low.min(other.low),
            high: self.high.max(other.high),
            may_be_nan: self.may_be_nan || other.may_be_nan,
        }
    }

    fn hull(endpoints: &[f64], may_be_nan: bool) -> Interval {
        let defined = || endpoints.iter().copied().filter(|value| !value.is_nan());
        let all_defined = endpoints.iter().all(|value| !value.is_nan());
        let low = defined().fold(f64::INFINITY, f64::min);
        let high = defined().fold(f64::NEG_INFINITY, f64::max);
        if low > high || !all_defined {
            return Interval { low: f64::NEG_INFINITY, high: f64::INFINITY, may_be_nan: true };
        }
        Interval { low, high, may_be_nan }
    }
}

const FALSE: Interval = Interval { low: 0.0, high: 0.0, may_be_nan: false };
const TRUE: Interval = Interval { low: 1.0, high: 1.0, may_be_nan: false };
const UNKNOWN: Interval = Interval { low: 0.0, high: 1.0, may_be_nan: false };

/// Fixpoint over the states: iterate exactly for a few rounds, then extrapolate, then give up.
pub fn ranges(program: &Program) -> Vec<Interval> {
    const EXACT_ROUNDS: usize = 12; // ticks to follow exactly
    const MAX_ROUNDS: usize = 60;
    let starts: Vec<Interval> =
        program.states.iter().map(|state| Interval::point(state.start)).collect();
    let mut states = starts.clone();
    let mut earlier = starts.clone();
    let after_tick =
        |intervals: &[Interval], k: usize| starts[k].join(intervals[program.states[k].next]);
    for round in 0.. {
        let intervals = step(program, &states);
        let grown: Vec<Interval> = states
            .iter()
            .enumerate()
            .map(|(k, state)| state.join(after_tick(&intervals, k)))
            .collect();
        if grown == states {
            break;
        }
        let next = (0..states.len())
            .map(|k| match round {
                _ if grown[k] == states[k] => states[k],
                ..EXACT_ROUNDS => grown[k],
                EXACT_ROUNDS..MAX_ROUNDS => {
                    extrapolate(earlier[k], states[k], grown[k], round - EXACT_ROUNDS)
                }
                _ => Interval { low: f64::NEG_INFINITY, high: f64::INFINITY, may_be_nan: true },
            })
            .collect();
        earlier = std::mem::replace(&mut states, next);
    }
    // The fixpoint is sound, so one more pass can only narrow it.
    let intervals = step(program, &states);
    let tighter: Vec<Interval> = (0..states.len()).map(|k| after_tick(&intervals, k)).collect();
    step(program, &tighter)
}

/// Widening by geometric extrapolation. Overshooting or undershooting is fine, the result is only
/// accepted once it is a fixpoint.
fn extrapolate(earlier: Interval, now: Interval, next: Interval, round: usize) -> Interval {
    let beyond = |end: f64| end.abs() * (1e-9 * 4_f64.powi(round as i32)) + f64::MIN_POSITIVE;
    let heading = |earlier: f64, now: f64, next: f64| {
        let slowdown = (next - now) / (now - earlier);
        let rest = (next - now) * slowdown / (1.0 - slowdown);
        // Limit of a geometric series.
        if slowdown > 0.0 && slowdown < 1.0 { next + rest } else { next }
    };
    let low = heading(earlier.low, now.low, next.low);
    let high = heading(earlier.high, now.high, next.high);
    Interval {
        low: if next.low < now.low { low - beyond(low) } else { now.low },
        high: if next.high > now.high { high + beyond(high) } else { now.high },
        may_be_nan: next.may_be_nan,
    }
}

fn step(program: &Program, states: &[Interval]) -> Vec<Interval> {
    let mut intervals: Vec<Interval> = Vec::with_capacity(program.values.len());
    for value in &program.values {
        let interval = interval_of(program, value.op, &intervals, states);
        intervals.push(interval);
    }
    intervals
}

/// All ops are monotonic in each operand (rounding too), so checking the endpoints is enough.
fn interval_of(program: &Program, op: Op, intervals: &[Interval], states: &[Interval]) -> Interval {
    let round = |value: f64| program.precision.round(value);
    let endpoints = |a: usize, b: usize, cost: fn(f64, f64) -> f64| {
        let (a, b) = (intervals[a], intervals[b]);
        let ends = [(a.low, b.low), (a.low, b.high), (a.high, b.low), (a.high, b.high)];
        Interval::hull(&ends.map(|(a, b)| round(cost(a, b))), a.may_be_nan || b.may_be_nan)
    };
    let pick = |a: usize, b: usize, choose: fn(f64, f64) -> f64| {
        let (a, b) = (intervals[a], intervals[b]);
        let picked = Interval::new(choose(a.low, b.low), choose(a.high, b.high));
        // min/max return the second operand when the first is NaN.
        let picked = if a.may_be_nan { picked.join(b) } else { picked };
        Interval { may_be_nan: b.may_be_nan, ..picked }
    };
    match op {
        Op::Const(value) => Interval { may_be_nan: value.is_nan(), ..Interval::point(value) },
        Op::Bool(value) => Interval::point(f64::from(u8::from(value))),
        Op::Input(_) | Op::Tunable(_) => {
            Interval { low: f64::NEG_INFINITY, high: f64::INFINITY, may_be_nan: true }
        }
        Op::State(state) => states[state],
        Op::Add(a, b) => endpoints(a, b, |a, b| a + b),
        Op::Sub(a, b) => endpoints(a, b, |a, b| a - b),
        Op::Mul(a, b) => endpoints(a, b, |a, b| a * b),
        Op::Div(_, b) if intervals[b].low <= 0.0 && intervals[b].high >= 0.0 => {
            Interval { low: f64::NEG_INFINITY, high: f64::INFINITY, may_be_nan: true }
        }
        Op::Div(a, b) => endpoints(a, b, |a, b| a / b),
        Op::Min(a, b) => pick(a, b, f64::min),
        Op::Max(a, b) => pick(a, b, f64::max),
        Op::Abs(a) => {
            let Interval { low, high, may_be_nan } = intervals[a];
            let least = if low <= 0.0 && high >= 0.0 { 0.0 } else { low.abs().min(high.abs()) };
            Interval { low: least, high: low.abs().max(high.abs()), may_be_nan }
        }
        Op::Floor(a) => {
            let Interval { low, high, may_be_nan } = intervals[a];
            Interval { low: low.floor(), high: high.floor(), may_be_nan }
        }
        Op::Lt(a, b) => {
            let (a, b) = (intervals[a], intervals[b]);
            if a.low >= b.high {
                FALSE
            } else if a.high < b.low && !a.may_be_nan && !b.may_be_nan {
                TRUE
            } else {
                UNKNOWN
            }
        }
        Op::And(a, b) => Interval::new(
            intervals[a].low.min(intervals[b].low),
            intervals[a].high.min(intervals[b].high),
        ),
        Op::Or(a, b) => Interval::new(
            intervals[a].low.max(intervals[b].low),
            intervals[a].high.max(intervals[b].high),
        ),
        Op::Not(a) => Interval::new(1.0 - intervals[a].high, 1.0 - intervals[a].low),
        Op::Select(when, a, b) => match intervals[when] {
            FALSE => intervals[b],
            TRUE => intervals[a],
            _ => intervals[a].join(intervals[b]),
        },
    }
}
