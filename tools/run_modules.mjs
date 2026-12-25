/* Runs a batch of compiled modules for the study: node tools/run_modules.mjs <modules> <outputs> */
import { readFileSync, writeFileSync } from "node:fs";

const [, , modulesFile, outputsFile] = process.argv;
const SLOT = 8; // bytes that each number takes in a module's memory
const SIZES = 9;

const file = readFileSync(modulesFile);
const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
const outputs = [];
let place = 0;

while (place < file.byteLength) {
  const sizes = Array.from({ length: SIZES }, (_, k) => view.getUint32(place + 4 * k, true));
  const [length, single, inputs, tunables, results, inputCount, tunableCount, resultCount, ticks] =
    sizes;
  place += 4 * SIZES;
  const module = new WebAssembly.Module(file.subarray(place, place + length));
  place += length;
  const { memory, start, step } = new WebAssembly.Instance(module).exports;
  const bytes = new Uint8Array(memory.buffer);
  const width = single ? 4 : 8;

  // Copies bytes, because reading a number and writing it again could change an undefined one.
  const load = (address, count) => {
    for (let k = 0; k < count; k++, place += width)
      bytes.set(file.subarray(place, place + width), address + k * SLOT);
  };

  start();
  load(tunables, tunableCount);
  for (let tick = 0; tick < ticks; tick++) {
    load(inputs, inputCount);
    step();
    for (let k = 0; k < resultCount; k++)
      outputs.push(bytes.slice(results + k * SLOT, results + k * SLOT + width));
  }
}
writeFileSync(outputsFile, Buffer.concat(outputs));
