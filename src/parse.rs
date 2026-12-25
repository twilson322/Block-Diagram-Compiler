//! Reads a diagram file. Every line declares one input, tunable number, block or output.

use std::collections::HashMap;

use crate::diagram::{Block, Diagram, Kind, Mistake, Output, Problem, Range, Setting};
use crate::units::Unit;

/// Names that mean something in the generated C.
const RESERVED: [&str; 45] = [
    "auto", "bool", "break", "case", "char", "const", "continue", "default", "do", "double",
    "else", "enum", "extern", "false", "float", "floor", "for", "goto", "if", "inline", "inputs",
    "int", "larger", "long", "outputs", "register", "restrict", "return", "short", "signed",
    "sizeof", "smaller", "state", "static", "struct", "switch", "true", "tunables", "typedef",
    "union", "unsigned", "void", "volatile", "while", "fabs",
];

type Words<'a> = std::iter::Peekable<std::str::SplitWhitespace<'a>>;

/// A block whose inputs are still names.
struct Draft<'a> {
    name: &'a str,
    kind: Kind,
    inputs: Vec<&'a str>,
    every: u32,
    line: usize,
}

struct OutputDraft<'a> {
    name: &'a str,
    from: &'a str,
    scale: f64,
    unit: Unit,
    line: usize,
}

#[derive(Default)]
struct Reader<'a> {
    name: Option<&'a str>,
    rate: Option<f64>,
    blocks: Vec<Draft<'a>>,
    outputs: Vec<OutputDraft<'a>>,
}

pub fn parse(text: &str) -> Result<Diagram, Vec<Problem>> {
    let mut reader = Reader::default();
    let mut problems = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let content = line.split('#').next().unwrap_or_default().trim();
        if content.is_empty() {
            continue;
        }
        if let Err(text) = reader.line(content, index + 1) {
            problems.push(problem(Mistake::Writing, index + 1, text));
        }
    }
    if problems.is_empty() { reader.connect() } else { Err(problems) }
}

fn problem(mistake: Mistake, line: usize, text: String) -> Problem {
    Problem { mistake, line, blocks: Vec::new(), text }
}

impl<'a> Reader<'a> {
    fn line(&mut self, content: &'a str, line: usize) -> Result<(), String> {
        let mut words = content.split_whitespace().peekable();
        match words.next().unwrap_or_default() {
            "diagram" => self.name = Some(name(&mut words)?),
            "rate" => self.rate = Some(rate(&mut words)?),
            "input" => {
                let name = name(&mut words)?;
                let (scale, unit) = unit_in_brackets(&mut words)?;
                let kind = Kind::Input { range: range(&mut words)?, scale, unit };
                self.blocks.push(Draft { name, kind, inputs: Vec::new(), every: 1, line });
            }
            "tunable" => {
                let name = name(&mut words)?;
                expect(&mut words, "=")?;
                let value = number(words.next())?;
                let (scale, unit) = unit_in_brackets(&mut words)?;
                let range = range(&mut words)?;
                if !(range.low..=range.high).contains(&value) {
                    return Err(format!("{name} starts outside of its own range"));
                }
                let kind = Kind::Tunable { value, range, scale, unit };
                self.blocks.push(Draft { name, kind, inputs: Vec::new(), every: 1, line });
            }
            "output" => {
                let name = name(&mut words)?;
                let (scale, unit) = unit_in_brackets(&mut words)?;
                expect(&mut words, "=")?;
                let from = name_after(&mut words, "=")?;
                self.outputs.push(OutputDraft { name, from, scale, unit, line });
            }
            first => {
                let name = checked_name(first)?;
                expect(&mut words, "=")?;
                let block = block(name, &mut words, line)?;
                self.blocks.push(block);
            }
        }
        match words.next() {
            Some(word) => Err(format!("I did not expect \"{word}\" here")),
            None => Ok(()),
        }
    }

