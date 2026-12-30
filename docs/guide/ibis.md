# Chips from IBIS files

The maker of a digital chip rarely gives away its transistors. What there is instead is an IBIS file, with the ending `.ibs`: tables that tell which
currents the pins take, how fast their edges are, and what the package adds. This is enough to see the reflections, the ringing and the crosstalk of a board.
Ohmic reads these files as they are and makes an element of a netlist from each pin. The [lesson](../tutorial/board-signals.md) shows how to use it.

## What is in a file

```sh
ohmic check examples/ibis/io_cell.ibs
```

This lists the components with their pins, the selectors and the models, with the supply, the capacitance and the tables of each model, and reports mistakes
in the file. What a file has and Ohmic does not use is a warning as soon as an element uses that model or pin.

## A pin as an element

```spice
B1 vdd 0 out clock        file="io_cell.ibs" component=Demo pin=2
B2 vdd 0 in  level        file="io_cell.ibs" component=Demo pin=3 typ=slow
B3 vdd 0 pad data on seen file="io_cell.ibs" model=IO
```

A `B` with `file=` and without `v=` or `i=` is a buffer. The path starts at the folder of the netlist that has the line. The order of the nodes and the names
of the parameters are those of the `B` elements of HSPICE, after the chapter *Using IBIS Models* of its Device Models Reference Manual 2001.4.

| `Model_type` | Nodes |
| --- | --- |
| `Input` | supply, ground, pin, level |
| `Output`, `Open_drain`, `Open_sink`, `Open_source` | supply, ground, pin, input |
| `3-state` | supply, ground, pin, input, enable |
| `I/O`, `I/O_open_drain`, `I/O_open_sink`, `I/O_open_source` | supply, ground, pin, input, enable, level |

An element that drives can have two more nodes, for a clamp to the supply and one to ground with rails of their own.

- The **input** and the **enable** are signals of the logic, 0 or 1, whatever the supply of the chip is. They switch at 0.8 on the way up and at 0.2 on the way
  down. In a `.dc` and at an operating point the threshold is 0.5. A net of [digital parts](mixed-signal.md) can drive them. `Polarity` and `Enable` of the
  file count.
