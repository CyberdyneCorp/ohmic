# Characterising logic cells

`ohmic characterize` simulates the netlists of logic cells and writes what digital tools need to know about them as a Liberty file.
`ohmic compare-lib` compares two such files. This note says what is measured, how, and what is left out. The [guide](../../docs/guide/characterization.md)
shows how to use both.

## Sources

Only public descriptions were used, and no source code of another characteriser or timing analyser:

- The format: the Liberty files that SKY130, GF180MCU and IHP SG13G2 ship, the *Liberty User Guide* and *Reference Manual* that the Open Source Liberty project
  of Synopsys publishes, and the summary of the format in the documents of the SkyWater PDK.
- The method: J. Bhasker and R. Chadha, *Static Timing Analysis for Nanometer Designs*, Springer 2009, chapters 3 and 7 (tables, thresholds, slew derating,
  internal power, setup, hold, recovery and removal); N. Weste and D. Harris, *CMOS VLSI Design*, 4th edition, sections 4.4 and 10.4 (setup and hold time from
  the rise of the clock-to-output delay).

## Input

One text file, a *characterisation*, in the style of a [specification](../../docs/guide/specifications.md): the same statements with a dot, the same `.netlist`, `.title` and
`.corner`, read by the same code (`ohmic_syntax::settings`). It has no second language for netlists: the netlist is an ordinary one that brings the models
and one `.subckt` for each cell, and nothing else.

| Statement | Meaning |
| --- | --- |
| `.netlist FILE [dialect=NAME]`, `.title TEXT`, `.corner NAME ...` | As in a specification. A corner can also change a supply |
| `.library NAME` | The name in the Liberty file |
| `.supply PIN=VOLTS ... [wells PIN=VOLTS ...]` | The supply pins of the cells |
| `.thresholds delay=50% slew=20%,80% derate=1` | Where delays and slopes are measured |
| `.table slopes=... loads=... [constraints=...]` | The points of the tables |
| `.criteria degrade=10% ...` | When a constraint counts as violated |
| `.cell NAME [area=] [footprint=] [loads=] out PIN="FUNCTION" [ff ...] [latch ...]` | A cell. The inputs are the names in its functions |

Every pin of the `.subckt` must be a supply, an input or an output, so a forgotten pin is an error.

## From the function to the arcs

`Model` holds the functions as syntax trees over at most 10 inputs and one stored bit. A **situation** is a value for each input, and the stored bit. Changing one input leads
to another situation: this is an **event**. The model says for each event which outputs change. Everything follows from the list of events:

- An event that changes an output gives a delay, a slope and an energy to the arc from this input to this output. Its `when` is the state of the other inputs.
- An event that changes no output gives an energy to the input pin. If other events of this input change one, the pin has a group with zeros for their states, as in the files of IHP.
- Every situation gives a leakage.
- For a flip-flop or a latch, the stored bit follows the usual rules of `clocked_on`, `next_state`, `enable`, `data_in`, `clear` and `preset`.

An arc has a group for each `when` if there are several, and for each sense one without `when` that has the worst value of its states at each point: static timing analysis takes it if it does not
know the state. The two directions of an exclusive or are apart, because a single `non_unate` group gives a rising output the delay of the slower one whatever its input does: in OpenSTA this made
paths through the first bits of a counter up to 130 ps too long. Clocked arcs only get the worst.

Energies with several states have no group without `when`. OpenSTA, measured with one flip-flop and one exclusive or whose groups were taken out in turn, adds that of an input to the group of the
state, and takes the mean of both for an output. A flip-flop at rest with a running clock had 21.8 uW instead of 9.2 uW.

A cell without inputs, which ties a net to a supply, has a constant output and no arcs. `loads` still gives its `max_capacitance`.

**The netlist must do what the functions say.** Before anything is measured, each situation is simulated and the levels of the outputs are compared. For cells with
storage this is a walk through all situations. A difference is an error with the situation, the expected and the found level.

## A walk

Cells with storage cannot start in every situation. The simulation therefore walks: it starts where the stored bit is defined, or defines it by a clock edge, and goes from event to event until all that it has
to measure are done, the nearest one first. One walk serves all events at one pair of slope and load. Combinational cells need no walk: each pair of events, there and back, starts from
an operating point of its own.

The next event begins when the last one has settled. This is so when, in the second half of the time since the event began, the outputs stayed within 1 % of the supply of
their final level, and the currents of the supplies and inputs were constant up to 1 % of the charge that the event moved. If not, the time doubles. Nodes between closed transistors never come to
rest completely: their current falls like 1/t, so that each doubling brings the same charge, which is up to a few percent in small gates. A share of up to 5 % that no longer falls while the time
doubles is therefore rest, too. If there is no rest within 1000 times the largest slope or 1 us, whichever is longer, it is an error with cell, pin, slope and load.

