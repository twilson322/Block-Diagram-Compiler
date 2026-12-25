use blocks::check::check;
use blocks::compile::{Compiled, compile};
use blocks::generate::{Rng, random_diagram};
use blocks::interpret::Interpreter;
use blocks::lower::lower;
use blocks::mutation::{MUTATIONS, mutate};
use blocks::program::{Op, Precision};
use blocks::ranges::ranges;
use blocks::vectors::TestVectors;
use blocks::{emit_c, emit_wasm};

fn compiled(text: &str) -> Compiled {
    compile(text, Precision::Double).unwrap_or_else(|problems| panic!("{problems:?}\n{text}"))
}

/// Soundness of the interval analysis.
#[test]
fn ranges_hold_what_happens() {
    for seed in 1..=300 {
        let text = random_diagram(seed, 30);
        let compiled = compiled(&text);
        let diagram = &compiled.diagram;
        let program = lower(diagram, &check(diagram).unwrap(), Precision::Double);
        let intervals = ranges(&program);
        let vectors = TestVectors::random(&compiled, 200, &mut Rng::new(seed));
        let mut interpreter = Interpreter::new(diagram, Precision::Double);
        for inputs in &vectors.inputs {
            interpreter.step(inputs, &vectors.tunables);
            for (idx, (name, id)) in program.blocks.iter().enumerate() {
                let value = interpreter.output_of(idx);
                assert!(intervals[*id].contains(value), "{name} is {value} in seed {seed}");
            }
        }
    }
}

#[test]
fn a_needless_limit_is_removed() {
    let program = compiled(
        "diagram test\nrate 100 Hz\ninput u from -1 to 1\n\
         a = gain u by=2\nb = limit a low=-3 high=3\noutput y = b\n",
    )
    .program;
    let limits = program.values.iter().filter(|value| matches!(value.op, Op::Min(..)));
    assert_eq!(limits.count(), 1, "only the limit of the input is left");
}

/// Regression: folding `not` across rates read an input that had already changed.
#[test]
fn a_slow_not_holds_its_answer() {
    let text = "diagram test\nrate 100 Hz\ninput u from -1 to 1\nzero = constant value=0\n\
                one = constant value=1\nhigh = less zero u\nlow = not high every=4\n\
                again = not low\nv = switch low one zero\nw = switch again one zero\n\
                output y = v\noutput z = w\n";
    let program = compiled(text).program;
    let slow = program.values.iter().filter(|value| value.every == 4);
    assert!(slow.count() > 0, "the slow block must not disappear");
}

#[test]
fn the_sine_is_accurate() {
    let text = "diagram test\nrate 1 Hz\ninput u [rad] from -100 to 100\n\
                s = sine u\nc = cosine u\noutput y = s\noutput z = c\n";
    for (precision, tolerance) in [(Precision::Double, 1e-14), (Precision::Single, 5e-6)] {
        let compiled = compile(text, precision).unwrap();
        let mut interpreter = Interpreter::new(&compiled.diagram, precision);
        for k in -10_000..=10_000 {
            let angle = precision.round(f64::from(k) * 0.01);
            let out = interpreter.step(&[angle], &[]);
            assert!((out[0] - angle.sin()).abs() < tolerance, "sine of {angle}: {}", out[0]);
            assert!((out[1] - angle.cos()).abs() < tolerance, "cosine of {angle}: {}", out[1]);
        }
    }
}

#[test]
fn a_smooth_block_never_leaves_its_input() {
    let text = "diagram test\nrate 100 Hz\ninput u from -1 to 1\n\
                s = smooth u time=0.2[s]\noutput y = s\n";
    let program = compiled(text).program;
    let interval = ranges(&program)[program.outputs[0].1];
    assert!(interval.low > -1.001 && interval.high < 1.001, "{interval:?}");
}

#[test]
fn output_is_repeatable() {
    for seed in 1..=50 {
        let text = random_diagram(seed, 40);
        let (one, other) = (compiled(&text).program, compiled(&text).program);
        assert_eq!(emit_c::emit(&one).source, emit_c::emit(&other).source);
        assert_eq!(emit_wasm::emit(&one).bytes, emit_wasm::emit(&other).bytes);
    }
}

#[test]
fn every_bug_can_be_planted() {
    for (bug, name) in MUTATIONS {
        let planted = (1..200).any(|seed| {
            let mut program = compiled(&random_diagram(seed, 40)).program;
            let before = program.clone();
            mutate(&mut program, bug, &mut Rng::new(seed)) && program != before
        });
        assert!(planted, "{name}");
    }
}
