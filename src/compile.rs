//! The whole way from text to a finished program.

use crate::check::{Checked, Type, check};
use crate::diagram::{Diagram, Kind, Mistake, Output, Problem};
use crate::lower::lower;
use crate::optimize::optimize;
use crate::parse::parse;
use crate::program::{Op, Precision, Program};
use crate::ranges::ranges;

pub struct Compiled {
    pub diagram: Diagram,
    pub checked: Checked,
    pub program: Program,
    /// Operations before the optimizer ran.
    pub work_before: usize,
}

pub fn compile(text: &str, precision: Precision) -> Result<Compiled, Vec<Problem>> {
    let diagram = parse(text)?;
    let checked = check(&diagram)?;
    let mut program = lower(&diagram, &checked, precision);
    let zeros = divisions_by_zero(&diagram, &program);
    if !zeros.is_empty() {
        return Err(zeros);
    }
    let work_before = program.work();
    optimize(&mut program);
    Ok(Compiled { diagram, checked, program, work_before })
}

fn divisions_by_zero(diagram: &Diagram, program: &Program) -> Vec<Problem> {
    let spans = ranges(program);
    let mut problems: Vec<Problem> = Vec::new();
    for value in &program.values {
        let Op::Divide(_, by) = value.op else { continue };
        let told = problems.iter().any(|problem| problem.blocks == [value.block]);
        if told || !(spans[by].holds(0.0) || spans[by].undefined) {
            continue;
        }
        let block = &diagram.blocks[value.block];
        let text =
            format!("{} divides by something that could be zero. A limit fixes that", block.name);
        let blocks = vec![value.block];
        problems.push(Problem { mistake: Mistake::Zero, line: block.line, blocks, text });
    }
    problems
}

/// Adds an output for every number in the diagram, so a tool can show what each wire carries.
pub fn with_probes(diagram: &Diagram, checked: &Checked) -> Diagram {
    let mut probed = diagram.clone();
    probed.outputs = diagram
        .blocks
        .iter()
        .enumerate()
        .filter(|(place, block)| {
            checked.types[*place] == Type::Number && !matches!(block.kind, Kind::Constant(_))
        })
        .map(|(place, block)| Output {
            name: block.name.clone(),
            from: place,
            scale: 1.0,
            unit: checked.units[place],
            line: block.line,
        })
        .collect();
    probed
}
