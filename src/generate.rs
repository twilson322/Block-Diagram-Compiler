//! Makes up random diagrams that are correct by construction, to test the compiler with.

use std::fmt::Write;

use crate::units::Unit;

/// A small random number generator (xorshift64*), so every test can be repeated from its seed.
#[derive(Clone, Debug)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, count: usize) -> usize {
        (((self.next() >> 32) * count as u64) >> 32) as usize
    }

    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }

    pub fn chance(&mut self, share: f64) -> bool {
        self.between(0.0, 1.0) < share
    }

    pub fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len())]
    }
}

const UNITS: [&str; 6] = ["1", "m", "rad", "m/s", "s", "N"];
/// Units grow with every product, and nobody uses m^9.
const LARGEST_UNIT: u32 = 6;

#[derive(Clone, Debug)]
struct Signal {
    name: String,
    unit: Option<Unit>, // none for a truth
}

struct Writer {
    dice: Dice,
    text: String,
    signals: Vec<Signal>,
    /// Memory blocks whose input is chosen at the end, so that it can come from later blocks.
    open: Vec<(usize, String)>, // the place of its line's input, and what kind of signal it needs
    slow: u32,
}

/// Writes a diagram with about this many blocks.
pub fn random_diagram(seed: u64, size: usize) -> String {
    let mut dice = Dice::new(seed);
    let slow = *dice.pick(&[2, 3, 5, 8]);
    let mut writer =
        Writer { dice, text: String::new(), signals: Vec::new(), open: Vec::new(), slow };
    writer.text = format!("diagram random_{seed}\nrate 100 Hz\n");
    for k in 0..1 + writer.dice.below(4) {
        writer.input(k);
    }
    if writer.dice.chance(0.5) {
        writer.tunable();
    }
    while writer.signals.len() < size {
        writer.block();
    }
    writer.close_loops();
    writer.outputs();
    writer.text
}

impl Writer {
    fn declare(&mut self, name: String, unit: Option<Unit>) {
        self.signals.push(Signal { name, unit });
    }

    fn value(&mut self) -> f64 {
        // Special numbers find mistakes that ordinary ones miss.
        if self.dice.chance(0.25) {
            return *self.dice.pick(&[0.0, 1.0, -1.0, 2.0, 0.5, -0.0]);
        }
        (self.dice.between(-4.0, 4.0) * 1000.0).round() / 1000.0
    }

    fn input(&mut self, k: usize) {
        let unit = *self.dice.pick(&UNITS);
        let (low, high) = (self.dice.between(-10.0, 0.0), self.dice.between(0.0, 10.0));
        let _ = writeln!(self.text, "input u{k} [{unit}] from {low:.2} to {high:.2}");
        self.declare(format!("u{k}"), Some(parsed(unit)));
    }

    fn tunable(&mut self) {
        let unit = *self.dice.pick(&UNITS);
        let value = self.dice.between(0.5, 2.0);
        let _ = writeln!(self.text, "tunable knob = {value:.3} [{unit}] from 0.5 to 2");
        self.declare("knob".into(), Some(parsed(unit)));
    }

    /// A signal of the wanted kind. If there is none yet, it makes one.
    fn find(&mut self, fits: impl Fn(&Signal) -> bool) -> Option<Signal> {
        let recent = self.signals.len().saturating_sub(12);
        let near: Vec<&Signal> = self.signals[recent..].iter().filter(|s| fits(s)).collect();
        let all: Vec<&Signal> = self.signals.iter().filter(|s| fits(s)).collect();
        let list = if near.is_empty() || self.dice.chance(0.2) { all } else { near };
        (!list.is_empty()).then(|| (*self.dice.pick(&list)).clone())
    }

    fn number(&mut self) -> Signal {
        self.find(|signal| signal.unit.is_some()).expect("there is always an input")
    }

    fn like(&mut self, unit: Unit) -> Signal {
        self.find(|signal| signal.unit == Some(unit)).expect("the signal itself fits")
    }

    fn truth(&mut self) -> Option<Signal> {
        self.find(|signal| signal.unit.is_none())
    }

