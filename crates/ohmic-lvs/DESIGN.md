# How two netlists are compared

The answer "they match" lets a chip be made, so everything here serves one rule: in doubt, the answer is no.

## Steps

1. **Read** (`read.rs`). Both netlists become flat lists of devices. The compiler of `ohmic-circuit` is not used, as it needs a model for every device. Whatever is not understood is
   an error, and so is text that a simulator skips with a warning: a device in the title line, or behind `.end`.
2. **Align** (`circuit.rs`). Both sides get one list of classes, and the pins of a box get one order by their names.
3. **Reduce** (`reduce.rs`). Devices in parallel and in series become one, by the laws of their sizes. Devices are only joined if a size keeps the memory of how many there were.
4. **Search** (`partition.rs`, `search.rs`). Devices and nets are the corners of a graph, pins its edges. Corners are divided into cells by what they are connected to until nothing changes. In a
   cell with several corners the search takes one pair and goes on; if that was wrong, it takes the next.
5. **Prove** (`is_proof` in `search.rs`). A second function, which knows nothing of the search, checks each pin of each device with the partners found, and then all sizes and named pins. Only then
   the answer is yes. An error in the search can therefore make a good layout fail, but not a bad one pass.
6. **Explain** (`compare.rs`, `diagnose.rs`). If the answer is no, the search runs again without names and sizes. If it succeeds, only pins or sizes differ, and the report is exact. Otherwise
   `diagnose.rs` looks for the place. Its result is a guess, and never changes the answer.

## Choices

- **Both graphs are divided in step.** Each cell has as many corners on one side as on the other, at the same places. The first cell for which this fails ends the search, so that most mistakes are found early.
- **Sizes begin as groups.** Values that a chain of small steps joins are in one group, which never separates a good pair. When two devices are a pair, their sizes are compared with the tolerance.
- **The search gives up** after 2000 wrong choices. The answer is then "undecided", which counts as no.
- **The explanation stops after six rounds.** One wrong wire changes the colour of every corner in the end. After a few rounds only its surroundings have changed, and all else finds its partner. Supplies keep their
  colour, as a mistake would otherwise reach every device through them in two steps.
- **The models say what a parameter means.** `s` of GF180MCU and `b` of SG13G2 multiply the length of a resistor when it is read, so that all later steps know one length. Without a length the number itself is
  compared. They count only for the names of these resistors.
- **Empty subcircuits are devices.** Nothing is known about their inside, so their pins must count. Without that, wrong wires to them would disappear.

## What was checked

- `tests/random.rs` compares the verdict on 1500 random circuits with that of a program that tries every way to exchange the nets, and has circuits that look alike from every net.
- `tools/compare_lvs.py` compares the verdict with that of Netgen on random circuits with and without mistakes. See [the guide](../../docs/guide/lvs.md#how-it-was-checked) for the results.
