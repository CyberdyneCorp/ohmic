# Characterizing logic cells

Programs for digital chips do not simulate transistors. They read from a **Liberty file** (`.lib`) how long each logic cell takes, how much energy it uses and what
a flip-flop needs at its inputs. `ohmic characterize` simulates the cells and writes this file, and `ohmic compare-lib` compares two such files.

## The first library

The netlist has the models and one subcircuit for each cell, and nothing else:

```text file=gates.sub
* An inverter with two transistors
.model nch nmos(level=1 vto=0.45 kp=280u lambda=0.08 tox=4.1n cgso=0.35n cgdo=0.35n)
.model pch pmos(level=1 vto=-0.45 kp=70u lambda=0.1 tox=4.1n cgso=0.35n cgdo=0.35n)
.subckt INV A Y VDD VSS
MN Y A VSS VSS nch w=0.6u l=0.18u
MP Y A VDD VDD pch w=1.5u l=0.18u
.ends
```

A second file stands beside it. It says what the pins are and which points the tables have:

```text file=gates.char
.title My first library
.library my_cells
.netlist gates.sub
.corner typical
.corner hot temper=125

* Pins of every cell that are supplies, with their voltages.
.supply VDD=1.8 VSS=0
* Slopes of the inputs, and loads at the outputs.
.table slopes=20p,100p loads=2f,10f

* Every cell with its outputs. The inputs are the names in the functions.
.cell INV area=4 out Y="!A"
```

These commands make a library for each corner and compare the two:

```sh
ohmic characterize gates.char --corner typical -o typical.lib
ohmic characterize gates.char --corner hot -o hot.lib
ohmic compare-lib hot.lib typical.lib
```

```text
INV
  * cell_leakage_power         cell      1 points  typical > 1000 %  largest > 1000 %  1.70035 nW, not 21.2399 fW
  * leakage_power              !A        1 points  typical > 1000 %  largest > 1000 %  1.70035 nW, not 21.2399 fW
  * leakage_power              A         1 points  typical > 1000 %  largest > 1000 %  1.70035 nW, not 21.2399 fW
    capacitance                A         1 points  typical   2.0 %  largest   +2.0 %  5.1727 fF, not 5.06939 fF
    rise_capacitance           A         1 points  typical   2.1 %  largest   +2.1 %  5.17263 fF, not 5.068 fF
    fall_capacitance           A         1 points  typical   2.0 %  largest   +2.0 %  5.17277 fF, not 5.07077 fF
    max_transition             A         1 points  typical   0.0 %  largest   +0.0 %  100 ps, not 100 ps
    max_capacitance            Y         1 points  typical   0.0 %  largest   +0.0 %  10 fF, not 10 fF
  * cell_rise                  A -> Y    4 points  typical  11.4 %  largest  +19.2 %  32.6271 ps, not 27.3818 ps, at slope 20 ps, load 10 fF
  * rise_transition            A -> Y    4 points  typical  23.0 %  largest  +34.9 %  36.1484 ps, not 26.7908 ps, at slope 20 ps, load 10 fF
  * cell_fall                  A -> Y    4 points  typical  14.3 %  largest  +19.3 %  25.4412 ps, not 21.3205 ps, at slope 20 ps, load 10 fF
  * fall_transition            A -> Y    4 points  typical  18.9 %  largest  +35.9 %  22.675 ps, not 16.6794 ps, at slope 20 ps, load 10 fF
  * rise_power                 A -> Y    4 points  typical   5.3 %  largest   +8.0 %  16.4013 fJ, not 15.1923 fJ, at slope 100 ps, load 2 fF
  * fall_power                 A -> Y    4 points  typical   6.1 %  largest  +13.6 %  -5.01192 fJ, not -5.79864 fJ, at slope 100 ps, load 2 fF
  * rise_power + fall_power    A -> Y    4 points  typical  15.9 %  largest  +21.2 %  11.3894 fJ, not 9.3937 fJ, at slope 100 ps, load 2 fF
FAIL: 15 tables in 1 cell, 10 of them beyond what is allowed (*), 0 missing
```

At 125 °C the inverter is slower and leaks more. Each line is a table: how much its points differ typically (the median), and the point that differs
most. A star marks what is beyond the allowed difference, and then the exit code is 3.

## The file

