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
pub mod optimize;
pub mod parse;
pub mod plan;
pub mod program;
pub mod ranges;
pub mod sabotage;
pub mod trial;
pub mod units;
