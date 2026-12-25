# Block Diagram Compiler

A Rust program that turns control block diagrams into C99 and WebAssembly. It checks units, wires and loops, and its output matches a separate interpreter in every bit. It has no dependencies.

A diagram is a text file with one block per line:

```
diagram fan
rate 100 Hz
input motor_heat [K] from 290 to 400
wish = gain motor_heat by=0.003[1/K]
speed = limit wish low=0 high=1
output fan_speed = speed
```

This is the C that it becomes. The lower limit is gone, because the motor never gets cold enough to reach it:

```c
void fan_step(const fan_inputs *inputs, fan_outputs *outputs) {
  const double motor_heat = smaller(larger(inputs->motor_heat, 290.0), 400.0);
  const double wish = motor_heat * 0.003;
  const double speed = smaller(wish, 1.0);
  outputs->fan_speed = speed;
}
```

Project page, where you can edit a diagram and watch its code drive a machine: https://whoistristanwilson.com/block-diagram-compiler/

## How It Works

1. **Parser** (`src/parse.rs`): reads the file and reports mistakes by line.
2. **Checks** (`src/check.rs`): finds types, infers units through feedback loops, sorts the blocks and names the blocks of an algebraic loop.
3. **Lowering** (`src/lower.rs`): breaks blocks into simple operations in static single assignment form.
4. **Range analysis** (`src/ranges.rs`): interval arithmetic with widening finds how large every value can get. It is used to refuse divisions by zero and to drop limits that never act.
5. **Optimizer** (`src/optimize.rs`): constant folding, common subexpressions and dead code. It leaves out every rule that could change a bit, such as `x + 0 = x`.
6. **Output** (`src/emit_c.rs`, `src/emit_wasm.rs`): readable C99 without heap memory or libraries beyond `floor` and `fabs`, and WebAssembly bytes written directly.

`chip/` holds the start-up code, linker script and the few C library functions that the generated code needs to run on the Cortex-M4.

Blocks can run at different rates. A slow block holds its result until its next run.

## Results

- 20,000 random diagrams ran with gcc, clang, gcc with address and undefined-behavior checks, and as WebAssembly, half of them in single precision. The 10,000 single-precision ones also ran on an emulated Cortex-M4. All 2,405,820 outputs matched the interpreter in every bit.
- 1,000 bugs of each of 10 kinds were planted in compiled programs. The rarest shows up in 1 of about 318 diagrams, so the full run would catch every kind.
- 6,000 diagrams with one mistake each were all refused with the right reason and line.
- The marble controller takes 536 bytes on a Cortex-M4, and a version written by hand 516.
- A diagram with 10,000 blocks compiles in 61 ms.
- The compiled controller kept the marble on the plate in 300 of 300 simulated runs, 5 mm from its target on average.

## Limits

- It does not read Simulink files. Signals are single numbers or truths, not vectors.
- The Cortex-M4 is QEMU's `mps2-an386` board. It runs the chip's instructions but says nothing about timing, and no physical board was used.
- Compilers must not merge a multiplication and an addition into one step (`-ffp-contract=off`), or the last digit can change.
- Units have to match exactly. There is no temperature with an offset, such as Celsius.

## Blocks

`constant`, `gain`, `sum`, `product`, `limit`, `smaller`, `larger`, `size`, `sine`, `cosine`, `less`, `and`, `or`, `not`, `switch`, `table`, `delay`, `integrate`, `smooth`, `slope`. Every block takes `every=n` to run on each n-th tick. The files in `diagrams/` show all of the common ones.

## Running It

It needs Rust with edition 2024. It was tested with Rust 1.97.

```
cargo run --release --bin blockc -- diagrams/marble.diagram --out build
cargo test --release                    # needs a C compiler
cargo run --release --bin study         # needs gcc, clang, lld, Node and QEMU
```
