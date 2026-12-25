//! Physical units. A unit is a product of powers of six base units, so two signals can be compared
//! whatever names their units were written with.

use std::fmt;

const BASES: [&str; 6] = ["kg", "m", "s", "A", "K", "rad"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unit([i8; 6]);

/// Every name that may appear between brackets: its size in base units, and their powers.
const NAMES: [(&str, f64, [i8; 6]); 22] = [
    ("1", 1.0, [0, 0, 0, 0, 0, 0]),
    ("kg", 1.0, [1, 0, 0, 0, 0, 0]),
    ("g", 1e-3, [1, 0, 0, 0, 0, 0]),
    ("m", 1.0, [0, 1, 0, 0, 0, 0]),
    ("cm", 1e-2, [0, 1, 0, 0, 0, 0]),
    ("mm", 1e-3, [0, 1, 0, 0, 0, 0]),
    ("km", 1e3, [0, 1, 0, 0, 0, 0]),
    ("s", 1.0, [0, 0, 1, 0, 0, 0]),
    ("ms", 1e-3, [0, 0, 1, 0, 0, 0]),
    ("h", 3600.0, [0, 0, 1, 0, 0, 0]),
    ("Hz", 1.0, [0, 0, -1, 0, 0, 0]),
    ("A", 1.0, [0, 0, 0, 1, 0, 0]),
    ("mA", 1e-3, [0, 0, 0, 1, 0, 0]),
    ("K", 1.0, [0, 0, 0, 0, 1, 0]),
    ("rad", 1.0, [0, 0, 0, 0, 0, 1]),
    ("deg", std::f64::consts::PI / 180.0, [0, 0, 0, 0, 0, 1]),
    ("rpm", std::f64::consts::PI / 30.0, [0, 0, -1, 0, 0, 1]),
    ("N", 1.0, [1, 1, -2, 0, 0, 0]),
    ("J", 1.0, [1, 2, -2, 0, 0, 0]),
    ("W", 1.0, [1, 2, -3, 0, 0, 0]),
    ("V", 1.0, [1, 2, -3, -1, 0, 0]),
    ("ohm", 1.0, [1, 2, -3, -2, 0, 0]),
];

impl Unit {
    pub const NONE: Unit = Unit([0; 6]);
    pub const SECOND: Unit = Unit([0, 0, 1, 0, 0, 0]);
    pub const RADIAN: Unit = Unit([0, 0, 0, 0, 0, 1]);

    pub fn times(self, other: Unit) -> Unit {
        Unit(std::array::from_fn(|k| self.0[k].saturating_add(other.0[k])))
    }

    pub fn per(self, other: Unit) -> Unit {
        Unit(std::array::from_fn(|k| self.0[k].saturating_sub(other.0[k])))
    }

    /// How many base units are multiplied and divided in total.
    pub fn degree(self) -> u32 {
        self.0.iter().map(|power| u32::from(power.unsigned_abs())).sum()
    }

    /// Reads a unit such as `N*m/rad` or `m/s^2`, and how many base units it stands for.
    pub fn parse(text: &str) -> Result<(f64, Unit), String> {
        let mut size = 1.0;
        let mut unit = Unit::NONE;
        let mut divides = false;
        let mut rest = text;
        loop {
            let end = rest.find(['*', '/']).unwrap_or(rest.len());
            let (name, power) = match rest[..end].split_once('^') {
                Some((name, power)) => {
                    (name, power.parse::<i8>().ok().filter(|power| (1..=9).contains(power)))
                }
                None => (&rest[..end], Some(1)),
            };
            let known = NAMES.iter().find(|(known, _, _)| *known == name);
            let (Some((_, scale, powers)), Some(power)) = (known, power) else {
                return Err(format!("\"{}\" is not a unit that I know", &rest[..end]));
            };
            for _ in 0..power {
                let factor = Unit(*powers);
                size = if divides { size / scale } else { size * scale };
                unit = if divides { unit.per(factor) } else { unit.times(factor) };
            }
            if end == rest.len() {
                return Ok((size, unit));
            }
            divides = &rest[end..=end] == "/";
            rest = &rest[end + 1..];
        }
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        if *self == Unit::NONE {
            return out.write_str("no unit");
        }
        let single =
            NAMES.iter().skip(1).find(|(_, size, powers)| *size == 1.0 && *powers == self.0);
        if let Some((name, _, _)) = single {
            return out.write_str(name);
        }
        let side = |sign: i8| -> Vec<String> {
            let powers = BASES.iter().zip(self.0).filter(|(_, power)| power * sign > 0);
            powers
                .map(|(base, power)| match power * sign {
                    1 => (*base).to_string(),
                    power => format!("{base}^{power}"),
                })
                .collect()
        };
        let (above, below) = (side(1), side(-1));
        out.write_str(&if above.is_empty() { "1".to_string() } else { above.join("*") })?;
        below.iter().try_for_each(|factor| write!(out, "/{factor}"))
    }
}