Each statement starts with a dot, as in a [specification](specifications.md). Lines that start with `+` go on, `*` starts a comment, and numbers take SPICE suffixes.

| Statement | Meaning |
| --- | --- |
| `.netlist FILE [dialect=NAME]` | The netlist with the models and the cells. It must not have elements outside of subcircuits, or analyses |
| `.title TEXT`, `.library NAME` | A comment in the Liberty file, and the name of the library |
| `.corner NAME [PIN=VOLTS] [PARAM=VALUE] [temper=CELSIUS] [lib OLD=NEW]` | A corner: other supplies, parameters, temperature or library sections. Everything behind `lib` is a pair of sections, so it comes last. With several corners, choose one with `--corner` |
| `.supply PIN=VOLTS ... [wells PIN=VOLTS ...]` | The supplies: one high and one low, and the wells if they have pins |
| `.table slopes=... loads=... [constraints=...]` | The points of the tables, with rising values. `constraints` are the slopes for setup, hold and pulse widths; without it these are the first, the middle and the last slope |
| `.thresholds [delay=50%] [slew=20%,80%] [derate=1]` | Where delays and slopes are measured. The values shown are the defaults |
| `.waveform time=... level=...` | The shape of the input edges, instead of a straight ramp: times as multiples of the slope, and levels from 0 to 1. Both edges must take `derate` from one threshold of `slew` to the other |
| `.criteria degrade=10%` | How much longer a flip-flop may take before its setup or hold time counts as violated |
| `.energy load=rise` | Which edge has the [energy of the load](#energy): `rise`, or half of it on each with `both` |
| `.cell NAME [area=] [footprint=NAME] [loads=] out PIN="FUNCTION" ... [ff ...] [latch ...]` | A cell. `loads` replaces those of `.table`. Cells with the same `footprint` can take each other's place in a layout program |

Functions are written as in Liberty files: `!A` or `A'`, `A & B`, `A * B` or `A B`, `A | B` or `A + B`, `A ^ B`, `0`, `1` and parentheses.

Every pin of the subcircuit must be a supply, an output or a name in a function; a forgotten one is an error. Before anything is measured, `ohmic` simulates every state of the
inputs and compares the outputs with the functions. If the netlist does something else, that is an error with the state and the voltage.

A cell that ties nets to a supply has no inputs: `.cell TIE area=3 out HI="1" LO="0"`. It gets its levels checked, its leakage, and the largest of `loads` as `max_capacitance`, but no other tables.

### Flip-flops and latches

The function of an output uses the stored bit `IQ`, or its inverse `IQN`:

```text
.cell DFFR area=30 out Q="IQ"
+ ff clocked_on="CK" next_state="D" clear="!RN"
.cell LAT area=20 out Q="IQ"
+ latch enable="G" data_in="D"
```

`clear` and `preset` can stand in both. If both can be active at once, `clear_preset_var1` and `clear_preset_var2` give the values of `IQ` and `IQN` then, `L` or `H`.

## What is measured

- **Delays and slopes** (`cell_rise`, `rise_transition` and the same for `fall`) of each arc from an input to an output. If they depend on the other inputs, there is a table for each state with `when`,
  and one with the worst values for programs that do not know the state; an exclusive or has one of these for each direction.
- **Capacitance** of each input: the charge of an edge divided by its voltage, as a mean over all states, slopes and loads.
- **Leakage** of each state: the power from all supplies and inputs at rest.
- **`max_transition`** is the largest slope of the table, and **`max_capacitance`** the largest load at which the output is not slower than this.
- **Setup and hold.** The data move towards the clock edge until the output takes 10 % longer than with data that come long before; bisection finds the time to 0.5 ps.
- **Recovery and removal** are the same for the end of `clear` and `preset`.
- **Shortest pulses** of the clock, the enable, `clear` and `preset`. A pulse always reaches the full supply, so it is never shorter than one whole edge.

The simulations are more accurate than usual, with `reltol=1e-4` for the tables and `reltol=1e-3` for constraints. If `.options` in the netlist has other values than the usual ones, those count.

An arc that does not switch, or a cell that does not come to rest, is an error that names the cell, the pin, the slope and the load.

A slope is the time between the thresholds divided by `derate`. The input ramp of a slope of 100 ps with thresholds of 20 % and 80 % takes 167 ps from 0 to 100 %.

### Energy

`internal_power` is the energy from the supplies during an edge, without leakage and without the energy of the load, which programs compute from the load itself. A load
`C` takes `C V²` from the supply when the output rises, and nothing when it falls. By default this is what is subtracted at the rising edge. The files of SKY130 subtract
`C V² / 2` at both edges; `.energy load=both` does the same. The energy of the falling edge is then negative for large loads. The sum of both edges does not depend on the choice.

What an input edge drives into the cell is not in `internal_power`, as programs count it with the capacitance of the pin. Edges of an input that switch no output have a table at this input.
In the states in which they do switch one, this input has zeros, because the energy is in the table of the output.
Energies that depend on the state have no table for any state beside them, because OpenSTA would add it.
If several outputs switch at once, each gets the same share.

## Options

`ohmic characterize FILE`:

| Option | Meaning |
| --- | --- |
| `-o`, `--output FILE` | Write the library to a file, instead of to the standard output |
| `--corner NAME` | The corner, if the file has several |
| `--cell NAME,...` | Only these cells |
| `-j`, `--jobs N` | Threads. 0, the default, uses every core. The numbers are the same for any count |
| `-d`, `--dialect`, `--spiceinit`, `-q`, `--strict` | As for [other commands](command-line.md) |

`ohmic compare-lib NEW REFERENCE` compares every value of the reference with the new library, between the points of the new table with straight lines:

| Option | Meaning |
| --- | --- |
| `--tolerance PERCENT` | The difference that is allowed, 5 % by default |
| `--time PS`, `--capacitance FF`, `--energy FJ`, `--leakage PW` | What is allowed on top, as small values differ by many percent without harm: 1 ps, 0.01 fF, 0.1 fJ and 1 pW |
| `--cell NAME,...` | Only these cells |
| `--brief` | One line for each kind of table of a cell |

It fails if a value differs by more, if a value or table of the reference is missing or has no point in common with the new one, or if a function is another one.
Points of the reference that are outside of the new table are counted in the line of the table, and nothing else. Cells that only the reference has are just counted.
These are left out without a failure: a leakage for a state that the new file does not have, because files name states in different ways; and `max_transition`, if the new file has none for the pin.
One file can store the inverse of what the other one stores, which is no difference if the outputs fit to it: `next_state` or `data_in` tells. If a file has neither of them, or the two store something else altogether, or the bit only toggles, the outputs `Q` and `QN` need only
fit to each other. What the cells store is not compared itself.
Pins in a `bus` or `bundle` count as missing.
Both edges of `internal_power` are compared one by one and as a sum, which does not depend on how the energy of the load is split.
If the new file has no table for a state, the one for any state is taken, and the line says so.

| Exit code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | A cell does not do what its function says, or a simulation failed |
| 2 | Errors in a file or an option |
| 3 | `ohmic compare-lib`: the files differ |
| 130 | Interrupted |

## Compared with the open PDKs

Eight cells of each of three PDKs, characterized with the netlists, models, corner, slopes, loads and thresholds of the Liberty files that they ship: an inverter, NAND, NOR, XOR, multiplexer, buffer, latch and
flip-flop with reset. The numbers are the typical (median) difference of the tables of a cell, for the best and the worst cell. None of the PDKs ships netlists with extracted wires, and those of SKY130 and
GF180MCU have no diffusion areas either.

| | IHP SG13G2, 1.2 V | GF180MCU, 3.3 V | SKY130, 1.8 V |
| --- | --- | --- | --- |
| Delays | 1.4 to 5.8 % | 1.8 to 33 % | 6 to 36 % |
| Slopes | 0.7 to 6.2 % | 2.0 to 9 % | 4 to 25 % |
| Energy, both edges of an output | 2 to 35 %, latch more | 25 to 34 % | 2 to 42 % |
| Input capacitance | 1 to 32 % | 33 to 57 % less | 5 to 43 % |
| Leakage of the cell | 5 to 7 % less | 97 to 99 % less | 10 to 84 % |
| Setup, hold, recovery, removal, each table by itself | 2 to 28 %, most at the reset of the latch | 22 to 120 %, between 4 slopes instead of 10 | 6 to 83 % |

**ngspice agrees with Ohmic on the same netlists.** At 243 points of the gates of all three PDKs, ngspice 47 has the same delays within 0.12 ps, and the same slopes within 0.1 %, at the median. The largest difference is 64 ps, at a slope of 8.6 ns in the multiplexer of GF180MCU.
It comes from the state before the edge: Ohmic lets the input rise and fall again, and these ngspice runs start at the operating point. With both
edges, ngspice has 1988.94 ps and Ohmic 1989.05 ps. In the other gates the difference is at most 3.5 ps, whose cause was not looked for. Leakage, energy and capacitance of the three inverters agree within 0.2 %, and six setup times of the flip-flop of GF180MCU within 2.4 ps.

So the differences lie in the netlists and models and not in the simulation:

- **Diffusion areas.** The netlists of IHP have them, and agree best. With an area of 0.44 µm times the width for each transistor of GF180MCU, the typical difference of the inverter falls from 2.4 to 1.1 %, that of the energy of the exclusive or from
  33 to 6 %, and that of the multiplexer from 16 to 7 %.
- **Wires** are missing in all netlists. That fits input capacitances that are too small, and delays at small loads that are too short. It was not measured, as there is no netlist with them.
- **Leakage of GF180MCU:** the shipped file has 33 pW for the inverter, where the models of the PDK give 0.2 to 0.7 pW, in ngspice too.
- **SKY130 at large loads**, where wires do not matter: the inverter rises about 15 % slower and falls about 15 % faster than in the shipped file. ngspice gives the same as Ohmic with the shipped models, so the file was
  probably made with others. That is a guess.
- **The latch of IHP** has the energy of its data in the table of the input, not in that of the output. Our input capacitances of the inverter and buffer are 31 and 24 % larger than the shipped ones, for a reason that
  we did not find.

Yosys 0.33 maps a 4-bit counter to a library that Ohmic wrote for GF180MCU: 24 cells, with flip-flops with reset, and without warnings about the file.

## In OpenROAD

Tried with an 8-bit counter of 72 to 100 cells and OpenROAD 26Q4-4490 of the image `openroad/orfs:26Q4-928-ge6d1da77a`, for SKY130 (`sky130_fd_sc_hd`, 1.8 V) and IHP SG13G2 (1.2 V), at the typical corner.
Ohmic characterized 31 and 24 cells, all that the counter uses and some for the tools to choose from, from the netlists of the PDKs. `tools/compare_openroad.py` repeats all of this.

**OpenSTA and OpenROAD read the libraries without an error**, and the flow of OpenROAD-flow-scripts takes the counter from Verilog through synthesis, placement, clock tree and routing with them.
What it says with them and not with the shipped files is that cells are absent: "master ... has signal pins but no liberty cell" for the cells of the LEF file that were not characterized, and "cell ... not found" for those on the list of
cells not to use. To be rid of them, characterize every cell.

| Flow with | SKY130, clock of 2 ns | SKY130, 1.2 ns | IHP, 2 ns | IHP, 0.8 ns |
| --- | --- | --- | --- | --- |
| the shipped file: cells, shortest period | 72, 1.79 ns | 90, 1.53 ns | 75, 1.39 ns | 100, 1.22 ns |
| the file of Ohmic | 72, 1.44 ns | 81, 1.21 ns | 73, 1.37 ns | 94, 1.20 ns |

**Delays.** One layout with the wires of OpenRCX, first in OpenSTA with both libraries, and then in Ohmic with all transistors, at the same slopes and loads.
The table has the paths in which no other input switches at the same time, 32 for SKY130 and 34 for IHP, and how much longer they are in OpenSTA than with transistors:

| OpenSTA with | SKY130 | IHP |
| --- | --- | --- |
| the shipped file | 11 to 54 %, median 41 % | 1.7 to 9.7 %, median 6.4 % |
| the shipped file, no wires on either side | 13 to 60 %, median 45 % | 2.1 to 10.6 %, median 8.1 % |
| the file of Ohmic | -1.8 to 2.5 %, median 0.1 % | -3.3 to 4.6 %, median 1.2 % |
| the file of Ohmic, no wires on either side | -1.4 to 3.7 %, median 0.4 % | -2.4 to 5.4 %, median 1.9 % |

- **Cells** make nearly all of the difference to the shipped files. It is as large without wires, and it goes away when the library comes from the same transistors. As above, these netlists lack
  the wires inside of cells, and those of SKY130 the diffusion areas, so the shipped file may be nearer to a chip. That is a guess.
- **What remains with the file of Ohmic** is about as large without wires, so wires are not its main cause. OpenSTA reads tables of edges with a fixed shape and puts a simpler load in place of the wires; how much each
  of these does was not measured.
- **ngspice** 47 gives the same edges as Ohmic, see [the layout guide](layout.md#a-file-from-openrcx).

**Power**, with the edges of the simulation as activity (`read_vcd`), over the same cycles:

| | SKY130 | IHP |
| --- | --- | --- |
| Transistors in Ohmic | 398 uW | 350 uW |
| OpenSTA, the file of Ohmic | 414 uW | 366 uW |
| OpenSTA, the shipped file | 559 uW | 529 uW |

OpenSTA adds the energy of an input for any state to the one for its state. The file of IHP has both. Without the former OpenSTA gives 397 uW with it.

### Larger designs

The [designs of 351 to 1307 cells](layout.md#larger-designs-from-openroad) rarely have a path that switches alone, so here the edges that come last at the flip-flops are traced back to the clock,
and OpenSTA tells the delay of the same path (step `trace`). How much longer it is in OpenSTA than with transistors:

| | SKY130 `gcd` | SKY130 `mac` | IHP `gcd` |
| --- | --- | --- | --- |
| Longest path, transistors | 2115 ps | 3280 ps | 2114 ps |
| the same in OpenSTA, shipped file; file of Ohmic | 2836 ps; 2106 ps | 5074 ps; 3497 ps | 2245 ps; 2189 ps |
| Shipped file, no other input switches | 29 to 56 %, median 42 % | 36 to 65 %, median 52 % | 2.0 to 9.0 %, median 6.1 % |
| Shipped file, others switch | median 51 % | 50 to 86 %, median 63 % | 4.3 to 16 %, median 7.5 % |
| File of Ohmic, no other input switches | -2.4 to 5.2 %, median -1.1 % | -2.1 to 4.7 %, median 0.2 % | -1.7 to 5.0 %, median 2.5 % |
| File of Ohmic, others switch | -0.4 to 10.5 %, median 6.2 % | -0.8 to 29 %, median 6.8 % | 1.6 to 14 %, median 4.4 % |

The longest path that OpenSTA finds, 3277 ps for `gcd`, 6246 ps for `mac` and 2566 ps in IHP with the shipped file, did not switch in these simulations. That it can is not shown.

## Time

With 4 threads of a desktop computer that was also busy with other work:

| Cell | GF180MCU, 10 × 10 points | SKY130, 7 × 7 points | IHP SG13G2, 7 × 7 points |
| --- | --- | --- | --- |
| Inverter | 0.1 s | 0.6 s | 1.0 s |
| NAND | 0.4 s | 1.2 s | 3.0 s |
| Exclusive or | 1.8 s | 6.4 s | 16 s |
| Multiplexer | 4.2 s | 13 s | 20 s |
| Latch | 8.9 s | 32 s | 141 s |
| Flip-flop with reset | 40 s | 103 s | 213 s |

Nearly all of it is the simulation of transistors. Models of PSP, as those of IHP, take longer than BSIM4. In the flip-flop, the tables take about three quarters of the time and the search for
setup, hold and pulses one quarter with 3 slopes.

## Example

[examples/cells/cells.char](../../examples/cells/cells.char) has an inverter, a NAND gate and a flip-flop with reset in a made-up 180 nm process, with two corners.

## What is missing

- Current source models (CCS, ECSM), noise, and variation (LVF, AOCV, POCV). A statement that asks for one, such as `.ccs`, is an error.
- Three-state outputs, pins that are input and output, clock gates, scan cells with several stored bits, cells with more than 10 inputs, and level shifters with several high supplies.
- `minimum_period`, and constraints that depend on each other, such as setup for a short hold. Each is measured while the others have plenty of time.
- Constraints for each state. The tables have the worst of all states.
- The search takes for granted that a later edge of the data is never better for setup than an earlier one.
- The command works in the program only: the simulator in the browser, the terminal interface, the HTTP server and Python cannot characterize. Programs in Rust use `ohmic_liberty`.
