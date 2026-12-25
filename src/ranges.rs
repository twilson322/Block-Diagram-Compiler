//! Works out how small and how large every value in a program can get, for all inputs and for as
//! long as it runs. The optimizer uses this, and so does the check for divisions by zero.

use crate::program::{Op, Program};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub low: f64,
    pub high: f64,
    /// Whether it could also be "not a number", such as infinity minus infinity.
    pub undefined: bool,
}

impl Span {
    pub fn new(low: f64, high: f64) -> Span {
        Span { low, high, undefined: false }
    }

    pub fn just(value: f64) -> Span {
        Span::new(value, value)
    }

    pub fn holds(&self, value: f64) -> bool {
        if value.is_nan() { self.undefined } else { (self.low..=self.high).contains(&value) }
    }

    fn join(self, other: Span) -> Span {
        Span {
            low: self.low.min(other.low),
            high: self.high.max(other.high),
            undefined: self.undefined || other.undefined,
        }
    }

    fn around(corners: &[f64], undefined: bool) -> Span {
        let defined = || corners.iter().copied().filter(|value| !value.is_nan());
        let all_defined = corners.iter().all(|value| !value.is_nan());
        let low = defined().fold(f64::INFINITY, f64::min);
        let high = defined().fold(f64::NEG_INFINITY, f64::max);
        if low > high || !all_defined {
            return Span { low: f64::NEG_INFINITY, high: f64::INFINITY, undefined: true };
        }
        Span { low, high, undefined }
    }
}

const NO: Span = Span { low: 0.0, high: 0.0, undefined: false };
const YES: Span = Span { low: 1.0, high: 1.0, undefined: false };
const MAYBE: Span = Span { low: 0.0, high: 1.0, undefined: false };

/// The range of every value. Memory is what makes this hard, because a value can feed back into
/// itself. The ranges of the states grow until another tick no longer changes them.
pub fn ranges(program: &Program) -> Vec<Span> {
    const PATIENCE: usize = 12; // ticks to follow exactly
    const GIVE_UP: usize = 60;
    let starts: Vec<Span> = program.states.iter().map(|state| Span::just(state.start)).collect();
    let mut states = starts.clone();
    let mut earlier = starts.clone();
    let after_tick = |spans: &[Span], k: usize| starts[k].join(spans[program.states[k].next]);
    for round in 0.. {
        let spans = one_tick(program, &states);
        let grown: Vec<Span> =
            states.iter().enumerate().map(|(k, state)| state.join(after_tick(&spans, k))).collect();
        if grown == states {
            break;
        }
        let next = (0..states.len())
            .map(|k| match round {
                _ if grown[k] == states[k] => states[k],
                ..PATIENCE => grown[k],
                PATIENCE..GIVE_UP => guess(earlier[k], states[k], grown[k], round - PATIENCE),
                _ => Span { low: f64::NEG_INFINITY, high: f64::INFINITY, undefined: true },
            })
            .collect();
        earlier = std::mem::replace(&mut states, next);
    }
    // One more tick from ranges that hold can only make them tighter.
    let spans = one_tick(program, &states);
    let tighter: Vec<Span> = (0..states.len()).map(|k| after_tick(&spans, k)).collect();
    one_tick(program, &tighter)
}

/// Guesses where a growing range is heading. A wrong guess does no harm, because a range only
/// counts once another tick stays inside of it.
fn guess(earlier: Span, now: Span, next: Span, round: usize) -> Span {
    let beyond = |end: f64| end.abs() * (1e-9 * 4_f64.powi(round as i32)) + f64::MIN_POSITIVE;
    let heading = |earlier: f64, now: f64, next: f64| {
        let slowdown = (next - now) / (now - earlier);
        let rest = (next - now) * slowdown / (1.0 - slowdown);
        // Steps that shrink by the same factor every time add up to a finite distance.
        if slowdown > 0.0 && slowdown < 1.0 { next + rest } else { next }
    };
    let low = heading(earlier.low, now.low, next.low);
    let high = heading(earlier.high, now.high, next.high);
    Span {
        low: if next.low < now.low { low - beyond(low) } else { now.low },
        high: if next.high > now.high { high + beyond(high) } else { now.high },
        undefined: next.undefined,
    }
}

fn one_tick(program: &Program, states: &[Span]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::with_capacity(program.values.len());
    for value in &program.values {
        let span = span_of(program, value.op, &spans, states);
        spans.push(span);
    }
    spans
}

/// Every operation rises or falls steadily with each operand, so its extremes are at the ends of
/// their ranges, rounding included.
fn span_of(program: &Program, op: Op, spans: &[Span], states: &[Span]) -> Span {
    let round = |value: f64| program.precision.round(value);
    let corners = |a: usize, b: usize, work: fn(f64, f64) -> f64| {
        let (a, b) = (spans[a], spans[b]);
        let ends = [(a.low, b.low), (a.low, b.high), (a.high, b.low), (a.high, b.high)];
        Span::around(&ends.map(|(a, b)| round(work(a, b))), a.undefined || b.undefined)
    };
    let pick = |a: usize, b: usize, choose: fn(f64, f64) -> f64| {
        let (a, b) = (spans[a], spans[b]);
        let picked = Span::new(choose(a.low, b.low), choose(a.high, b.high));
        // An undefined first operand leaves the second one.
        let picked = if a.undefined { picked.join(b) } else { picked };
        Span { undefined: b.undefined, ..picked }
    };
    match op {
        Op::Number(value) => Span { undefined: value.is_nan(), ..Span::just(value) },
        Op::Truth(value) => Span::just(f64::from(u8::from(value))),
        Op::Input(_) | Op::Tunable(_) => {
            Span { low: f64::NEG_INFINITY, high: f64::INFINITY, undefined: true }
        }
        Op::State(state) => states[state],
        Op::Add(a, b) => corners(a, b, |a, b| a + b),
        Op::Subtract(a, b) => corners(a, b, |a, b| a - b),
        Op::Multiply(a, b) => corners(a, b, |a, b| a * b),
        Op::Divide(_, b) if spans[b].low <= 0.0 && spans[b].high >= 0.0 => {
            Span { low: f64::NEG_INFINITY, high: f64::INFINITY, undefined: true }
        }
        Op::Divide(a, b) => corners(a, b, |a, b| a / b),
        Op::Smaller(a, b) => pick(a, b, f64::min),
        Op::Larger(a, b) => pick(a, b, f64::max),
        Op::Size(a) => {
            let Span { low, high, undefined } = spans[a];
            let least = if low <= 0.0 && high >= 0.0 { 0.0 } else { low.abs().min(high.abs()) };
            Span { low: least, high: low.abs().max(high.abs()), undefined }
        }
        Op::RoundDown(a) => {
            let Span { low, high, undefined } = spans[a];
            Span { low: low.floor(), high: high.floor(), undefined }
        }
        Op::Less(a, b) => {
            let (a, b) = (spans[a], spans[b]);
            if a.low >= b.high {
                NO
            } else if a.high < b.low && !a.undefined && !b.undefined {
                YES
            } else {
                MAYBE
            }
        }
        Op::And(a, b) => {
            Span::new(spans[a].low.min(spans[b].low), spans[a].high.min(spans[b].high))
        }
        Op::Or(a, b) => Span::new(spans[a].low.max(spans[b].low), spans[a].high.max(spans[b].high)),
        Op::Not(a) => Span::new(1.0 - spans[a].high, 1.0 - spans[a].low),
        Op::Choose(when, a, b) => match spans[when] {
            NO => spans[b],
            YES => spans[a],
            _ => spans[a].join(spans[b]),
        },
    }
}