    fn block(&mut self) {
        let name = format!("b{}", self.signals.len());
        let a = self.number();
        let unit = a.unit.expect("numbers have a unit");
        let every =
            if self.dice.chance(0.25) { format!(" every={}", self.slow) } else { "".into() };
        let bracket = format!("[{}]", written(unit));
        let (kind, result) = match self.dice.below(22) {
            0 => {
                let unit = *self.dice.pick(&UNITS);
                (format!("constant value={:?}[{unit}]", self.value()), Some(parsed(unit)))
            }
            1 | 2 => (format!("gain {} by={:?}", a.name, self.value()), Some(unit)),
            3..=5 => (self.sum(&a, unit), Some(unit)),
            6 | 7 => self.product(&a, unit),
            8 => {
                let (one, other) = (self.value(), self.value());
                let (low, high) = (one.min(other), one.max(other));
                (
                    format!("limit {} low={low:?}{bracket} high={high:?}{bracket}", a.name),
                    Some(unit),
                )
            }
            9 | 10 => {
                let word = *self.dice.pick(&["smaller", "larger"]);
                (format!("{word} {} {}", a.name, self.like(unit).name), Some(unit))
            }
            11 => (format!("size {}", a.name), Some(unit)),
            12 => match self.find(|signal| signal.unit == Some(Unit::RADIAN)) {
                Some(angle) => {
                    let word = *self.dice.pick(&["sine", "cosine"]);
                    (format!("{word} {}", angle.name), Some(Unit::NONE))
                }
                None => return,
            },
            13 | 14 => (format!("less {} {}", a.name, self.like(unit).name), None),
            15 => match (self.truth(), self.truth()) {
                (Some(one), Some(other)) => match self.dice.below(3) {
                    0 => (format!("and {} {}", one.name, other.name), None),
                    1 => (format!("or {} {}", one.name, other.name), None),
                    _ => (format!("not {}", one.name), None),
                },
                _ => return,
            },
            16 => match self.truth() {
                Some(when) => {
                    let other = self.like(unit);
                    (format!("switch {} {} {}", when.name, a.name, other.name), Some(unit))
                }
                None => return,
            },
            17 => (self.table(&a, &bracket), Some(unit)),
            18 => return self.memory(name, unit, &every),
            19 => return self.integrator(name, unit, &every),
            20 => (
                format!("smooth {} time={:.3}[s]", a.name, self.dice.between(0.01, 1.0)),
                Some(unit),
            ),
            _ if unit.per(Unit::SECOND).degree() > LARGEST_UNIT => return,
            _ => (format!("slope {}", a.name), Some(unit.per(Unit::SECOND))),
        };
        let _ = writeln!(self.text, "{name} = {kind}{every}");
        self.declare(name, result);
    }

    fn sum(&mut self, a: &Signal, unit: Unit) -> String {
        let mut text = format!("sum {}{}", self.dice.pick(&["+", "-", ""]), a.name);
        for _ in 0..1 + self.dice.below(3) {
            let next = self.like(unit);
            let _ = write!(text, " {}{}", self.dice.pick(&["+", "-"]), next.name);
        }
        text
    }

    /// Divides only behind a limit, because anything else could be zero.
    fn product(&mut self, a: &Signal, unit: Unit) -> (String, Option<Unit>) {
        if self.dice.chance(0.3) {
            let k = self.signals.len();
            let plain = self.find(|signal| signal.unit == Some(Unit::NONE));
            if let Some(plain) = plain {
                let _ = writeln!(self.text, "q{k} = limit {} low=0.5 high=50", plain.name);
                return (format!("product {} /q{k}", a.name), Some(unit));
            }
        }
        let b = self.number();
        let unit = unit.times(b.unit.expect("numbers have a unit"));
        if unit.degree() > LARGEST_UNIT {
            return (format!("gain {} by={:?}", a.name, self.value()), a.unit);
        }
        (format!("product {} *{}", a.name, b.name), Some(unit))
    }

    fn table(&mut self, a: &Signal, bracket: &str) -> String {
        let count = 2 + self.dice.below(4);
        let mut x = self.dice.between(-4.0, 0.0);
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for _ in 0..count {
            xs.push(format!("{x:.2}"));
            ys.push(format!("{:?}", self.value()));
            x += self.dice.between(0.1, 3.0);
        }
        format!("table {} x={}{bracket} y={}{bracket}", a.name, xs.join(","), ys.join(","))
    }

    fn memory(&mut self, name: String, unit: Unit, every: &str) {
        // A slow truth or number, whose input may come from any later block.
        let truth =
            self.dice.chance(0.2) && self.signals.iter().any(|signal| signal.unit.is_none());
        let start =
            if truth { "no".into() } else { format!("{:?}[{}]", self.value(), written(unit)) };
        let _ = write!(self.text, "{name} = delay ");
        self.open.push((self.text.len(), if truth { "truth".into() } else { written(unit) }));
        let _ = writeln!(self.text, " start={start}{every}");
        self.declare(name, (!truth).then_some(unit));
    }

    fn integrator(&mut self, name: String, unit: Unit, every: &str) {
        let result = unit.times(Unit::SECOND);
        if result.degree() > LARGEST_UNIT {
            return;
        }
        let bracket = format!("[{}]", written(result));
        let limits = if self.dice.chance(0.7) {
            format!(
                " low=-{:.2}{bracket} high={:.2}{bracket}",
                self.dice.between(0.1, 5.0),
                self.dice.between(0.1, 5.0)
            )
        } else {
            String::new()
        };
        let _ = write!(self.text, "{name} = integrate ");
        self.open.push((self.text.len(), written(unit)));
        let _ = writeln!(self.text, " start=0{bracket}{limits}{every}");
        self.declare(name, Some(result));
    }

    fn close_loops(&mut self) {
        for (place, wanted) in std::mem::take(&mut self.open).into_iter().rev() {
            let unit = (wanted != "truth").then(|| parsed(&wanted));
            let source =
                self.find(|signal| signal.unit == unit).expect("it had one when it opened");
            self.text.insert_str(place, &source.name);
        }
    }

    fn outputs(&mut self) {
        for k in 0..1 + self.dice.below(3) {
            let from = self.number();
            let unit = written(from.unit.expect("numbers have a unit"));
            let _ = writeln!(self.text, "output y{k} [{unit}] = {}", from.name);
        }
    }
}

fn parsed(unit: &str) -> Unit {
    Unit::parse(unit).expect("the generator writes units that exist").1
}

fn written(unit: Unit) -> String {
    if unit == Unit::NONE { "1".into() } else { unit.to_string() }
}