- The **level** is what the receiver understands: 1 above `Vinh`, 0 below `Vinl`, and between them what it was. Both count from the ground of the buffer.
- **Supplies.** The buffer holds its supply and its ground at the voltages of the file, in the chosen corner. A voltage source at the same node, or two buffers with
  different supplies, are an error. With `power=off` the voltages come from the circuit, for example through the inductance of a supply pin.
  The voltage at the pin is then [still good, but the bounce of the supply itself is only a rough picture](accuracy.md#buffers-from-ibis-files).

| Parameter | Meaning |
| --- | --- |
| `pin=`, `component=` | The pin, with its package. `component=` is needed if the file has several |
| `pair=` | The first of [two pins that are a pair](#two-pins-as-a-pair), in place of `pin=` |
| `model=` | A model, without a package. Together with `pin=` or `pair=` it chooses one of the models behind a `[Model Selector]`, whose first one is the default |
| `typ=` | The corner: `typ`, `min`, `max`, `slow` or `fast`, or its number from 0 to 4, which can be an expression, so that `.step` goes through the corners |
| `power=` | `on` or `off`, see above |
| `ramp_rwf=`, `ramp_fwf=` | What gives the rising and falling edges: 0 the `[Ramp]`, 1 the first waveform, 2 all of them. The default is 2, unlike that of the manual |
| `drive=` | `off` keeps an output off: the buffer has the nodes of an input, with the clamps and the capacitance of the pin. The default is `on` |
| `xv_pu=`, `xv_pd=` | Nodes that show how far the output pulls up and down: 0 and 1 at rest, and up to about a tenth beyond during an edge |
| `buffer=` | The type that you expect, as a check |

`min` and `max` take these columns of the file. Makers put slow chips at a low supply and high temperature into `min`, but the smallest capacitance too.
`slow` is `min` with the largest `C_comp`, `fast` is `max` with the smallest one. `nowarn` does nothing, `interpol` neither and says so, and any other
parameter of HSPICE is an error.

`.probe i(b1)` measures the current into every node; that of the pin is `i(b1:n3)`. With `power=on` the supply is inside the buffer, so its node takes no current.
The element works in `.op`, `.dc`, `.tran`, `.ac`, `.noise`, where it has no noise, and the analyses built on them.
Analyses of periodic states refuse it, because it remembers when it switched. `snsave` and `.sens` refuse it for the same reason.

## Two pins as a pair

Fast signals use two wires that move in opposite directions, and the receiver looks at the difference between them. The table `[Diff Pin]` of a file names such pins, and `ohmic check` lists them.
`pair=` makes both pins one element. It names the pin in the first column, which does not invert:

```spice
B1 vdd 0 p n data      file="lvds_cell.ibs" pair=1
B2 vdd 0 a b seen      file="lvds_cell.ibs" pair=3
R1 a b 100
```

The nodes are those of a single pin, with the second pin after the first: supply, ground, pin, inverting pin, and then the input, the enable and the level, as far as the type has them.

- One **input** drives both pins, the second one with the opposite level. Each has the model, the package and the tables that the file gives it. A `Polarity` of the model does not count in a pair.
- The **delay** `tdelay` is that of the first pin behind the second one, also of the enable. `min` and `fast` take `tdelay_min`, `max` and `slow` take `tdelay_max`. Below zero the second pin waits.
- The **level** of a receiver is 1 while the first pin is above the second one by `vdiff`, 0 while it is below by as much, and between them what it was. It compares the voltages at the dies, behind
  the packages. `vdiff` is 200 mV if the file has `NA`, and `Vdiff_ac` in `[Receiver Thresholds]` takes its place. `Vinl` and `Vinh` do not count, nor does the common voltage:
  a real receiver has a range for it, which the data sheet gives. In a `.dc` and at an operating point the level is 1 if the first pin is the higher one. A `vdiff` below 1 mV counts as 1 mV.
- A resistor between the two pins inside the chip, a model of the type `Series` with `[R Series]` that `[Series Pin Mapping]` names, belongs to the pair. Then no resistor on the board is needed.
- `typ=`, `power=`, `drive=off`, `ramp_rwf=`, `ramp_fwf=` and `buffer=` work as for one pin. `xv_pu=` and `xv_pd=` do not, as they would have to show two pins.

`pin=` still gives one pin of a pair, without the other one, its delay and the resistor. Two of them with opposite inputs do the same as a pair without a delay.
The manual of HSPICE has no element for a pair and describes the way with two buffers, so `pair=` is a word of Ohmic.

### When this is not enough

The tables of IBIS describe each pin for itself. Whether a pair of them describes the chip depends on its circuit:

- **Two separate outputs with opposite inputs.** Here nothing is missing. [Against transistors](accuracy.md#pairs-of-pins) such a pair is as good as a single pin.
- **An output that steers one current** from one pin through the load into the other one, such as LVDS. What a pin does depends on the voltage at the other one, and the table of a pin has no place for
  that. It holds for the load at which it was measured, usually 100 Ω between the pins. There the difference is good. With another end of the line, two traces of unequal
  length or no end at all, it is not, and the common voltage, which a loop in the chip controls, is only a rough picture even at the usual load. So do not use such a pair to judge emissions, a wrong
  end or the common voltage.

A file can say more, with a series element between the pins or an `[External Model]` in another language. Ohmic uses only resistors of the first and warns of everything else.

### An eye diagram

[`pair_line.cir`](../../examples/ibis/pair_line.cir) sends random bits. Its source `v(eye)` counts from 0 to 2 bits and starts again. In the browser, the XY view has `v(eye)` along the horizontal axis, so the bits in
`v(a,b)` lie above each other. `.meas` gives the least voltage in the middle of a bit.

## How it switches

The output is two current sources, one to each rail, whose tables are multiplied by shares, which are 0 or 1 at rest, and `C_comp` at the die. Two waveforms at
different loads are two equations at each moment, which give both shares. This is the method that A. Muranyi and B. Ross have described at the IBIS Summits
of 2006 and 2015. Between the points of a table the curve is smooth and never overshoots.

- With one waveform, or `[Ramp]` alone, one half takes what the other one gives up. The currents at both ends of the edge are still those of the tables, but the
  time between them is a guess, and a chip that waits before it switches does not wait here.
- Beyond a table its last line goes on. Only a clamp stays at its last current on the side where it blocks: the standard ends the table of the clamp to the supply
  at the supply, and an input takes no more current below that.
- During an edge a share can be a little below zero, which stands for charge that the chip pushes into its pin. With `power=off`, or without `C_comp`, the least
  is zero, since the voltage at the inductance of a supply would otherwise grow without end. The waveforms of the file then come back with 3 % instead of 1 %.
- Values that the file does not have for a corner, `NA`, are the typical ones, with a warning.
- If a waveform does not end where the tables end, there is a warning. The shares of the end are those of the tables.
- An edge that begins before the last one has ended starts from where the output is, once its own delay is over. A file says nothing about this case. So
  pulses shorter than the edges are only a rough picture.

[How exact this is](accuracy.md#buffers-from-ibis-files) has been measured against a cell made of transistors.

## Try it

- [`board_line.cir`](../../examples/ibis/board_line.cir): a clock from chip to chip, with and without a resistor, in three corners.
- [`tables_or_transistors.cir`](../../examples/ibis/tables_or_transistors.cir): the transistors of an output and the IBIS file that was made from them, on the same line.
- [`pair_line.cir`](../../examples/ibis/pair_line.cir): random bits over two coupled traces from pair to pair, and their eye.
- `tools/make_ibis.py` and `tools/make_pair_ibis.py` have made these files. They show how to measure a cell of your own.

In the browser, drop the `.ibs` file onto the page together with the netlist, or open both.

## What is missing

| Part of a file | What happens |
| --- | --- |
| Models of the types `Input_diff`, `Output_diff`, `I/O_diff` and `3-state_diff` | An error: the standard has them only for an `[External Model]` |
| Between two pins, `[Series Pin Mapping]`: everything but `[R Series]` | A warning; the pins work without it. A single pin gets no resistor either, with a warning |
| `[External Model]`, a model in another language | An error if the model has no tables, else a warning, and the tables are used |
| `[External Circuit]`, `[Circuit Call]` | A warning; a pin that needs them has no buffer, which is an error |
| Emitter-coupled logic, `Terminator` models, and `Series` models as a buffer | An error |
| `[Submodel]`, such as bus holds and dynamic clamps, `[Driver Schedule]` | A warning; the model works without them |
| Coupling between the pins of a package, `[Package Model]` | A warning; the resistance, inductance and capacitance of the pin are used |
| `[Receiver Thresholds]` but for `Vdiff_ac` of a pair, and the hysteresis in `[Model Spec]` | The receiver uses `Vinl` and `Vinh`, or `vdiff` |
| `[Pin Mapping]`, `[Composite Current]`, `[ISSO PU]`, `[ISSO PD]` | A warning; the current of the supply is only that of the output |
| Waveforms with an inductor or a package in their load | A warning; other waveforms or the ramp are used |
| IBIS-AMI, `[Algorithmic Model]` | A warning. It is machine code of the maker, which Ohmic does not run |
