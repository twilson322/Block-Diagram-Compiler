//! What the compiler accepts, and how it explains what it refuses.

use blocks::compile::compile;
use blocks::diagram::Mistake;
use blocks::program::Precision;
use blocks::units::Unit;

const START: &str = "diagram test\nrate 100 Hz\ninput u [m] from -1 to 1\n";

fn first_problem(lines: &str) -> (Mistake, String) {
    let text = format!("{START}{lines}");
    match compile(&text, Precision::Double) {
        Ok(_) => panic!("it should refuse:\n{lines}"),
        Err(problems) => (problems[0].mistake, problems[0].text.clone()),
    }
}

#[test]
fn units_compare_by_meaning() {
    let same = |a, b| assert_eq!(Unit::parse(a).unwrap().1, Unit::parse(b).unwrap().1);
    same("N*m", "J");
    same("J/s", "W");
    same("V*A", "W");
    same("rpm", "rad/s");
    same("1/s", "Hz");
    assert_eq!(Unit::parse("cm/ms").unwrap().0, 10.0);
    assert!(Unit::parse("parsec").is_err());
}

#[test]
fn a_sum_needs_equal_units() {
    let (mistake, text) = first_problem("v = slope u\nw = sum u +v\noutput y [m] = w");
    assert_eq!(mistake, Mistake::Unit);
    assert_eq!(text, "w mixes u in m with v in m/s");
}

#[test]
fn a_loop_needs_a_delay() {
    let (mistake, text) = first_problem("a = sum u +b\nb = gain a by=0.5\noutput y [m] = b");
    assert_eq!(mistake, Mistake::Loop);
    assert_eq!(
        text,
        "b > a > b wait for each other in the same tick. A delay in the loop fixes that"
    );
    let with_delay = "a = sum u +b\nb = delay a start=0\noutput y [m] = b";
    assert!(compile(&format!("{START}{with_delay}"), Precision::Double).is_ok());
}

#[test]
fn a_limit_makes_a_division_safe() {
    let (mistake, _) =
        first_problem("one = constant value=1\nq = product one /u\noutput y [1/m] = q");
    assert_eq!(mistake, Mistake::Zero);
    let safe = "one = constant value=1\nv = limit u low=0.1[m] high=1[m]\nq = product one /v\n\
                output y [1/m] = q";
    assert!(compile(&format!("{START}{safe}"), Precision::Double).is_ok());
}

#[test]
fn other_mistakes_are_named() {
    for (lines, mistake) in [
        ("output y [m] = nobody", Mistake::Name),
        ("v = gain u by=2\nv = gain u by=3\noutput y [m] = v", Mistake::Name),
        ("v = gain u\noutput y [m] = v", Mistake::Writing),
        ("v = magic u\noutput y [m] = v", Mistake::Writing),
        ("while = gain u by=2\noutput y [m] = while", Mistake::Writing),
        ("v = not u\noutput y [m] = u", Mistake::Wiring),
        ("output y [s] = u", Mistake::Unit),
    ] {
        assert_eq!(first_problem(lines).0, mistake, "{lines}");
    }
}

#[test]
fn every_example_compiles() {
    for file in std::fs::read_dir("diagrams").unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|ending| ending == "diagram") {
            let text = std::fs::read_to_string(&path).unwrap();
            for precision in [Precision::Single, Precision::Double] {
                assert!(compile(&text, precision).is_ok(), "{}", path.display());
            }
        }
    }
}
