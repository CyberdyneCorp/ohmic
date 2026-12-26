# The simulator in the browser

<https://cyberdynecorp.github.io/ohmic/> has Ohmic compiled to WebAssembly. Circuits are simulated on
your own computer: the page sends nothing to a server and loads nothing from others.

## From a drawing to a waveform

1. Take a part from the bar above the sheet and click to place it. Drag from a pin to draw a wire.
2. Give the circuit a ground, and an analysis such as `.tran 10u 5m` in the box below the sheet. The buttons
   under the box write one that fits the drawing; a grey one says what is missing.
3. Put a voltage probe on a wire, or a current probe on a pin. Probes choose the channels of the oscilloscope.
4. Press **Run**, or Ctrl+Enter. **Stop**, or Ctrl+., ends a long simulation.

The sheet has resistors, potentiometers, capacitors, inductors, transformers, switches, voltage and current
sources, diodes, Zener diodes, LEDs, bipolar transistors, MOSFETs, JFETs, an op-amp, and a box
for any other element. The op-amp has gain, bandwidth, slew rate and output limits, but no offset, noise or supply
current. Netlists can use every part of the [netlist reference](netlist.md) and [digital parts](mixed-signal.md).

After the first run, a changed value simulates again after a short pause, unless the last run took longer
than two seconds. The switch **Run after changes** turns this off.

## Drawing and netlist

The drawing writes the netlist, and a netlist can become a drawing. After you edit the text, open a file or choose a
netlist from the examples, the text is what runs, and both panes say so. Two buttons bring them together:

- **Draw it** makes a drawing of the netlist. Parts that the drawing has already keep their places, so a small
  change of the text moves little. Undo on the sheet brings back the drawing and the text from before.
- **Use the drawing** replaces the text by that of the drawing. Your text is kept, under **File**, **Restore**.

The drawing has the same elements, values, models, node names and analyses as the text. An element without a symbol
of its own, such as a subcircuit or a controlled source, becomes a box that keeps its statement. Models, subcircuits,
`.param` and analyses go to the box below the sheet, and so do comments. Elements inside `.if` or an included file
are not drawn; a note names them. A netlist with an error is not drawn.

An error leads to its place: a button in the results shows the component, another the line.

## Oscilloscope

| View | Shows |
| --- | --- |
| Time | Channels with their own scale and position, trigger, cursors and measurements |
| Spectrum | Level over frequency with a choice of window, scale and averages, and marked harmonics |
| Spectrogram | How the spectrum changes with time |
| XY | One channel over another |
| Bode, Nyquist | Results of `.ac` |

The values of `.op` are under **Results**. Pictures are saved as PNG and data as CSV.

## Learning and looking up

The [documentation](../index.md) is part of the page. Its netlists have a button **Run** that shows the result below them, and
one that opens them here. In the netlist editor, **Read more** beside a word leads to its page.

## Links and storage

**Copy link** packs the whole circuit into the address, up to 8,000 characters. If a drawing
with its netlist is longer, the link carries the netlist alone; if that is too long, save a file instead. Whoever opens the link gets the circuit, so do not share one that is secret. A small circuit from a link runs by
itself for at most 10 seconds; a large one waits for **Run**. The browser remembers your last drawings and netlists.

## What only the program does

Scripts (`.control`), Monte Carlo sweeps, the [terminal interface](terminal-interface.md), the
[server](server.md) and [compiled Verilog-A models](compiled-models.md) need the program on your computer. The
browser uses one processor core, and a circuit has to fit into the memory of the page.
