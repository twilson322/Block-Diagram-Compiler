//! SSA intermediate representation.

use crate::check::Type;
use crate::diagram::Range;

/// Index into `Program::values`.
pub type Id = usize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Const(f64),
    Bool(bool),
    Input(usize),
    Tunable(usize),
    State(usize),
    Add(Id, Id),
    Sub(Id, Id),
    Mul(Id, Id),
    Div(Id, Id),
    /// `a < b ? a : b`, so NaN in `a` gives `b`.
    Min(Id, Id),
    /// `a > b ? a : b`, so NaN in `a` gives `b`.
    Max(Id, Id),
    Abs(Id),
    Floor(Id),
    Lt(Id, Id),
    And(Id, Id),
    Or(Id, Id),
    Not(Id),
    Select(Id, Id, Id),
}

impl Op {
    pub fn reads(&self) -> impl Iterator<Item = Id> + use<> {
        let (ids, count) = match *self {
            Op::Const(_) | Op::Bool(_) | Op::Input(_) | Op::Tunable(_) | Op::State(_) => {
                ([0; 3], 0)
            }
            Op::Abs(a) | Op::Floor(a) | Op::Not(a) => ([a, 0, 0], 1),
            Op::Select(a, b, c) => ([a, b, c], 3),
            Op::Add(a, b)
            | Op::Sub(a, b)
            | Op::Mul(a, b)
            | Op::Div(a, b)
            | Op::Min(a, b)
            | Op::Max(a, b)
            | Op::Lt(a, b)
            | Op::And(a, b)
            | Op::Or(a, b) => ([a, b, 0], 2),
        };
        ids.into_iter().take(count)
    }

    pub fn with(self, new: impl Fn(Id) -> Id) -> Op {
        match self {
            Op::Const(_) | Op::Bool(_) | Op::Input(_) | Op::Tunable(_) | Op::State(_) => self,
            Op::Add(a, b) => Op::Add(new(a), new(b)),
            Op::Sub(a, b) => Op::Sub(new(a), new(b)),
            Op::Mul(a, b) => Op::Mul(new(a), new(b)),
            Op::Div(a, b) => Op::Div(new(a), new(b)),
            Op::Min(a, b) => Op::Min(new(a), new(b)),
            Op::Max(a, b) => Op::Max(new(a), new(b)),
            Op::Abs(a) => Op::Abs(new(a)),
            Op::Floor(a) => Op::Floor(new(a)),
            Op::Lt(a, b) => Op::Lt(new(a), new(b)),
            Op::And(a, b) => Op::And(new(a), new(b)),
            Op::Or(a, b) => Op::Or(new(a), new(b)),
            Op::Not(a) => Op::Not(new(a)),
            Op::Select(a, b, c) => Op::Select(new(a), new(b), new(c)),
        }
    }

    pub fn is_leaf(&self) -> bool {
        matches!(self, Op::Const(_) | Op::Bool(_) | Op::Input(_) | Op::Tunable(_))
    }

    pub fn is_const(&self) -> bool {
        matches!(self, Op::Const(_) | Op::Bool(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub op: Op,
    pub kind: Type,
    pub every: u32,
    pub block: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub name: String,
    pub kind: Type,
    pub every: u32,
    pub start: f64,
    pub next: Id,
    pub block: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    Single,
    Double,
}

impl Precision {
    /// Computing in f64 and rounding once per op gives the same bits as f32 arithmetic.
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
    pub blocks: Vec<(String, Id)>,
}

impl Program {
    /// Ops that cost time, so no constants or loads.
    pub fn cost(&self) -> usize {
        self.values.iter().filter(|value| !value.op.is_leaf()).count()
    }

    pub fn remove_dead_code(&mut self) {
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
