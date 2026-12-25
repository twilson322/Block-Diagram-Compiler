use crate::check::{Analysis, Type, check};
use crate::diagram::{Diagram, Kind, Mistake, Output, Problem};
use crate::lower::lower;
use crate::optimize::optimize;
use crate::parse::parse;
use crate::program::{Op, Precision, Program};
use crate::ranges::ranges;

pub struct Compiled {
    pub diagram: Diagram,
    pub analysis: Analysis,
    pub program: Program,
    pub work_before: usize,
}

pub fn compile(text: &str, precision: Precision) -> Result<Compiled, Vec<Problem>> {
    let diagram = parse(text)?;
    let analysis = check(&diagram)?;
    let mut program = lower(&diagram, &analysis, precision);
    let zeros = divisions_by_zero(&diagram, &program);
    if !zeros.is_empty() {
        return Err(zeros);
    }
    let work_before = program.cost();
    optimize(&mut program);
    Ok(Compiled { diagram, analysis, program, work_before })
}

fn divisions_by_zero(diagram: &Diagram, program: &Program) -> Vec<Problem> {
    let intervals = ranges(program);
    let mut problems: Vec<Problem> = Vec::new();
    for value in &program.values {
        let Op::Div(_, by) = value.op else { continue };
        let told = problems.iter().any(|problem| problem.blocks == [value.block]);
        if told || !(intervals[by].contains(0.0) || intervals[by].may_be_nan) {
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

/// Exposes every wire as an output, for the live view on the project page.
pub fn with_probes(diagram: &Diagram, analysis: &Analysis) -> Diagram {
    let mut probed = diagram.clone();
    probed.outputs = diagram
        .blocks
        .iter()
        .enumerate()
        .filter(|(idx, block)| {
            analysis.types[*idx] == Type::Number && !matches!(block.kind, Kind::Constant(_))
        })
        .map(|(idx, block)| Output {
            name: block.name.clone(),
            from: idx,
            scale: 1.0,
            unit: analysis.units[idx],
            line: block.line,
        })
        .collect();
    probed
}
