//! Turns control block diagrams into C and WebAssembly.

mod bridge;
pub mod check;
pub mod compile;
pub mod diagram;
pub mod emit_c;
pub mod emit_wasm;
pub mod generate;
pub mod interpret;
pub mod lower;
pub mod marble;
pub mod mutation;
pub mod optimize;
pub mod parse;
pub mod program;
pub mod ranges;
pub mod schedule;
pub mod units;
pub mod vectors;
