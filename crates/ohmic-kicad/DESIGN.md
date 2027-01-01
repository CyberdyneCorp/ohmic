# How ohmic-kicad works

The crate turns a schematic of KiCad into the text of a netlist. Everything after that is the work of the crates that read netlists, so a drawing can use all
that a netlist can, and a message about a line of the netlist names the symbol that gave it.

## From files to a netlist

1. `sexpr` reads a file into one arena of nodes, without recursion. `sheet` takes from it what matters: symbols with their fields and instances, the
   definitions of the symbols with their pins, wires, buses, labels, sheets and texts.
2. `hierarchy` reads the sheets below. A sheet that is used several times is read once and placed several times, because each place has its own references.
3. `nets` connects each place of a sheet: ends of wires, junctions, pins and labels at the same point are one node of a union-find. A sheet comes after the
   one that it is on, so its hierarchical labels know what is outside. When all are done, each net gets the name that KiCad would give it.
4. `symbols` puts the units of a symbol together, `part` and its helpers (`device`, `source`, `chip`, `spice`, `value`) write its lines.
5. `statement` decides which texts are statements, and `project` reads the variables, the dialect and the analyses of the project.

## Decisions

- **The rules were measured.** The source of KiCad is under the GPL and was not read. The rules come from its documents and from what version 9.0.7 exports
  for drawings made to find them out. `tools/compare_kicad.py` repeats the comparison.
- **Names are those of KiCad**, so that a script or a `.print` works with both. Signs that a netlist cannot have in a name become `_`. If two nets then have the same
  name, that is an error, because the netlist would connect them.
- **Coordinates are whole numbers** of a ten-thousandth of a millimetre. KiCad compares places exactly, too.
- **A defect of KiCad is not copied.** Where its netlist cannot be read, or does something other than the drawing says, this crate writes what the drawing says. The list is
  in the comparison tool.
- **Nets with two names get a warning** where KiCad may connect something else across sheets (`nets/doubts.rs`). Its result depends on the order of its work, so it is not copied. A net whose global names all meet on one wire gets none, and neither does a second name below the sheet where a bus brings in a net: KiCad connected all drawings of these kinds as they are drawn.
- **A symbol that cannot be simulated is an error**, not a part that is missing. KiCad leaves a broken line for the simulator to find.

## Untrusted files

A drawing can come from anybody. `Files` decides what may be read. A file may have 8 million nodes, a drawing 10 000 sheets that are 64 deep, 5 million things
on all sheets together, and a million pins, labels and signals of buses. A sheet that contains itself is an error. Brackets may be nested as deep as a file is long, because nothing here recurses over them.
