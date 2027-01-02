# Where to go next

You know the tools that solve most problems. This last lesson tells what Ohmic does not have, so that you do not
search for it, and how to become better at simulating.

## Models of your own

If no model fits your part, write one. **Verilog-A** is the language for it, and a resistor in it has eight lines. The
course [Verilog-A and Verilog-AMS](verilog-ams/first-module.md) begins there. Its first half ends with models that others
have published, its second half with a converter that is analog and digital.

Before that, look at what a `B` source can do. One line with an expression is often enough, as in the lessons about
[op-amps](opamps.md) and [steady states](steady-states.md).

## The language itself

The lessons showed the statements that they needed. The course [The SPICE language](spice-language/form.md) goes
through them in order, and ends with a large netlist taken apart line by line. Take it when you have to read what
others wrote.

## What Ohmic does not have

- Transmission lines from measured S-parameters. [Tables over the frequency](../guide/dialects.md#lines-from-tables) work.
- Some transistor models. The [netlist reference](../guide/netlist.md) names those that are there; others need their source in Verilog-A.
- Drawings of other programs, such as `.asc` of LTspice. Export the netlist there. [Schematics of KiCad](../guide/schematics.md#kicad) open as they are.
- Encrypted models of vendors.

The [plan](../plan.md) tells what may come, and [differences from ngspice](../guide/differences-from-ngspice.md) has
the whole list.

## For boards and chips

Two short courses take one design each from its beginning to its end:

- [Simulating a board](boards/drawing.md): a regulator, from its schematic in KiCad to its loop gain, its yield, its heat and the chip that it feeds.
- [Simulating a chip](chips/open-pdk.md): a transistor and a gate of an open process, its corners, the wires of its layout, and a Liberty file for OpenROAD.

The guide has a chapter with all statements for each: [schematics](../guide/schematics.md), [specifications](../guide/specifications.md), [the optimiser](../guide/optimization.md),
[losses](../guide/losses.md), [IBIS files](../guide/ibis.md), [open PDKs](../guide/pdk.md), [layouts](../guide/layout.md) and [logic cells](../guide/characterization.md).

For a simulation inside your own program there are [Python](python.md), [C and C++](../library/c.md), [Go](../library/go.md) and [Rust](../library/README.md).

## How to go on

- Draw a circuit instead of typing it, in the [simulator](https://cyberdynecorp.github.io/ohmic/#/simulator). Its
  examples have amplifiers, oscillators and converters.
- Keep the [reference](https://cyberdynecorp.github.io/ohmic/docs/reference/) open while you write netlists.
- Install the [program](../guide/getting-started.md) for scripts, large sweeps and your own files.
- Take a circuit that you have on your desk. Simulate it, measure it, and find out why the two differ. Nobody learns
  more from a simulator than by finding out why it was wrong.
