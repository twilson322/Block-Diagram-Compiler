//! The form between a diagram and its code: a list of simple operations, each of which reads the
//! results of earlier ones.

use crate::check::Type;
use crate::diagram::Range;

/// Points at an earlier operation.
pub type Id = usize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Number(f64),
    Truth(bool),
    Input(usize),
    Tunable(usize),
    State(usize),
    Add(Id, Id),
    Subtract(Id, Id),
    Multiply(Id, Id),
    Divide(Id, Id),
    /// `a < b ? a : b`, which is `b` if `a` is not a number.
    Smaller(Id, Id),
    /// `a > b ? a : b`, which is `b` if `a` is not a number.
    Larger(Id, Id),
    Size(Id),
    RoundDown(Id),
    Less(Id, Id),
    And(Id, Id),
    Or(Id, Id),
    Not(Id),
    Choose(Id, Id, Id),
}

impl Op {
    pub fn reads(&self) -> impl Iterator<Item = Id> + use<> {
        let (ids, count) = match *self {
            Op::Number(_) | Op::Truth(_) | Op::Input(_) | Op::Tunable(_) | Op::State(_) => {
                ([0; 3], 0)
            }
            Op::Size(a) | Op::RoundDown(a) | Op::Not(a) => ([a, 0, 0], 1),
            Op::Choose(a, b, c) => ([a, b, c], 3),
            Op::Add(a, b)
            | Op::Subtract(a, b)
            | Op::Multiply(a, b)
            | Op::Divide(a, b)
            | Op::Smaller(a, b)
            | Op::Larger(a, b)
            | Op::Less(a, b)
            | Op::And(a, b)
            | Op::Or(a, b) => ([a, b, 0], 2),
        };
        ids.into_iter().take(count)
    }

    /// The same operation on other operands.
    pub fn with(self, new: impl Fn(Id) -> Id) -> Op {
        match self {
            Op::Number(_) | Op::Truth(_) | Op::Input(_) | Op::Tunable(_) | Op::State(_) => self,
            Op::Add(a, b) => Op::Add(new(a), new(b)),
            Op::Subtract(a, b) => Op::Subtract(new(a), new(b)),
            Op::Multiply(a, b) => Op::Multiply(new(a), new(b)),
            Op::Divide(a, b) => Op::Divide(new(a), new(b)),
            Op::Smaller(a, b) => Op::Smaller(new(a), new(b)),
            Op::Larger(a, b) => Op::Larger(new(a), new(b)),
            Op::Size(a) => Op::Size(new(a)),
            Op::RoundDown(a) => Op::RoundDown(new(a)),
            Op::Less(a, b) => Op::Less(new(a), new(b)),
            Op::And(a, b) => Op::And(new(a), new(b)),
            Op::Or(a, b) => Op::Or(new(a), new(b)),
            Op::Not(a) => Op::Not(new(a)),
            Op::Choose(a, b, c) => Op::Choose(new(a), new(b), new(c)),
        }
    }

    /// Needs no work and gives the same answer wherever it stands in a tick.
    pub fn is_free(&self) -> bool {
        matches!(self, Op::Number(_) | Op::Truth(_) | Op::Input(_) | Op::Tunable(_))
    }

    pub fn is_fixed(&self) -> bool {
        matches!(self, Op::Number(_) | Op::Truth(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub op: Op,
    pub kind: Type,
    pub every: u32,
    /// The block that this operation belongs to.
    pub block: usize,
}

/// A number or a truth that the program remembers from one run of its block to the next.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub name: String,
    pub kind: Type,
    pub every: u32,
    pub start: f64,
    /// What it becomes at the end of the tick.
    pub next: Id,
    pub block: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    Single,
    Double,
}

impl Precision {
    /// The nearest number that this precision can hold. One operation done in double precision and
    /// rounded this way gives the same bits as the operation done in single precision.
    pub fn round(self, value: f64) -> f64 {
        match self {
            Precision::Single => f64::from(value as f32),
            Precision::Double => value,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    pub name: String,
    pub range: Range,
    pub start: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub name: String,
    pub precision: Precision,
    pub values: Vec<Value>,
    pub states: Vec<State>,
    pub inputs: Vec<Port>,
    pub tunables: Vec<Port>,
    pub outputs: Vec<(String, Id)>,
    /// The name of every block, and the operation that holds its result.
    pub blocks: Vec<(String, Id)>,
}

impl Program {
    /// Operations that cost time. Constants and plain reads do not.
    pub fn work(&self) -> usize {
        self.values.iter().filter(|value| !value.op.is_free()).count()
    }

    /// Drops every operation and state that no output depends on.
    pub fn sweep(&mut self) {
        let mut needed = vec![false; self.values.len()];
        let mut kept = vec![false; self.states.len()];
        let mut open: Vec<Id> = self.outputs.iter().map(|(_, id)| *id).collect();
        while let Some(id) = open.pop() {
            if std::mem::replace(&mut needed[id], true) {
                continue;
            }
            open.extend(self.values[id].op.reads());
            if let Op::State(state) = self.values[id].op
                && !std::mem::replace(&mut kept[state], true)
            {
                open.push(self.states[state].next);
            }
        }
        self.keep(&needed, &kept);
    }

    fn keep(&mut self, needed: &[bool], kept: &[bool]) {
        let renumber = |keep: &[bool]| -> Vec<usize> {
            let mut next = 0;
            keep.iter()
                .map(|&keep| {
                    next += usize::from(keep);
                    next.wrapping_sub(1)
                })
                .collect()
        };
        let (new_id, new_state) = (renumber(needed), renumber(kept));
        let mut flags = needed.iter();
        self.values.retain(|_| *flags.next().expect("one flag per value"));
        for value in &mut self.values {
            value.op = match value.op {
                Op::State(state) => Op::State(new_state[state]),
                op => op.with(|id| new_id[id]),
            };
        }
        let mut flags = kept.iter();
        self.states.retain(|_| *flags.next().expect("one flag per state"));
        self.states.iter_mut().for_each(|state| state.next = new_id[state.next]);
        self.outputs.iter_mut().for_each(|(_, id)| *id = new_id[*id]);
        self.blocks.retain(|(_, id)| needed[*id]);
        self.blocks.iter_mut().for_each(|(_, id)| *id = new_id[*id]);
    }
}
