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

## Schematics in Verilog

`verilog.rs` turns the modules into subcircuits of the same syntax tree that SPICE has, before step 1. So the comparison has one path, and a random netlist in both languages must give the same report.

- **The parser is that of `ohmic-verilog`,** which knows the places of errors. Its compiler is not used: it flattens, and it accepts behaviour. `wiring.rs` in that crate reads the syntax tree instead. It knows nets, constants, `assign`
  and instances, and makes an error of every other kind of item, so a new kind of statement in the parser cannot pass in silence.
- **Names.** SPICE ignores capital letters, and Verilog does not. Two nets of a module that differ only there get different names. Two modules, cells or pins that do are an error.
- **What SPICE cannot say is in an `Origin`:** ports that are one net inside, the order of pins that nobody declares, and labels. A subcircuit cannot have two ports at one net, so `read.rs` joins them in the flat circuit, and
  `compare.rs` says that they are a short or an open if only one side joins them.
- **Supplies** are never guessed. A rule names them, and a pin that looks like a supply and has no net is an error. A global net must not meet an inner net of the same name in a library, which is an error as well.
- **What is guessed is a warning and an entry of `not_checked`.** The list is made in one place, `with_gaps` in `lib.rs`, from the report and the origin.

## Black boxes

`.black_box` makes each cell with a fitting name a device of the kind `cell`, whatever it has inside. Before the comparison the pins of both sides must have the same names, and a name that no cell of either side has is an error, as a typing
mistake would otherwise compare something else than was asked for. The list `not_checked` of an extraction goes into that of the report.

## Cells compared once

`hierarchy.rs` tries this first if `saving.rs` expects it to save enough. It returns a report only if it has a proof that the flat circuits match, and nothing in all other cases, for which the steps above decide.
Mistakes here could make a wrong "yes", so the argument matters:

1. **A cell is its content.** `read/cells.rs` reads a definition again unless a call gives it the same: the same parameters, the same values of all outer parameters that were looked for while it was read, the same pins at one
   net, and the same pins at global nets. So two different pins of a cell are two different nets in the flat circuit, and a global net is a pin like any other.
2. **Nothing joins across its border.** Joining in parallel needs the same nets at all pins, and in series a net with two pins. A device that could be joined and has no pin inside is *lifted* out of the cell, beside
   each call. A device with an end at a pin of the cell, another pin inside and a kind that can be in series keeps the cell open: its callers get its content. All that is left has a net inside, which belongs to one call, or can
   never be joined.
3. **So the flat circuit after step 3 is the sum of the cells after step 3**, with the circuit around them, in which lifted devices are joined as they would be flat.
   The order of nets differs, so joining must not depend on it: a ring in series closes to one device with both ends at one net, whichever net of it comes first.
4. **Cells of one name are compared** by the steps 4 and 5, with their pins tied by name. Those that fit become a *box*, a class of device of its own. Cells stand for each other only if each of one side fits each of
   the other, as a tolerance is no equality: 1.00 fits 1.009 and 0.992, which do not fit each other.
5. **The circuits with boxes are compared** in the same way. The partners of the boxes and those inside of them give partners for the flat circuits, which are therefore the same.

Three more cautions make the flat comparison agree, and not only the truth: the search may make no wrong choice, sizes must be closer than their tolerance by 1e-10, as sums in another order are rounded in another way, and a pin
with a dot in its name leaves it to the flat circuits, where it could be a net inside of a cell.

A try has a budget of half the flat devices, and half of that for reading, as calls with many parameter values can make as many cells as there are calls. Pairs of cells whose sizes have sums that differ by more than the tolerance
are not compared: each size of a matching pair is within this share of the larger one, and so are the sums.

Pins that a rule names as exchangeable are groups of the class (`pins.rs`). All pins of a group have one label in the graph, and the proof wants a partner in the group for each of them.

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

- `src/random_tests.rs` makes random circuits with cells in cells, draws them in another way, puts a mistake in, and compares the report by cells with the flat one and the verdict with that of a program that never sees the
  netlists. `OHMIC_LVS_CASES` and `OHMIC_LVS_FIRST` choose how many circuits and which. `src/cell_tests.rs` has the cases that random circuits seldom reach.
- `tests/verilog_random.rs` writes random hierarchies in Verilog and in SPICE, some with a mistake, and wants equal reports. It also cuts and changes files, which must end without a panic. `LVS_CASES` chooses how many.
- `tests/permute.rs` compares 1500 circuits with exchangeable pins with trying every way.
- `tests/random.rs` compares the verdict on 1500 random circuits with that of a program that tries every way to exchange the nets, and has circuits that look alike from every net.
- `tools/compare_lvs.py` compares the verdict with that of Netgen on random circuits with and without mistakes. See [the guide](../../docs/guide/lvs.md#how-it-was-checked) for the results.
