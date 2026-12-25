use crate::units::Unit;

/// Value in SI units.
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
    /// `scale` converts to SI.
    Input {
        range: Range,
        scale: f64,
        unit: Unit,
    },
    Tunable {
        value: f64,
        range: Range,
        scale: f64,
        unit: Unit,
    },
    Constant(Setting),
    Gain(Setting),
    Sum {
        minus: Vec<bool>,
    },
    Product {
        divides: Vec<bool>,
    },
    Limit {
        low: Setting,
        high: Setting,
    },
    Min,
    Max,
    Abs,
    Sin,
    Cos,
    Less,
    And,
    Or,
    Not,
    /// inputs: condition, then, else
    Switch,
    /// Piecewise linear, constant outside.
    Table {
        x: Vec<Setting>,
        y: Vec<Setting>,
    },
    Delay {
        start: Setting,
        truth: bool,
    },
    Integrate {
        start: Setting,
        limits: Option<[Setting; 2]>,
    },
    /// First-order low-pass.
    Smooth {
        time: Setting,
    },
    Slope,
}

impl Kind {
    pub fn word(&self) -> &'static str {
        match self {
            Kind::Input { .. } => "input",
            Kind::Tunable { .. } => "tunable",
            Kind::Constant(_) => "constant",
            Kind::Gain(_) => "gain",
            Kind::Sum { .. } => "sum",
            Kind::Product { .. } => "product",
            Kind::Limit { .. } => "limit",
            Kind::Min => "smaller",
            Kind::Max => "larger",
            Kind::Abs => "size",
            Kind::Sin => "sine",
            Kind::Cos => "cosine",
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

    /// Blocks without feedthrough can break an algebraic loop.
    pub fn has_direct_feedthrough(&self) -> bool {
        !matches!(self, Kind::Delay { .. } | Kind::Integrate { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub name: String,
    pub kind: Kind,
    pub inputs: Vec<usize>,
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