## Accuracy

Unless the netlist has other values than the usual ones, the simulations use `reltol=1e-4 trtol=1 chgtol=1e-17 abstol=1e-15 vntol=1e-7 gmin=1e-15`, as charges are femtocoulombs and leakage picoamperes. Crossings of thresholds
come from a cubic polynomial through four steps. With the inverter and NAND gate of SKY130, delays then differ by at most 0.2 ps, and slopes by 0.2 %, from those with `reltol=1e-6`. Constraints compare
delays with each other, so they use `reltol=1e-3 chgtol=1e-16 abstol=1e-13 vntol=1e-6`; for the latch of SKY130 that changes none by more than the 0.5 ps of the bisection.
Ideal switches jump, unlike transistors. Netlists with them should set a smaller `reltol`.

## What is measured

- **Input.** A straight ramp, or the shape that `.waveform` gives, whose time between the slope thresholds is `slope * derate`. A straight ramp thus takes `slope * derate / (high - low)`.
- **Delay.** From the input at its threshold to the last crossing of the output at its threshold. It can be negative.
- **Slope.** Time between the thresholds around that crossing, divided by `derate`.
- **Energy.** The charge from each supply pin during an event times its voltage. The current before the event and that after it, which are leakage, are
  subtracted. The *internal* energy is what remains without the energy that tools compute from the load: `C V^2` for a rising output and nothing for a falling one. With
  `.energy load=both`, half of `C V^2` is subtracted at each edge, as in the files of SKY130; the falling energy is then negative for large loads. The sum of both edges is the same.
  What an input drives into the cell is not in it, because tools count it with the capacitance of the pin. If several outputs switch, each gets an equal part.
- **Capacitance of an input.** Charge into the pin during an event divided by the swing of the voltage, without the leakage: a mean over all events and table points, for rising and falling separately. The
  range is written, too.
- **Leakage.** Power from all supplies and inputs at the operating point of a situation. A cell with storage is simulated to get there, so its power is a mean over 50 us, 50 us after the last event; single currents have errors of up to a picoampere. Inputs count, as nothing else accounts for the current through gates. `cell_leakage_power` is the mean of
  all situations.
- **`max_transition`** of an input is the largest slope of the table. **`max_capacitance`** of an output is the largest load at which no slope exceeds it, interpolated in the table.
- **Setup.** The data come later and later until the delay from the clock to the output is `degrade` (10 %) longer than with data that come long before. Bisection finds this time, for a pair of slopes, with the smallest load.
- **Hold.** The same for the end of the data after the clock edge. The data come long before.
- **Recovery** is a setup time of the inactive edge of `clear` or `preset`. **Removal** is the time after the clock edge until which it has to stay active: the output must not leave its level by more than 10 % of the supply.
- **Latches.** Setup counts from the closing edge, with the delay from the data to the output. For hold, the output must keep its level as for removal.
- **Pulse width.** The shortest pulse of clock, enable, clear and preset after which the output still has the right level, with a delay that is at most `degrade` longer.

Bisection ends at a stated width (0.5 ps). Its first interval must have a good and a bad end; if not, it is an error.

## Numbers and threads

Each walk, each pair of events and each bisection is one job with a copy of the compiled circuit. A job depends on nothing but its input, and results come back in the order
of the jobs, so they are the same for any number of threads. Charges are summed over the steps of the engine with the trapezoidal rule, which is that of the integration.

## The format

`format` reads a Liberty file into a tree of groups and attributes with their lines. It treats the text as untrusted: the tree has a limited depth, its size follows that of the text, and
everything odd is an error with a line. `library` gives the tables a meaning, in SI units. Characterising writes the same tree.

## Comparing

`compare` takes each point of the reference and reads the new table there, with straight lines between its entries; points outside of it are counted. An arc is looked for in this order: the same pins, event
(`timing_type`), state (`when`) and sense; the only one with the same sense, as SKY130 and GF180MCU tell the two directions of an exclusive or apart by sense and IHP by state; the same state; the one for any state. If the reference has one `non_unate` table for
a state and the new file two, the larger values count; if it has an energy for any state, or for one that the new file divides into several, the mean of those does. What a timing tool would
use is thus what is compared. A table of zeros that the new file lacks is an edge that never happens, and not missing. States are the same if their functions have the same truth table.

## Left out

Each is an error if it is asked for:

- Current source models (CCS, ECSM), noise, variation (LVF, AOCV), and receiver capacitance in parts.
- Three-state outputs, pins that are input and output, clock gates with a state table, cells with several bits, scan cells whose outputs need more than one stored bit, level shifters with several supplies at the same level of importance.
- Setup and hold that depend on each other. Each is found while the other has plenty of time.
- Wire load models, area and footprint other than those that the user gives.
