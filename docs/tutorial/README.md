# Tutorial

Five courses teach Ohmic and the languages that it reads. They start from nothing and end with you simulating your
own circuits, with models that you wrote. You need to know what voltage, current and resistance are, and no more.

## Where to begin

| You | Take |
| --- | --- |
| Are new to circuit simulation | [Learn SPICE](#learn-spice), which teaches circuits and simulation by examples |
| Want to read and write any netlist | [The SPICE language](#the-spice-language), which goes through the language step by step |
| Want to write models of your own | [Verilog-A and Verilog-AMS](#verilog-a-and-verilog-ams), after one of the two above |
| Design boards | [Simulating a board](#simulating-a-board), after the first lessons of Learn SPICE |
| Design chips | [Simulating a chip](#simulating-a-chip), after the first lessons of Learn SPICE |

To see first where this leads, play with the [timer 555](verilog-ams/timer-555.md), the
[op-amp 741](verilog-ams/opamp-741.md), the [converter](verilog-ams/sar-adc.md), the [PLL](verilog-ams/pll.md) and the
[buck converter](verilog-ams/buck-converter.md): these lessons have sliders.

The two courses about SPICE can be read in either order. Learn SPICE is the easier start. Verilog-A builds on them:
its modules are placed in a netlist. Verilog-AMS is the larger language around Verilog-A, so it comes after it. The two courses about boards and
chips are short, and go through one design each.

## How a lesson works

Most lessons have a goal, a circuit, something to look at, something to change, and a question at the end with its
answer folded away. The circuits run on the page, except for scripts and Python, which need the program on your
computer.

- A netlist runs by itself when you reach it, and shows its result below. **Run** simulates it again. The simulator runs
  in your browser, and nothing is sent anywhere. If your browser saves data, only **Run** starts it.
- **Sliders** below some netlists move a value while the circuit runs. Thin lines show the netlist as it is in the text.
- **Try** and similar buttons below a sentence make the change that it describes, and show which lines and
  results are different. **Undo** takes it back.
- **Voltages and charges** below a drawing shows the last result on it, and turns this off again.
- Some questions have a field for your answer. **Check** compares it with the simulation.
- **Change** turns the netlist into a text field. Edit it, then press **Run** again, or Ctrl+Enter. **Undo changes**
  brings the original back. Files that a netlist reads can be changed in the same way.
- **Open in the simulator** takes the circuit to the full window, with an oscilloscope that has cursors, a trigger and
  spectra.

You cannot break anything. A circuit that makes no sense gives a message, and [lesson 13](trouble.md) explains what
such messages mean.

The lessons compare each result with a calculation by hand. Do these too: a simulator answers the question that you
asked, and only an estimate tells you whether it was the right one.

When you look for one fact and not for a lesson, use the [guide](../guide/README.md) or the
[reference](https://cyberdynecorp.github.io/ohmic/docs/reference/).

## Learn SPICE

Circuits and their simulation, in 25 short lessons.

### First steps

1. [A first circuit](first-circuit.md): what a simulator does, and a voltage divider
2. [Writing a netlist](netlists.md): nodes, ground, names, units, and the trap of the letter M
3. [Sources and time](time.md): pulses and sines with `.tran`, and time steps
4. [Capacitors and coils](rc-and-rlc.md): time constants and ringing
5. [Frequency](frequency.md): `.ac`, decibels, phase and resonance

### Semiconductors

6. [Diodes](diodes.md): `.dc`, `.model`, and a curve that spans decades
7. [Rectifiers](rectifiers.md): from a sine to a direct voltage, with ripple
8. [A transistor amplifier](transistors.md): bias, operating point and gain
9. [MOSFETs](mosfets.md): an inverter, its transfer curve and its delay
10. [Op-amps and feedback](opamps.md): subcircuits, and gain traded for bandwidth

### Working with a simulator

11. [Parameters and sweeps](sweeps.md): `.param`, `.step` and `.meas`
12. [Noise and distortion](noise-and-distortion.md): `.noise` and `.four`
13. [When a simulation fails or lies](trouble.md): messages, their causes, and wrong results without a message
14. [Models of vendors](other-netlists.md): the file for a part that you bought
15. [Scripts](scripts.md): loops and decisions with `.control`
16. [Python](python.md): run, sweep, plot and optimise a circuit from a program, and the same from C++

### Digital circuits

17. [Digital circuits](digital.md): gates, delays, unknown levels, and where digital meets analog
18. [Verilog](verilog.md): a counter and a state machine beside analog parts
19. [SystemVerilog](systemverilog.md): types and blocks that say what you mean, and warnings when it is not so
20. [Test benches](test-benches.md): modules that check a circuit at every clock and remember what they sent

### High frequencies

21. [Lines and reflections](lines.md): a cable, its echoes, and how to end it
22. [From chip to chip](board-signals.md): a driver and a receiver from an IBIS file, and a trace that needs a resistor
23. [S-parameters and matching](s-parameters.md): ports, the Smith chart, and a coupler on a circuit board
24. [Steady states](steady-states.md): `.pss` and `.hb`, for circuits that would take too long to settle

### The end

25. [Where to go next](next-steps.md): what Ohmic does not have, and how to go on

## The SPICE language

How a netlist is written, from the first line to a file of a thousand. Six lessons:

1. [The form of a netlist](spice-language/form.md): lines, names, nodes and numbers, with their traps
2. [Elements and sources](spice-language/elements.md): what the first letter means, and the waveforms
3. [Models](spice-language/models.md): `.model`, defaults, and files with `.include` and `.lib`
4. [Structure](spice-language/structure.md): `.param`, `.func`, `.subckt`, `.global` and `.if`
5. [Analyses and results](spice-language/analyses.md): what to compute, from where to start, and what to keep
6. [Dialects](spice-language/dialects.md): other simulators, and how to read an unknown netlist

All statements and elements are in the [netlist reference](../guide/netlist.md).

## Verilog-A and Verilog-AMS

SPICE connects parts. Verilog-A describes new ones by their equations: a sensor, a transistor, a whole amplifier. It
is the analog part of a larger language, Verilog-AMS, which has digital logic too. Seventeen lessons teach both.

### Analog models

Verilog-A needs no more SPICE than the first six lessons of Learn SPICE:

1. [A first module](verilog-ams/first-module.md): a resistor, and what a contribution is
2. [Nonlinear devices](verilog-ams/nonlinear-devices.md): a diode, limits of exponentials, and temperature
3. [Charges and memory](verilog-ams/charges.md): `ddt`, internal nodes, and why charge is written
4. [Sources, noise and behaviour](verilog-ams/behaviour.md): an amplifier with a bandwidth, limits and noise
5. [Events and waveforms](verilog-ams/events.md): a comparator with hysteresis and a pulse width modulator
6. [When a model fails](verilog-ams/failing-models.md): messages, jumps, checks, and published models

### Analog and digital together

The digital part of Verilog-AMS is Verilog. Read [lesson 17](digital.md) and [lesson 18](verilog.md) of Learn SPICE first,
which introduce gates and Verilog:

7. [Analog and digital together](verilog-ams/mixed-simulation.md): three ways to do it, and how time steps meet events
8. [A module with both halves](verilog-ams/mixed-modules.md): a sampler, and who owns a variable
9. [Events across the border](verilog-ams/crossings.md): `cross` for digital code, `posedge` for analog code
10. [Where the halves meet](verilog-ams/bridges.md): levels, thresholds, and connect modules of your own
11. [A complete converter](verilog-ams/converter.md): successive approximation, buses, and counting the codes
12. [When a mixed circuit fails](verilog-ams/mixed-faults.md): unknown levels, loops, coarse steps, and their messages

### Five larger models

Everything together, from a block diagram to a model with a test. The first half of the timer and all of the op-amp need only
Verilog-A:

13. [A timer 555 from its blocks](verilog-ams/timer-555.md): a latch, an oscillator, and a test bench that checks itself
14. [The op-amp 741 and its limits](verilog-ams/opamp-741.md): bandwidth, slew rate, and where a limit belongs
15. [How good is a converter?](verilog-ams/sar-adc.md): a SAR converter with ten bits, its random errors, and what a ramp and a sine tell about it
16. [A loop that locks](verilog-ams/pll.md): a PLL from its blocks, the dead zone, the damping, and why the time step matters
17. [A converter that regulates its output](verilog-ams/buck-converter.md): a power supply with switches, dead time, a digital controller and its phase margin

All that works is in the guides to [Verilog-A](../guide/verilog-a.md), [Verilog](../guide/verilog.md) and
[Verilog-AMS](../guide/verilog-ams.md).

## Simulating a board

One circuit on its way from a drawing to a design that you can trust: a regulator that makes 3.3 V from 12 V. Each of the seven lessons asks one
question about it. They need the lessons of Learn SPICE up to [number 11](sweeps.md), and the [program](../guide/getting-started.md) for some of their commands.

1. [From the drawing to a result](boards/drawing.md): a schematic of KiCad, and what has to be in it
2. [The parts behind the symbols](boards/vendor-parts.md): test the models of vendors before you trust them
3. [Will it oscillate?](boards/loop-gain.md): loop gain, phase margin, and a cure
4. [Tolerances, temperatures and limits](boards/limits.md): a specification, and the yield of many boards
5. [Let the computer choose](boards/parts-search.md): the best values, and the gaps in a question
6. [Heat and short circuits](boards/heat.md): losses, a heat sink, and the limits of a transistor
7. [A chip on the board](boards/chip-and-trace.md): an IBIS driver, its trace, and the capacitor beside it

## Simulating a chip

From one transistor of an open process to a table of delays for OpenROAD. Five lessons, which need Learn SPICE up to [number 11](sweeps.md). The circuits use a small process of our own, so they run
on the page. The lessons say how to get a real one and what we measured with it.

1. [A transistor of an open process](chips/open-pdk.md): get a PDK, and measure a transistor and a gate
2. [The corners of a process](chips/corners.md): slow and fast wafers, cold and hot, and which case is the worst
3. [The wires of a layout](chips/wires.md): a SPEF file, Elmore's rule, and a neighbour that disturbs
4. [A logic cell for OpenROAD](chips/cells.md): a Liberty file, and a path that is never used
5. [What is slow, and what helps](chips/speed.md): steps, wires, transistors at rest, and memory
