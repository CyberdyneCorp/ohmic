# Schematics from Xschem and KiCad

[Xschem](https://xschem.sourceforge.io) draws chips and [KiCad](https://www.kicad.org) draws boards. `ohmic run` reads the drawings of
KiCad themselves, and the netlists for ngspice that both programs write, with their analyses, their `.control` block and their models.

## Xschem

### Ohmic as the simulator

*Simulation → Configure simulators and tools* has a list of commands for SPICE. Put this in place of one of them:

| Purpose | Command | Boxes |
| --- | --- | --- |
| Run the netlist and show its text | `ohmic run "$N"` | *Status* |
| Also write the results of its analyses, if the netlist has no `write` | `ohmic run "$N" -o "$n.raw"` | *Status* |

Xschem puts the path of the netlist in place of `$N`, and the same without its extension in place of `$n`. Choose the command as the default and accept.
*Netlist* and *Simulate* then work as with ngspice. Xschem keeps the list in the file `~/.xschem/simrc`. There the same is, for the second command,

```text
set sim(spice,1,cmd) {ohmic run "$N" -o "$n.raw"}
set sim(spice,default) 1
```

Change these lines in the file that Xschem wrote. A file with nothing but them stops *Simulate* with an error, because Xschem then lacks its other settings.

### Results in the drawing

*Simulation → Load/Unload ngspice .raw file* loads the results for the graphs in the drawing. Those of Ohmic have the names that ngspice gives:
`v(x1.out)`, `i(v.x1.vmeas)`, `i(@m.x1.m1[id])` and `@m.x1.m1[gm]`. Leave the format binary, because Xschem does not read `set filetype=ascii`.

`.option savecurrents` saves the currents of every device, as in ngspice:

| Element | Currents |
| --- | --- |
| `R`, `C`, `L`, `B`, `F`, `G`, `S`, `W` | `[i]` |
| `I` | `[current]` |
| `D` | `[id]` |
| `Q` | `[ic]`, `[ib]`, `[ie]`, `[is]` |
| `M` | `[id]`, `[ig]`, `[is]`, `[ib]`. Transistors of BSIM and other models from foundries have `[id]` only, and one warning says how many are left out. ngspice shows 0 for the others |
| `J` | `[id]`, `[ig]`, `[is]`, `[igd]` |

In `.ac`, `.noise` and `.disto` these are the currents at the operating point, which do not depend on the frequency, except those of capacitors, which are small signals
(none in `.noise`). For the small signal in another branch, put an ammeter there or use `.probe i(r1)`.

### What the netlists can have

- Hierarchy, buses such as `d[3:0]` with names like `x2[1]`, global nets, `code` symbols at the start and the end, and every element of the library `devices`.
- Parameters of an instance that read each other, as the symbols of the design kits write them: in `ad='int((nf+1)/2) * W/nf * 0.29'`, `W` and `nf` are those of the
  transistor. As in ngspice, a name is that of the transistor if its value there is a plain number, or if it stands before `ad` in the subcircuit, and otherwise that of the drawing.
- `.save`, `.print` and `.plot` inside a subcircuit, which the ammeters of Xschem write. They get the path of the instance. `@m1[gm]` there is the
  transistor of the instance; ngspice looks for `m1` in the main circuit.
- Other statements inside a subcircuit, such as `.tran`, are an error, where ngspice runs them or not depending on the statement. Set `only_toplevel=true` in the `code` symbol of a cell that is also used in others.

### Design kits

Xschem draws with the kits of SKY130, GF180MCU and IHP SG13G2. ngspice needs a start file for them, and Ohmic reads the same one: `.spiceinit` in the folder of the
netlist, or any other with `ohmic run "$N" --spiceinit "$PDK_ROOT/$PDK/libs.tech/ngspice/spinit"`.

| In the start file | Effect in Ohmic |
| --- | --- |
| `set ngbehavior=hsa` | The [dialect](dialects.md) `ngspice-hs` |
| `set sourcepath = ( $sourcepath folder )`, `setcs` | Folders for `.include` and `.lib` |
| `osdi model.osdi`, `pre_osdi` | Compiled models are not loaded. In their place Ohmic reads the [Verilog-A source](verilog-a.md#compiled-models) with the same name, if it is beside the file or in a folder `verilog-a` of the kit, and if the netlist uses it. A note says which file it was, or what is missing. The same holds for these commands in a netlist |
| `set num_threads=8`, `set ng_nomodcheck` and the like | None, and a note names them |
| Other commands, and all that stands between `if` or a loop and its `end` | None, with a note |

`$NAME` in `.include` and `.lib` stands for a variable of the environment, such as `$PDK_ROOT`. The `.spiceinit` of the home folder is not read, so that a netlist
means the same on every computer.

We ran the test drawings of the three kits, written as netlists by Xschem 3.4.4 with copies of the symbols that contain no program text:

| Kit | Drawings | Run in Ohmic | Run in ngspice 47 | The others |
| --- | --- | --- | --- | --- |
| IHP SG13G2 | 55 | 41 | 51 | Five need the diode parameter `rsw`, which is not supported. Two start other programs, which needs `--allow-shell`. Two have nodes without a path to ground. The rest lack files or models in our copy of the kit, and fail in both programs, except one that only names a current that is not there |
| GF180MCU | 59 | 58 | 50 | One lacks models. Eight capacitors run only in Ohmic |
| SKY130 | 77 | 20 | 23 | 51 are parts of a library without models, or need cells that our copy lacks, and fail in both programs. One has a misspelt `.opton`, and one its models after `.end`; ngspice runs both. Four took longer than a minute, three of them in both programs |

Where both programs run, the results mostly agree to 1e-4 of the largest value of each, but for currents of a few nanoamperes and less and the
[known differences](differences-from-ngspice.md#different-results) of some diodes and of transistors that heat themselves. The parameters `p2 q2 p3 q3 sw_et isnoisy` of the
resistors of SKY130 and `mult` of some of its parts have no effect, as in ngspice, and give warnings.

A script that calls `reset` for each of hundreds of random runs of SKY130 is slow, because each one reads the models again: about 0.45 s. ngspice took less than a minute for
the sheet `cmos_ac_sweep` with 217 of them.

### Example

[`xschem_amplifier.sch`](../../examples/schematics/xschem_amplifier.sch) is a drawing of an amplifier, and
[`xschem_amplifier.cir`](../../examples/schematics/xschem_amplifier.cir) the netlist that Xschem wrote from it.

```text
ohmic run examples/schematics/xschem_amplifier.cir
```

## KiCad

`ohmic run` reads a schematic of KiCad itself, without KiCad and without an export:

```text
ohmic run board.kicad_sch -o board.raw
ohmic check board.kicad_sch
ohmic netlist board.kicad_sch -o board.cir
```

The first command simulates the drawing. The second one only lists errors and warnings. The third one writes the netlist that Ohmic makes of it, without `-o` on the screen.
In another folder than the drawing, the netlist names the libraries of symbols by their whole path. Files that a text of the drawing includes keep the name that they have there.
`ohmic sweep` takes a drawing, too. Give the file of the first sheet, which has the name of the project. Look at the results with `ohmic plot board.raw`, in another program
for raw files of ngspice, or as a table with `-o board.csv`.

The page in the browser opens a drawing [as it opens a netlist](browser.md): choose or drop the `.kicad_sch` files of all sheets together with the `.kicad_pro` file and the
libraries. The editor then shows the netlist. Changes there do not go back to KiCad.

### Which files

Files of **KiCad 7, 8 and 9** are read, which are those with a `version` from 20230121 to 20250114 on their first line. Others are an error: open an older one in one of these and save it. We had KiCad 9.0.7 to
compare with, so the files of KiCad 10 wait for a comparison, too. Beside the drawing Ohmic reads

- the files of the sheets that it names, and the libraries of models and IBIS files,
- the project (`.kicad_pro`) for its text variables, and for the setting that says whose models the drawing has, which chooses the [dialect](dialects.md),
- the workbook (`.wbk`) of the simulator, if the project names one.

A library in `${KICAD9_SYMBOL_DIR}` or the like is found by the variable of the environment, by that of another version, or in the usual folders of Linux. For other folders set the
variable that the message names.

### Where the analysis comes from

- A **text in the drawing** such as `.tran 1u 10m`. Texts whose lines begin with a dot are statements, and so are blocks from `.control` to `.endc` and from `.subckt` to `.ends`, and `K1 L1 L2 0.9`.
- The **workbook**. What you choose in the window of KiCad's simulator is there, and not in the drawing. Ohmic takes the analysis of each tab if the drawing has none.
- The **command line**: `-a op`, or `--add ".tran 1u 10m"` for any statement.

If the drawing has a `.control` block that only sets options, `ohmic run` does as ngspice: it runs the block, and the analyses only if something asks for their results. `-o FILE` does, and so do
`-a tran` and a `.print`.

KiCad's export leaves the workbook out. A netlist exported from such a drawing has no analysis, and the last way is the one that is left.

### What is read

| In the drawing | In the netlist |
| --- | --- |
| Wires, junctions, labels, global and hierarchical labels, power symbols | Nets with the names that KiCad gives them, such as `/out`, `/amplifier/in`, `+5V` and `Net-_R1-Pad1_`. Signs that a netlist cannot have become `_` |
| Buses, `D[0..7]`, `USB{DP DM}`, and their short names | One net for each member |
| Sheets in sheets, also the same one several times | The parts of each use, with its own references and nets |
| Symbols that are turned or mirrored, or have several units | One part |
| `Sim.Device`, `Sim.Type`, `Sim.Params`, `Sim.Pins` | The element, its model, and the order of its nodes |
| `Sim.Library`, `Sim.Name` | `.include`, and the model or subcircuit |
| `Sim.Ibis.Pin`, `Sim.Ibis.Model`, `Sim.Ibis.Diff` | [The pin of an IBIS file](ibis.md), or with `Sim.Ibis.Diff` two pins of its `[Diff Pin]`, as a buffer with the signal of the symbol |
| `R`, `C`, `L`, `V` and `I` without a simulation model | Their value: `4k7` is 4.7 kΩ, `100n`, `10uF` and `5R6` work, so do `10,000` and `1.000,5` for thousands, and what follows `;` is a note |
| *Exclude from simulation* | No part |
| *Do not populate* | The part, as in KiCad, with a warning |
| A symbol without a model | An error that names it |

Messages name the symbol and the sheet and show the place in the file, also for mistakes that only the simulation finds:

```text
error[E1507]: the symbol `D1` on the sheet `/`: the library `models.lib` has no model or subcircuit `slow`
```

A drawing from somebody else is read like any other netlist from them: it can include files, and a `.control` block in it is a [script](scripts.md).

### How it was compared

`tools/compare_kicad.py` exports a drawing with KiCad and compares parts, nodes, values, models, statements and nets with what Ohmic makes of the same file. Run it again with a newer KiCad. With KiCad 9.0.7:

- **All 36 drawings that KiCad brings along as demos have the same nets** with the same names, the largest 1800 of them. 18 are made for the simulation. In 17 of these the parts are the same, too. In `Q17ng`, KiCad cannot read the
  library of some transistors, writes the pins of two of them in the wrong order, and leaves the value `5k6;1W`, of which ngspice reads 5 kΩ.
- **Nine drawings of our own**, written by `tools/draw_kicad.py`, have every kind of transistor, source, switch, line and other part of the symbol editor, and every kind of
  connection, in the formats of KiCad 7, 8 and 9. Their netlists are the same. HiSIM_HV 1 is left out, because Ohmic has only version 2.

All 18 demos for the simulation run in Ohmic. The numbers are compared with ngspice 47, for the same netlist in both programs and 1 % of the range of each signal:

| Drawings | Result |
| --- | --- |
| Nine of our own, 363 signals | Within 0.15 %, but for the supply current at an operating point with bipolar transistors that are off, 21 pA here and 24 pA there |
| Demos `a-multi`, `generic_opamp_bip`, `ibis`, `laser_driver`, `mainsheet`, `mult_vca810`, `pspice`, `rectifier`, `sallen_key` | Agree |
| `buck_conv` | Agrees with `reltol=1e-5` |
| `Q17ng` | Agrees but for 24 currents that are zero in Ohmic and below 0.2 nA in ngspice. It has the netlist of Ohmic, since that of KiCad does not run, and takes 50 s |
| `v_i_sources` | Agrees but for six sources of random noise |
| `up-down-c`, `smps-com` | Agree but for short pulses of current and digital edges, which are a little earlier or later |
| `power_supply` | Agrees but for currents and voltages of leakage, below 4 mA for an instant and 15 µV |
| `Class-D`, `royer1` | Oscillate by themselves, so that their edges drift apart |
| `hv_converter` | 17 % in the currents of the gate, because of [`exp()` in ngspice](differences-from-ngspice.md#different-results). With the same function in both, 0.013 %. The whole demo of 120 ms takes 16 minutes, and the comparison has its first 2 ms |

For `ibis`, KiCad makes models of its own from the IBIS file and exports their names. This netlist runs in Ohmic only on a computer where KiCad has just simulated the drawing. `ohmic run ibis.kicad_sch` reads
the IBIS file itself instead.

A tenth drawing has the symbols for [pairs of pins](ibis.md#two-pins-as-a-pair), `IBIS_DRIVER_DIFF` and `IBIS_DEVICE_DIFF`. The nets and nodes are the same as in KiCad. At rest both sides of its
two drivers have the voltages that KiCad's own models have in ngspice, to the millivolt. Three things differ:

- KiCad takes the pin of the symbol for both sides, whether the file has a pair or not. Ohmic takes the two pins of `[Diff Pin]` with their packages and their delay. The symbol must name the first one, which does not invert.
- A file with a `[Ramp]` alone does not say what shape its edges have. Those of the test pass the middle 77 ps later than KiCad's, since each program guesses its own.
- The model that KiCad writes for a receiving pair does not run in ngspice.

The corner of an IBIS symbol is one for the whole file: set `vcc`, `rpin`, `lpin` and `cpin` to the same.

### Exporting from KiCad

*File → Export → Netlist...* of the schematic editor has a page for SPICE. The command line of KiCad does the same, and Ohmic runs the result as it is:

```text
kicad-cli sch export netlist --format spice -o board.cir board.kicad_sch
ohmic run board.cir -o board.raw
```

The page also has a box for an external simulator. According to the manual of KiCad, `ohmic run "%I" -o "%I.raw"` there simulates the netlist after each export. We did not try this one.

| In the netlist | Meaning |
| --- | --- |
| `.title KiCad schematic` on the first line | The title. It marks a netlist of KiCad, in which `/gnd` and `/0` are ground, too. KiCad sets the same in its own simulator. ngspice alone leaves `/gnd` floating unless `.spiceinit` has `set ngbehavior=ki` |
| `/out`, `/Supply/3V3`, `/~RESET`, `Net-_Q1-C_`, `+3.3VA` | Names of nets, also in `v(/out)` and in expressions such as `V=V(/in)*2` |
| `.save all`, `.probe alli`, `.probe p(R1)` | All voltages, the current into every terminal, and powers |
| `.include "/home/me/parts.lib"` | Any file, also with spaces in its name. `$NAME` and `${NAME}` stand for variables of the environment. KiCad replaces its own, such as `${KIPRJMOD}`, when it exports |
| `.model __D1 D( ... )`, `D1 a b __D1` | Models that the symbol editor writes |
| `ARV1 a w b __RV1`, `WS2`, `OT2`, `XU1` | Symbols whose reference does not begin with the letter of their element, such as `RV1` and `U1` |
| `.control` | Runs as a [script](scripts.md) |

If the models of a board are for PSpice or LTspice, choose that [dialect](dialects.md) with `-d pspice` or `-d ltspice`: the export does not say so, while the drawing does. `set ngbehavior=kiltpsa`, which KiCad
has for this in ngspice, also works. What makes `/gnd` the ground is the title, and not the `ki` in this setting.

Some exports of KiCad 9 cannot run in any program. Read the drawing itself then:

- The law of a resistor, capacitor or inductor stands there without braces.
- The source that measures the current for a switch has no name.
- `Sim.Device=R` without a value in its parameters loses the value.
- An unknown parameter gives a line without a meaning.

### Examples

[`kicad_preamplifier.kicad_sch`](../../examples/schematics/kicad_preamplifier.kicad_sch) is a preamplifier for two channels, which both use the sheet
[`kicad_channel.kicad_sch`](../../examples/schematics/kicad_channel.kicad_sch). [`kicad_preamplifier.cir`](../../examples/schematics/kicad_preamplifier.cir) is the netlist that Ohmic makes of it.

```text
ohmic run examples/schematics/kicad_preamplifier.kicad_sch
```

[`kicad_relay_driver.cir`](../../examples/schematics/kicad_relay_driver.cir) is a transistor that switches a relay, written by hand in the form of KiCad's export.

[`kicad_regulator.kicad_sch`](../../examples/schematics/kicad_regulator.kicad_sch) makes 3.3 V from 12 V. The course [Simulating a board](../tutorial/boards/drawing.md) takes it from the drawing to its
loop gain, its yield and its losses.

## Mistakes in the drawing

The messages name the part and say what to change in the drawing.

| Message | Change |
| --- | --- |
| ``the symbol `u1` has no model for the simulation`` | In KiCad, give the symbol a simulation model, or mark it *Exclude from simulation* |
| ``the model `dx` is not defined`` | Name the library in the simulation model of the symbol, or in a `code` symbol of Xschem |
| ``4k7``: write `4.7k` | The value of the part. ngspice reads 4 kΩ without a message, unless `ngbehavior=lt` is set |
| `10uF 25V` as the value of a capacitor | Only the value. ngspice reads 25 F |
| `DNP` as a value | *Exclude from simulation* in KiCad, `spice_ignore=true` in Xschem |
| A net with spaces or braces in its name | Another name, with a label |

## What does not work

- Files of KiCad 6 and older, and of KiCad 10 and newer.
- Libraries and other files that are stored inside the drawing (`kicad-embed://`). Name the file itself.
- Nets with two names, such as a global label beside a power symbol, can differ from KiCad when they go through several sheets. Ohmic joins all places of a power symbol or a global
  label, and nothing without one of them, a wire or a local label. KiCad sometimes joins such a net to the pin of a sheet that has only its second name, or leaves a power symbol apart whose net
  has another name on the sheet above. What it does depends on the whole drawing, so Ohmic does not follow it: the warning `W1504` names each net where KiCad may connect something else. In about
  1000 drawings of two to four sheets with names at random that KiCad connects in another way, none was without this warning. It can also come where KiCad connects the same, which is [open](../plan.md#kicad-and-ibis). Give the net one name to be sure.
  There is no warning if all global names of the net meet in one place, as where a drawing ties `VCC` to `+3V3`, and each other place has one of them: KiCad connects such a net as it is drawn.
  The same holds for signals of buses with a global name or with two names on a sheet. A second name on a lower sheet is no trouble if the net is a signal of a bus on its uppermost sheet and
  has no separate parts on a sheet. Of 10,500 such drawings at random 1,628 differed, 3 of them without the warning. A global name beside a label with the same text, `D1` and `/D1`, counts as two names.
- A bus without a label that ends at the pin of a sheet has the signals of that pin, as in KiCad. If two such buses on a sheet have signals of the same names, as with two uses of one sheet, they
  stay apart, and a wire `D1` beside them belongs to neither, even at an entry of the bus. Give the buses labels to connect them. Where their names overlap in part, KiCad connects one of them to
  the wires; Ohmic connects none, and gives the warning `W1504`.
- HiSIM_HV of version 1, symbols with the device `XSPICE`, and the kinds of models that Ohmic does not have.
- Results inside KiCad. The [plan](../plan.md#kicad-and-ibis) says what a plugin could do.
- The schematic editor of the page does not show the drawing of KiCad, only its netlist. `ohmic tui` opens netlists only.
- Drawings of Xschem (`.sch`). Ohmic reads its netlists.
- Compiled models (`.osdi`) without [their Verilog-A source](verilog-a.md#compiled-models).
- `.probe` of the currents of instances with digital parts, as the [reference](netlist.md#currents-voltages-and-powers) says.
