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
sources, diodes, Zener diodes, LEDs, bipolar transistors, MOSFETs, JFETs, an op-amp, [gates, a flip-flop and blocks with Verilog](#logic),
and a box for any other element. The op-amp has gain, bandwidth, slew rate and output limits, but no offset, noise or supply
current. Netlists can use every part of the [netlist reference](netlist.md) and [digital parts](mixed-signal.md).

After the first run, a changed value simulates again after a short pause, unless the last run took longer
than two seconds. The switch **Run after changes** turns this off.

## From KiCad

In the netlist editor, choose **File**, **Open files…** or drop files on the text: all `.kicad_sch` files of a drawing together, with the `.kicad_pro` file and the libraries that it names. The editor shows the netlist, and
**Run** simulates it. If a file is missing, a message names it; then open all of them again. [Schematics](schematics.md#kicad) says what is read. The sheet cannot show the drawing of KiCad.

## On a phone

One tab at a time shows the drawing, the netlist, the oscilloscope or the results. **Run** opens the oscilloscope, and sliders stay below every tab.

- **More** has the other commands: **Copy link**, **Docs**, **Start page** and the switch **Run after changes**.
- The rows with commands, parts and views move sideways; a row that fades at its end has more. The button beside the parts shows all of them at once.
- Knobs, measurements and the values of a part are below the screen and the sheet. Turn the phone on its side for a wide waveform.

## Sliders

Select a part and press the slider button beside a value, such as a resistance, the voltage of a source or the position of a
potentiometer. A `.param` with a plain number has a button below the statements. The slider appears at the bottom of the page, where it
stays visible beside the waveforms, also on a phone.

- While you move it, the circuit runs again and again, and the waveforms follow. Values that come too fast are left out; the last one
  always arrives. If a simulation takes more than 0.3 seconds, the circuit runs when you let the slider go, and a line above the
  sliders says so. With **Run after changes** off, a slider changes the value only.
- Scales of the oscilloscope that follow the signals do not shrink meanwhile, so that you can see a signal become smaller. **Fit**, or another change of the circuit, lets them follow again.
- The field beside the slider takes an exact value. If it lies outside of the range, the range grows.
- The button behind it opens the range: its ends, a linear or logarithmic scale, and the steps. On a logarithmic scale these can be the
  preferred values E6 to E96. Resistances, capacitances, inductances, times and frequencies start with a logarithmic range from a tenth to ten times the value.
- One movement is one step of undo.

A slider writes the value into the drawing, and with it into the netlist. Sliders are saved with the drawing and are part of a copied link. A netlist
without a drawing has none, an expression such as `{2*r}` cannot have one, and a parameter that `.step` changes is left out. There is room for 20.

## Logic

The bin has an inverter, a buffer, AND, NAND, OR, NOR and XOR gates with two inputs, and a D flip-flop. They connect to analog parts
without anything between: an input is 1 above the middle of the levels, and an output has 50 Ω. Each part has its delay, in whole picoseconds, and its levels, 0 V and 5 V
at first. Wires between digital parts alone carry 0 and 1 and no voltage. A flip-flop takes `D` when its clock rises; the
output with a circle is the opposite of `Q`.

**Block with Verilog** is the part marked V. Its source is a field below the sheet, or a file of your computer. The ports of the module
become the pins: inputs at the left, outputs at the right. They follow while you type. Values for its parameters, such as `bits=8`, go to
the last field. A parameter that sets the
width of a port needs a plain number there. What the simulator reads of Verilog is in the [guide to Verilog](verilog.md).
A file that ends in `.sv` is read as [SystemVerilog](systemverilog.md). Ports of enumerations, vectors and packed structures that the source defines have a pin or bus of their size.

- A vector such as `q[3:0]` has one pin at first, and its wire is thick: a bus. Give it a label, such as `q`, and take its bits with the labels
  `q3` to `q0`, where `q0` is always the lowest. Two buses connect if they have equally many bits. A voltage probe on a bus shows
  its bits in the oscilloscope, which can also show their number. Two buses whose names give a bit the same name, such as `a` with 16 bits and `a1`, are
  refused.
- **Vectors have** changes that to a pin for each bit.
- Several blocks can use the same file. Its text is then the same for all of them.
- The gates write their modules into a file `gates.v`, and blocks write theirs beside it. Both are tabs of the netlist. An edit there counts as an
  edit of the netlist: **Draw it** brings it into the drawing.

"Counter with LEDs", "Digital-to-analog converter", "Oscillator with gates" and "Four gates compared" are drawings to start from.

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

An `N` element whose module stands in a file beside the netlist becomes a block with Verilog, with a pin for each bit. A vector that had one pin in
the drawing before keeps it, as long as its nodes are still the bits of one bus. If the width of a port cannot be told from its text, because it needs
a function for example, the element becomes a box, and so does one inside of a subcircuit with its subcircuit.

An error leads to its place: a button in the results shows the component, another the line.

## Moving charges

After a run with `.tran`, charges move along the wires in slow motion, in the direction of the conventional current, from
plus to minus. The colour of a wire is its voltage: grey at 0 V, orange above, blue below. Below the sheet are play and
pause, a slider for the time, how much time passes in a second, and repeat. The values on the sheet are those of this
time, and a line marks it in the oscilloscope. With `.op` alone the charges move steadily; other
analyses have nothing to show. With `.step` you see the first point.

**The speed is not in proportion to the current** at first: ten times the current looks 1.6 times as fast, so that
the base current of a transistor and the current of its supply are both visible. Choose **True speeds** to compare
currents by eye. Charges that hardly move are faint.

The button **Show currents**, or the key C on the sheet, turns this off and on, and the browser remembers it. It starts off
if your system asks for less motion. Wires that form a loop share the current by their length. The op-amp has no supply
pins, so its output current comes from inside of it. A part that is a box shows its currents outside only. The currents of
transmission lines and digital parts are not known, also inside of a box, nor those of parts that you add as statements
instead of drawing them. They leave the sheet at the label of the net; a net without a label then shows no charges, and a
note says so.

## Oscilloscope

| View | Shows |
| --- | --- |
| Time | Channels with their own scale and position, trigger, cursors and measurements |
| Spectrum | Level over frequency with a choice of window, scale and averages, and marked harmonics |
| Spectrogram | How the spectrum changes with time |
| XY | One channel over another |
| Bode, Nyquist | Results of `.ac`, `.sp` and `.stb` |
| Time, for `.env` | The size `vm(out)` of an envelope, and its parts `vr(out)` in phase and `vi(out)` in quadrature. In the XY view the parts draw the way from symbol to symbol |
| Bode, for `.pac` and `.pxf` | The results over the offset, and in the table of all products a curve for each |
| Bode, for `.env` | The spectrum around the carrier |
| Smith chart | [Contours of a load-pull](#contours-of-a-load-pull), and the reflections `s_1_1`, `s_2_2`, ... of `.sp` over frequency |
| Curves | Swept values, and the columns of `.loadpull` by the number of the point |

Digital signals stand below each other at the top of the time view. Voltages and currents on the same screen get the room below them,
until you turn their knobs. The values of `.op` are under **Results**. Pictures are saved as PNG and data as CSV.

### Comparing runs

**Keep** leaves the curves of the last run on the screen, behind those of the next ones. They are thin and dashed. The line below the screen has
their name, which you can change, and **Drop** takes them away. A drawing with sliders gives the name: the values that they had. Keeping again
replaces the curves, so there is one kept run at a time, until you open another circuit.

- This works in the time view, in spectra, for frequency responses and for swept curves, also if the runs have different lengths or time steps, and while a slider moves. A
  spectrogram, a load-pull and the numbers of a bus show the present run only.
- Scales and axes leave room for both. With `.step`, a curve belongs to the kept one of the same step.
- **Cursors** gives three rows for each curve: the value now, the kept one, and their difference (now minus kept). Under the pointer, the kept value stands in brackets.
- The CSV file has the kept run after the present one, with its name in the column `step`.
- A kept run has at most 4 million numbers (32 MB). Of a larger one only the channels are kept, and the page says so; if even they are too long, nothing is.

### Buses

A bus shows several bits as one number over time. The vectors at the pins of [Verilog modules](verilog.md) come up by themselves.
For others write the bits, the highest first, below the channels: `d[7:0]` for `d7` to `d0`, or `sum=c,s1,s0`. Voltages work too: they
count as 1 above the middle of their common range, or above the voltage after `@`, as in `d[7:0]@1.2`.

- Numbers are hexadecimal, unsigned, signed or binary. `x` is an unknown digit and `z` one that nothing drives. If only
  some bits of a digit are like that, the letter is a capital one.
- **Bits** opens the bus into its bits.
- Where changes are too close to draw, there is a filled band. Zoom in to see them.
- The cursors read the numbers. The table below the screen lists the values that are on it, also for a screen reader.

**VCD** saves the digital signals and the buses for waveform viewers, with every change, and the analog channels that are on, as
real numbers. It is the file of [`ohmic run -o`](command-line.md#value-change-dumps), except for simulations beyond 9 s: there the page counts time in
10 fs, and in 100 fs beyond 90 s, where the program keeps 1 fs up to 2.5 hours. A page has fewer digits for whole numbers.

### Contours of a load-pull

The results of [`.loadpull`](analyses.md#load-pull) open as a Smith chart around the `z0` of the pulled port, as in the example
"Load-pull of a bipolar amplifier".

- Solid lines belong to one quantity and dashed lines to another: output power, transducer gain, power gain, efficiency or power-added
  efficiency, and with [two tones](analyses.md#two-tones) also their products and the intercept. They lie at round levels in steps that you can choose, and at most the 12 best are drawn, which
  are the lowest for the products.
- Dots are the points that were solved. The filled diamond and the open square are the best places from `loadpullinfo`, with their
  reflection coefficient and impedance in the table below. Without that table the best point of the grid counts.
- The pointer reads the reflection coefficient, the impedance and both quantities. **Marker** does the same at a place that stays: press or
  drag it on the chart, or turn **Magnitude** and **Angle** with the arrow keys.
- Between four neighbouring points of the grid the values follow a smooth surface through them, powers and gains in
  watts and not in decibels. It never goes beyond the highest and the lowest solved point, so at a sharp optimum between points it reads less than the table.
- A point without a solution is a cross, and the cells around it stay empty. If no whole cell is left, there are no lines, and the text below says so. Whole lines without a solution at the end of the grid only
  make it smaller; the text below still counts their points.
- Places between the grid and the rim stay empty too: a rectangular grid ends there in steps, a polar one up to magnitude 1 does not.
- There are no lines, and no values between the points, where all points lie on one circle or on two straight lines: a single ring, or
  only four angles in steps of 90 degrees, also with a point in the middle. Surfaces of many shapes go through such points, and the text below
  says so. Three values in each direction of a rectangle are enough, or five angles with two magnitudes, one of which can be 0.
- With `.step`, the contours are those of the measured step. Small symbols show how the best places of the other steps move, and all
  steps have the same levels.
- PNG saves the chart, and CSV the solved points of the steps on the screen.

For `.sp`, the numbers on the chart are multiples of the `z0` of the port, which the results do not contain. The dots are the first and
the last frequency, and the pointer names the frequency of the nearest point.

## Learning and looking up

The [documentation](../index.md) is part of the page. Its netlists have a button **Run** that shows the result below them, and
one that opens them here, also after you changed them. The [lessons](../tutorial/README.md#how-a-lesson-works) run by themselves. A changed netlist that is too long for an address goes through the storage of
the browser instead; if that is full or forbidden, the page says so. In the netlist editor, **Read more** beside a word leads to its page.

## Links and storage

**Copy link** packs the whole circuit into the address, up to 8,000 characters. If a drawing
with its netlist is longer, the link carries the netlist alone; if that is too long, save a file instead. Whoever opens the link gets the circuit, so do not share one that is secret. A small circuit from a link runs by
itself for at most 10 seconds; a large one waits for **Run**. The browser remembers your last drawings and netlists.

## When the simulator does not load

A short break of the connection does no harm: the page tries the download of the simulator again, for about 6 s. After that it says
that the simulator could not be downloaded. Your circuit is still there. Check the connection and press **Run**.

## What only the program does

Scripts (`.control`), Monte Carlo sweeps, runs on a GPU, the [terminal interface](terminal-interface.md) and the
[server](server.md) need the program on your computer. The
browser uses one processor core, and a circuit has to fit into the memory of the page.
