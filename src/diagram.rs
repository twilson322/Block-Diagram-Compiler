//! A block diagram as a graph: blocks, and the signals that connect them.

use crate::units::Unit;

/// A number in base units, as written in a setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    pub value: f64,
    pub unit: Unit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub low: f64,
    pub high: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A sensor value or a command. `scale` turns the outside unit into base units.
    Input {
        range: Range,
        scale: f64,
        unit: Unit,
    },
    /// A number that can still be tuned while the code runs.
    Tunable {
        value: f64,
        range: Range,
        scale: f64,
        unit: Unit,
    },
    Constant(Setting),
    Gain(Setting),
    /// Adds or subtracts, one sign per input.
    Sum {
        minus: Vec<bool>,
    },
    /// Multiplies or divides, one flag per input.
    Product {
        divides: Vec<bool>,
    },
    Limit {
        low: Setting,
        high: Setting,
    },
    Smaller,
    Larger,
    Size,
    Sine,
    Cosine,
    /// True while the first input is less than the second.
    Less,
    And,
    Or,
    Not,
    /// The second input while the first one is true, otherwise the third.
    Switch,
    /// Straight lines between points, and level outside of them.
    Table {
        x: Vec<Setting>,
        y: Vec<Setting>,
    },
    /// Gives out what came in on the tick before. A truth starts as `yes` or `no`.
    Delay {
        start: Setting,
        truth: bool,
    },
    Integrate {
        start: Setting,
        limits: Option<[Setting; 2]>,
    },
    /// Follows its input with a time constant, which takes noise out.
    Smooth {
        time: Setting,
    },
    Slope,
}

impl Kind {
    /// The word for this block in a diagram file.
    pub fn word(&self) -> &'static str {
        match self {
            Kind::Input { .. } => "input",
            Kind::Tunable { .. } => "tunable",
            Kind::Constant(_) => "constant",
            Kind::Gain(_) => "gain",
            Kind::Sum { .. } => "sum",
            Kind::Product { .. } => "product",
            Kind::Limit { .. } => "limit",
            Kind::Smaller => "smaller",
            Kind::Larger => "larger",
            Kind::Size => "size",
            Kind::Sine => "sine",
            Kind::Cosine => "cosine",
            Kind::Less => "less",
            Kind::And => "and",
            Kind::Or => "or",
            Kind::Not => "not",
            Kind::Switch => "switch",
            Kind::Table { .. } => "table",
            Kind::Delay { .. } => "delay",
            Kind::Integrate { .. } => "integrate",
            Kind::Smooth { .. } => "smooth",
            Kind::Slope => "slope",
        }
    }

    /// Whether the output depends on the input of the same tick. Blocks that only pass on what they
    /// remember can close a feedback loop.
    pub fn passes_through(&self) -> bool {
        !matches!(self, Kind::Delay { .. } | Kind::Integrate { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub name: String,
    pub kind: Kind,
    pub inputs: Vec<usize>,
    /// Runs on every n-th tick, and holds its output in between.
    pub every: u32,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub from: usize,
    pub scale: f64,
    pub unit: Unit,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagram {
    pub name: String,
    pub rate: f64, // ticks per second
    pub blocks: Vec<Block>,
    pub outputs: Vec<Output>,
}

impl Diagram {
    /// Seconds between two runs of a block.
    pub fn period(&self, block: usize) -> f64 {
        f64::from(self.blocks[block].every) / self.rate
    }

    pub fn inputs(&self) -> impl Iterator<Item = usize> {
        (0..self.blocks.len()).filter(|&k| matches!(self.blocks[k].kind, Kind::Input { .. }))
    }

    pub fn tunables(&self) -> impl Iterator<Item = usize> {
        (0..self.blocks.len()).filter(|&k| matches!(self.blocks[k].kind, Kind::Tunable { .. }))
    }
}

/// A mistake in a diagram, in words that say what to change.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub mistake: Mistake,
    pub line: usize,
    pub blocks: Vec<usize>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mistake {
    Writing,
    Name,
    Wiring,
    Unit,
    Loop,
    Zero,
}
