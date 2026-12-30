# Schematics from Xschem and KiCad

[Xschem](https://xschem.sourceforge.io) draws chips and [KiCad](https://www.kicad.org) draws boards. Both write a netlist for ngspice, and `ohmic run` takes it as
it is, with its analyses, its `.control` block and its models.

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
| `osdi model.osdi`, `pre_osdi` | Compiled models are not loaded. In their place Ohmic reads the [Verilog-A source](verilog-a.md) with the same name, if it is beside the file or in a folder `verilog-a` of the kit, and if the netlist uses it. Otherwise a note says what is missing |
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

### Exporting and running

*File → Export → Netlist...* of the schematic editor has a page for SPICE. The command line of KiCad does the same:

```text
kicad-cli sch export netlist --format spice -o board.cir board.kicad_sch
ohmic run board.cir -o board.raw
```

The netlist contains the analyses and other statements that stand as text in the drawing. If it has none, name one: `ohmic run -a op board.cir`.

Look at the results with `ohmic plot board.raw`, in another program for raw files of ngspice, or as a table with `-o board.csv`. KiCad has no way to show them, and its simulator always uses
ngspice.

### What the netlists can have

| In the netlist | Meaning |
| --- | --- |
| `.title KiCad schematic` on the first line | The title. It marks a netlist of KiCad, in which `/gnd` and `/0` are ground, too. KiCad sets the same in its own simulator. ngspice alone leaves `/gnd` floating unless `.spiceinit` has `set ngbehavior=ki` |
| `/out`, `/Supply/3V3`, `/~RESET`, `Net-_Q1-C_`, `+3.3VA` | Names of nets, also in `v(/out)` and in expressions such as `V=V(/in)*2` |
| `.save all`, `.probe alli`, `.probe p(R1)` | All voltages, the current into every terminal, and powers |
| `.include "/home/me/parts.lib"` | Any file, also with spaces in its name. `$NAME` and `${NAME}` stand for variables of the environment. KiCad replaces its own, such as `${KIPRJMOD}`, when it exports |
| `.model __D1 D( ... )`, `D1 a b __D1` | Models that the symbol editor writes |
| `ARV1 a w b __RV1`, `WS2`, `OT2`, `XU1` | Symbols whose reference does not begin with the letter of their element, such as `RV1` and `U1` |
| `.control` | Runs as a [script](scripts.md) |

No dialect is needed, and there is none for KiCad: apart from its ground, the netlist is one for ngspice. If the models of a board are for PSpice or LTspice, choose that
[dialect](dialects.md) with `-d pspice` or `-d ltspice`. `set ngbehavior=kiltpsa`, which KiCad has for this in ngspice, also works. What makes `/gnd` the ground is the title, and not the `ki` in this setting.

### What was tested

Of the 18 demonstrations for simulation that KiCad 9.0.7 exports, 6 run as they are. Most others name no analysis or no output, which the simulator of KiCad asks for in its window: name
an analysis with `-a`. Some stop at statements that Ohmic does not read yet, such as `temp` in an expression. The tests below were made before, without KiCad, from two sources:

- **Netlists that others published**, with the title of KiCad. We ran 223 of them that need no other file, without their scripts. 63 run in Ohmic and 70 in ngspice 47. Most of the others are boards whose symbols have no
  models, and fail in both. Of the seven that only ngspice runs, two have no parts, two have a node with no definite voltage, one starts a switch both `on` and `off`, and two have a value that
  is no number. This covers names of nets, `.save all`, `.probe alli`, `.probe p(...)`, models `__X` for `D`, `Q` (NPN), `M`, `S` and `T`, the potentiometer, and the sources
  `SIN PULSE EXP PWL AM SFFM TRNOISE TRRANDOM`. They are not in the repository, since they belong to others.
- **A netlist written by hand after the documents of KiCad**, which is a test of Ohmic. Only this one covers `/gnd` in a circuit that runs, current-controlled switches `WS2`,
  sources `F` and `H`, JFETs, PNP transistors, and `.include` with quotes.

### Example

[`kicad_relay_driver.cir`](../../examples/schematics/kicad_relay_driver.cir) is a transistor that switches a relay, written by hand in the form of KiCad.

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

- `ohmic run board.kicad_sch`: Ohmic reads netlists and not the drawings themselves. Neither does it read `.sch` files of Xschem.
- Results inside KiCad.
- The IBIS models that symbols of KiCad name. The files themselves work [in a netlist](ibis.md).
- Compiled models (`.osdi`) without their Verilog-A source.
- `.probe` of the currents of instances with digital parts, as the [reference](netlist.md#currents-voltages-and-powers) says.