    fn connect(self) -> Result<Diagram, Vec<Problem>> {
        let mut problems = Vec::new();
        let mut places = HashMap::new();
        for (place, block) in self.blocks.iter().enumerate() {
            if places.insert(block.name, place).is_some() {
                let text = format!("there are two blocks named {}", block.name);
                problems.push(problem(Mistake::Name, block.line, text));
            }
        }
        for (k, output) in self.outputs.iter().enumerate() {
            if self.outputs[..k].iter().any(|other| other.name == output.name) {
                let text = format!("there are two outputs named {}", output.name);
                problems.push(problem(Mistake::Name, output.line, text));
            }
        }
        let mut find = |name: &str, line: usize| {
            places.get(name).copied().unwrap_or_else(|| {
                let text = format!("nothing in the diagram is named {name}");
                problems.push(problem(Mistake::Name, line, text));
                0
            })
        };
        let blocks = self
            .blocks
            .iter()
            .map(|draft| Block {
                name: draft.name.to_string(),
                kind: draft.kind.clone(),
                inputs: draft.inputs.iter().map(|name| find(name, draft.line)).collect(),
                every: draft.every,
                line: draft.line,
            })
            .collect();
        let outputs: Vec<Output> = self
            .outputs
            .iter()
            .map(|draft| Output {
                name: draft.name.to_string(),
                from: find(draft.from, draft.line),
                scale: draft.scale,
                unit: draft.unit,
                line: draft.line,
            })
            .collect();
        if outputs.is_empty() {
            let text = "the diagram has no output, so it would do nothing".to_string();
            problems.push(problem(Mistake::Wiring, 1, text));
        }
        match (self.name, self.rate) {
            (Some(name), Some(rate)) if problems.is_empty() => {
                Ok(Diagram { name: name.to_string(), rate, blocks, outputs })
            }
            (None, _) => {
                Err(vec![problem(Mistake::Writing, 1, "it needs a line like: diagram arm".into())])
            }
            (_, None) => {
                Err(vec![problem(Mistake::Writing, 1, "it needs a line like: rate 500 Hz".into())])
            }
            _ => Err(problems),
        }
    }
}

fn block<'a>(name: &'a str, words: &mut Words<'a>, line: usize) -> Result<Draft<'a>, String> {
    let word = words.next().ok_or("a block needs a kind after the =")?;
    let mut inputs = Vec::new();
    let mut signs = Vec::new();
    let mut settings = HashMap::new();
    for word in words.by_ref() {
        if let Some((key, value)) = word.split_once('=') {
            if settings.insert(key, value).is_some() {
                return Err(format!("{key} is set twice"));
            }
            continue;
        }
        let sign = word.chars().next().filter(|first| "+-*/".contains(*first));
        inputs.push(checked_name(if sign.is_some() { &word[1..] } else { word })?);
        signs.push(sign);
    }
    let every = match settings.remove("every") {
        None => 1,
        Some(text) => match text.parse() {
            Ok(every) if (1..=1_000_000).contains(&every) => every,
            _ => return Err(format!("every={text} has to be a whole number from 1 up")),
        },
    };
    let take = |settings: &mut HashMap<&str, &str>, key: &str| {
        settings.remove(key).ok_or(format!("{word} needs {key}=")).and_then(one)
    };
    let kind = match word {
        "constant" => Kind::Constant(take(&mut settings, "value")?),
        "gain" => Kind::Gain(take(&mut settings, "by")?),
        "sum" => Kind::Sum { minus: signs.iter().map(|sign| *sign == Some('-')).collect() },
        "product" => {
            Kind::Product { divides: signs.iter().map(|sign| *sign == Some('/')).collect() }
        }
        "limit" => {
            Kind::Limit { low: take(&mut settings, "low")?, high: take(&mut settings, "high")? }
        }
        "smaller" => Kind::Smaller,
        "larger" => Kind::Larger,
        "size" => Kind::Size,
        "sine" => Kind::Sine,
        "cosine" => Kind::Cosine,
        "less" => Kind::Less,
        "and" => Kind::And,
        "or" => Kind::Or,
        "not" => Kind::Not,
        "switch" => Kind::Switch,
        "table" => Kind::Table {
            x: list(settings.remove("x").ok_or("table needs x=")?)?,
            y: list(settings.remove("y").ok_or("table needs y=")?)?,
        },
        "delay" => match settings.get("start") {
            Some(&("yes" | "no")) => {
                let value = if settings.remove("start") == Some("yes") { 1.0 } else { 0.0 };
                Kind::Delay { start: Setting { value, unit: Unit::NONE }, truth: true }
            }
            _ => Kind::Delay { start: take(&mut settings, "start")?, truth: false },
        },
        "integrate" => {
            let start = take(&mut settings, "start")?;
            let limits = match (settings.remove("low"), settings.remove("high")) {
                (Some(low), Some(high)) => Some([one(low)?, one(high)?]),
                (None, None) => None,
                _ => return Err("integrate takes both low= and high=, or none of them".into()),
            };
            Kind::Integrate { start, limits }
        }
        "smooth" => Kind::Smooth { time: take(&mut settings, "time")? },
        "slope" => Kind::Slope,
        _ => return Err(format!("there is no block of the kind {word}")),
    };
    if let Some(key) = settings.keys().next() {
        return Err(format!("{word} has no setting named {key}"));
    }
    let allowed = match kind {
        Kind::Sum { .. } => "+-",
        Kind::Product { .. } => "*/",
        _ => "",
    };
    if let Some(sign) = signs.iter().flatten().find(|sign| !allowed.contains(**sign)) {
        return Err(format!("{word} cannot take an input with {sign}"));
    }
    check_values(&kind)?;
    Ok(Draft { name, kind, inputs, every, line })
}

