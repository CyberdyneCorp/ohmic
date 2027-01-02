# How devices are found in a layout

A wrong netlist can make a bad layout pass, so everything that is not understood is an error or a warning, and never left out in silence.

## Steps

1. **Read** (`layout.rs`, `gds.rs`, `oasis.rs`, `rules.rs`). The layout becomes cells with polygons, paths as polygons, texts and references. The rules become places, which are expressions of layers.
2. **Flatten** (`flat.rs`). All copies of cells become outlines in one plane. Coordinates are doubled, so that the crossing of two slanted edges is a whole number. Edges at other angles than 45 and 90 degrees become
   stairs. After this step all geometry is exact.
3. **Divide** (`grid.rs`). The plane is cut into tiles with about 1500 corners each, which all cores share.
4. **Sweep** (`sweep.rs`, `parts.rs`). A line goes through each tile from the left to the right over all layers at once. Between two neighbouring edges the drawn layers are the same, so the wires and
   devices there are known. It notes which pieces touch, which lie over each other, and their areas and edges.
5. **Connect** (`links.rs`, `grid.rs`). Union-find makes pieces into regions, first in each tile and then over the borders of tiles. Regions with `join` or `abut` become nets.
   What a weak wire connects, such as the substrate, is kept apart until the end, so that a net which only such wires hold together is known.
6. **Name and measure** (`netlist.rs`). Texts name nets, regions of devices get their pins and sizes (`lines.rs` measures coils and fingers), and the result is written as SPICE.

## Black boxes

`boxes.rs` finds the pins of cells whose inside does not count. Their shapes stay in the plane, as a wire of the outside can touch them anywhere, and only their devices and complaints are left out.

1. **Alone.** Each of these cells is swept by itself. This gives its pieces of wires, which of them are one net, and which text is on which. A point in each piece finds it again.
2. **In the plane.** These points say which region of the whole layout has which piece of which copy. Each pin becomes a pin of a device with the name of the cell.
3. **Compared.** The outlines know which box they belong to. Where shapes of a box alone give other wires, devices or wells than together with the outside, that is an error (`boxes/connect.rs`).
4. **Without a text.** A piece that no pin names, and that something outside touches, is an error or a warning (`boxes/hidden.rs`). A sweep with nothing but the boxes tells two boxes that touch from a wire of the outside. It is made only if needed.

Two wires of one box that it does not connect, and that only contacts inside of boxes join through a well, stay two nets, and the list `unchecked` says so. Without this the grounds of all pads would be one.

## Choices

- **One sweep for all layers**, and no operations on pairs of layers. A rule costs the evaluation of an expression, and connections need no search.
- **Flat, not by cells.** It is simple, and right for cells that change by what lies over them. It costs memory, so each tile is connected with its neighbours and dropped as soon as it is swept: 1.6 GB for a block of 700 000 transistors.
- **Between the layout and the comparison is text.** `ohmic-lvs` reads the same netlist that `ohmic extract` writes. What is compared can be read, and the comparison has one way in.
- **Names do not depend on the tiles.** Nets and devices are named and ordered by their places, so that the result is the same on every computer.
- **No two nets share a name**, whatever the texts are, as that would connect them in the netlist.
- **What almost touches is a warning.** Wires with only an edge or a corner in common may or may not be connected on the chip, so the answer is never silent. One gap is known: two slanted edges that cross exactly on the
  border of two tiles, at half a unit, are not reported.
- **Rules are data.** A process needs no code. Its file names what it does not support with `forbid`, and with `warn` what changes a device and is not read.
- **Silicide is a wire** over all diffusion that nothing keeps it from, and not a rule for taps beside sources. A contact reaches it without an implant, too. So gaps between implants and a block over a border need no rules of
  their own.
- **Nothing that could conduct, cut or change a device is in an `ignore` line.** A layer without a name is a warning, which is right for all that nobody has looked at.
- **Limits come before the work.** `flat.rs` counts levels, corners and copies per cell, which takes as long as the file is, and refuses a layout that no computer could hold or that would fill
  the stack. Below the limits the memory can still run out, which ends the program without a verdict.

## What was checked

- `src/random_tests.rs` compares random layouts with a program that shares nothing but the rules with this one: it divides the plane into triangles and floods them. Each layout is cut into tiles of four sizes.
- `tests/layouts.rs` and `tests/processes.rs` draw the kinds of devices, and mistakes. `tests/connections.rs` draws what joins nets and what does not, each in both ways.
- `src/random_tests/boxes.rs` makes random layouts with two copies of a black box, turned and mirrored. Where the answer is not an error or a warning, the circuit with the inside put back must be that of the whole layout.
- The tests of `oasis.rs` put every value into every byte of a file, and cut it off at every place.
- [The guide](../../docs/guide/lvs.md#how-it-was-checked) has the results against Magic, KLayout and the netlists of foundries.
