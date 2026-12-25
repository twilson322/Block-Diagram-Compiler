//! Runs every study and writes its results to results/.
//!
//!     cargo run --release --bin study            all of them
//!     cargo run --release --bin study -- fuzz    only one

mod bench;
mod fuzz;
mod hosts;
mod mistakes;
mod plants;
mod plate;

use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering};

type Study = (&'static str, fn() -> String);

const STUDIES: [Study; 5] = [
    ("fuzz", fuzz::run),
    ("bugs", plants::run),
    ("mistakes", mistakes::run),
    ("speed", bench::run),
    ("plate", plate::run),
];

fn main() -> std::io::Result<()> {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    std::fs::create_dir_all("results")?;
    for (name, study) in STUDIES {
        if wanted.is_empty() || wanted.iter().any(|wanted| wanted == name) {
            std::fs::write(format!("results/{name}.json"), study() + "\n")?;
            println!("results/{name}.json is written");
        }
    }
    Ok(())
}

/// Does the same work for every item, on all processors.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let mut results: Vec<(usize, R)> = std::thread::scope(|scope| {
        let worker = || {
            let mut done = Vec::new();
            loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(k) else { return done };
                done.push((k, work(item)));
            }
        };
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(worker)).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("no panics")).collect()
    });
    results.sort_by_key(|(k, _)| *k);
    results.into_iter().map(|(_, result)| result).collect()
}

/// One JSON object from names and values that are already JSON.
fn object(fields: &[(&str, String)]) -> String {
    let mut text = String::from("{");
    for (k, (name, value)) in fields.iter().enumerate() {
        let _ = write!(text, "{}\"{name}\":{value}", if k == 0 { "" } else { "," });
    }
    text + "}"
}

fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(",\n"))
}

fn quoted(text: &str) -> String {
    format!("\"{text}\"")
}