/// Settings that no unit or wire could make right.
fn check_values(kind: &Kind) -> Result<(), String> {
    let ordered = |low: &Setting, high: &Setting| {
        if low.value <= high.value { Ok(()) } else { Err("low is above high".to_string()) }
    };
    match kind {
        Kind::Limit { low, high } => ordered(low, high),
        Kind::Integrate { start, limits: Some([low, high]) } => {
            ordered(low, high)?;
            if (low.value..=high.value).contains(&start.value) {
                Ok(())
            } else {
                Err("start is outside of the limits".into())
            }
        }
        Kind::Smooth { time } if time.value <= 0.0 => Err("time has to be above zero".into()),
        Kind::Table { x, .. } if !x.windows(2).all(|pair| pair[0].value < pair[1].value) => {
            Err("the x values of a table have to rise".into())
        }
        Kind::Table { x, y } if x.len() != y.len() || x.len() < 2 => {
            Err("a table needs as many x as y values, and at least two".into())
        }
        _ => Ok(()),
    }
}

fn name<'a>(words: &mut Words<'a>) -> Result<&'a str, String> {
    checked_name(words.next().ok_or("a name is missing")?)
}

fn name_after<'a>(words: &mut Words<'a>, before: &str) -> Result<&'a str, String> {
    checked_name(words.next().ok_or(format!("a name is missing after {before}"))?)
}

fn checked_name(name: &str) -> Result<&str, String> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) || !name.chars().all(plain) {
        return Err(format!("\"{name}\" is not a name. Use small letters, digits and _"));
    }
    if RESERVED.contains(&name) {
        return Err(format!("{name} has a meaning in C, so pick another name"));
    }
    Ok(name)
}

fn expect(words: &mut Words, wanted: &str) -> Result<(), String> {
    match words.next() {
        Some(word) if word == wanted => Ok(()),
        _ => Err(format!("\"{wanted}\" is missing")),
    }
}

fn rate(words: &mut Words) -> Result<f64, String> {
    let rate = number(words.next())?;
    expect(words, "Hz")?;
    if rate > 0.0 { Ok(rate) } else { Err("the rate has to be above zero".into()) }
}

fn range(words: &mut Words) -> Result<Range, String> {
    expect(words, "from")?;
    let low = number(words.next())?;
    expect(words, "to")?;
    let high = number(words.next())?;
    if low <= high { Ok(Range { low, high }) } else { Err("the range ends below its start".into()) }
}

fn number(word: Option<&str>) -> Result<f64, String> {
    let word = word.ok_or("a number is missing")?;
    word.parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
        .ok_or(format!("\"{word}\" is not a number"))
}

fn unit_in_brackets(words: &mut Words) -> Result<(f64, Unit), String> {
    let inside = |word: &&str| word.starts_with('[') && word.ends_with(']') && word.len() > 2;
    match words.next_if(inside) {
        Some(word) => Unit::parse(&word[1..word.len() - 1]),
        None => Ok((1.0, Unit::NONE)),
    }
}

/// Numbers with commas between them and one unit behind the last, such as `0,2.5[m]`.
fn list(text: &str) -> Result<Vec<Setting>, String> {
    let (numbers, unit) = match text.split_once('[') {
        Some((numbers, unit)) => (numbers, unit.strip_suffix(']').ok_or("a ] is missing")?),
        None => (text, "1"),
    };
    let (scale, unit) = Unit::parse(unit)?;
    let setting = |word| Ok(Setting { value: number(Some(word))? * scale, unit });
    numbers.split(',').map(setting).collect()
}

fn one(text: &str) -> Result<Setting, String> {
    match list(text)?[..] {
        [setting] => Ok(setting),
        _ => Err(format!("{text} has to be a single number")),
    }
}
