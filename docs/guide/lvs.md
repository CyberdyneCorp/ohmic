# Layout against schematic

`ohmic lvs` checks that a layout is the circuit of its schematic (LVS). The layout is a file in GDSII or OASIS, in which Ohmic [finds the devices itself](#layouts), or a netlist that Magic, KLayout or another
program extracted from it. Ohmic does not check the rules of a foundry for shapes (DRC). Do that first: LVS takes for granted that shapes which do not touch stay apart on the chip.

> A wrong "match" costs a chip. Before you send one to a foundry, check it with a second program, such as Netgen or KLayout.

```sh
ohmic lvs examples/lvs/inverter.gds examples/lvs/inverter.spice --process sky130
```

```text
Layout:    `inverter` of examples/lvs/inverter.gds
Schematic: `inverter` of examples/lvs/inverter.spice

  Device                       Layout  Schematic  Compared  Not compared
  sky130_fd_pr__nfet_01v8      1       1          l w       -
  sky130_fd_pr__pfet_01v8_hvt  2 -> 1  1          l w       -
  nets                         4       4

MATCH: 2 devices, 4 nets and 4 pins
```

The same with the netlist that Magic made of a layout:

```sh
ohmic lvs examples/lvs/inverter_layout.spice examples/lvs/inverter.spice
```

```text
Layout:    `inverter` of examples/lvs/inverter_layout.spice
Schematic: `inverter` of examples/lvs/inverter.spice

  Device                       Layout  Schematic  Compared  Not compared
  sky130_fd_pr__nfet_01v8      1       1          l w       ad as pd ps
  sky130_fd_pr__pfet_01v8_hvt  2 -> 1  1          l w       ad as pd ps
  nets                         4       4

MATCH: 2 devices, 4 nets and 4 pins
```

The table shows how many devices each side has, and how many are left once those in parallel and in series are joined. Read the last column, too: these parameters are given in a netlist but were not compared.

| Option | Effect |
| --- | --- |
| `-c`, `--cell NAME` | The subcircuit to compare. Without it this is the main circuit, or the only subcircuit that no other one uses |
| `--layout-cell NAME`, `--schematic-cell NAME` | The same for one side, if the names differ |
| `-p`, `--process NAME` | The process of a layout: `sky130`, `gf180mcu`, `sg13g2`, or a [file that describes one](#other-processes) |
| `--option NAME=VALUE` | What the layers do not tell about a process, see [below](#layouts). Can be repeated |
| `--join NET` | A net of a layout whose pieces will be connected outside the cell. Can be repeated |
| `-r`, `--rules FILE` | What devices are and how to compare them, see [below](#rules). Can be repeated |
| `--limit N` | How many differences of each sort to show, 20 by default |
| `--json` | The result in JSON, with all differences |
| `-d`, `--dialect PROGRAM` | The program that both netlists were written for |

The [exit code](command-line.md#exit-codes) is 0 if they match, 3 if they do not, and 2 if a file cannot be read or a layout has devices that are not supported. The schematic can also be one of [KiCad](schematics.md#kicad).

## What is compared

- **Devices and connections**, whatever the names of devices and nets inside. The hierarchy does not matter: both sides are made flat.
- **Pins of the cell**, by name but in any order. `d[3]` and `d<3>` are the same. Nets of `.global` count like pins. If no pin has the same name on both sides, the output says so: two circuits then match whatever
  is an input and what an output.
- **Sizes**, within 1 % of the larger one. A size that only one side gives is a difference. A capacitor or a diode of 2 by 5 is the same as one of 5 by 2.
- **Fingers and strips.** Transistors in parallel become one with the sum of their widths, if their lengths agree. Resistors, capacitors and inductors are joined in parallel and in series by the laws of physics. `m` counts as
  so many devices. Devices without a size that could remember it, such as bipolar transistors without an area, are not joined, and their number must agree.
- **Drain and source** of a transistor can be exchanged, and so can the ends of resistors and inductors. The plates of a capacitor cannot, as they differ on a chip.

| Kind | Compared sizes |
| --- | --- |
| `transistor` | `w`, `l` |
| `resistor`, `capacitor` | value, `w`, `l`, and `area` of capacitors |
| `inductor` | value, and `w`, `s`, `d` and `nr_r` of coils from a layout |
| `diode` | `area`, `pj`, `w`, `l` |
| `bipolar` | `area`, `w`, `l`, `we`, `le`, `nx`, `ny` |
| `cell` | All, but none that a layout decides, such as `nf` |

An empty subcircuit is a device of the kind `cell`: its pins count, and the output says that nothing else was compared.

## When they do not match

Only the answer is certain. If all connections agree, the list of sizes and pins that differ is exact. Otherwise the output names the most likely places: shorts, opens, pins at other nets, and devices without a partner.
One mistake can have several explanations. Begin with the first list, as the others often follow from it.

Sizes are listed once the connections agree. In
[this layout](../../examples/lvs/inverter_open.spice) one of two fingers does not reach the output:

```text
Devices of the layout without a partner:
  `x1`, a `sky130_fd_pr__pfet_01v8_hvt`: drain `vdd`, gate `a`, source `a_72_10#`, bulk `vdd`

MISMATCH
```

If a circuit has so many equal parts that the search does not end, the answer is `UNDECIDED`, which counts as a mismatch.

## Layouts

`ohmic extract` writes the netlist that `ohmic lvs` compares:

```sh
ohmic extract examples/lvs/inverter.gds --process sky130
```

```spice
* `inverter` of examples/lvs/inverter.gds, by ohmic extract
.subckt inverter A VDD VSS Y
X1_400_200 VSS A Y VSS sky130_fd_pr__nfet_01v8 w=0.65 l=0.15
X2_400_1500 VDD A Y VDD sky130_fd_pr__pfet_01v8_hvt w=1 l=0.15
X3_820_1500 Y A VDD VDD sky130_fd_pr__pfet_01v8_hvt w=1 l=0.15
.ends
```

The name of a device has the place of its lower left corner in nanometres. The options `--process`, `--option`, `--join` and `--cell` are those of `ohmic lvs`, and `-o FILE` names the file to write.

- **Pins** are the texts of the cell itself, on the layers that the process has for them. Texts of the cells inside have no effect. A net without a text gets the name of its highest wire and a place, such as
  `met1_245_805`.
- **One name on pieces that are not connected** is a warning, and the pieces become nets of their own, `VDD` and `VDD__2`. A comparison then fails. If they will be connected outside the cell, as the supplies of
  a standard cell are, say so with `--join VDD`.
- **Two names on one net** are a warning: a short.
- **Layers that the process does not have** are a warning, as they could be wires. With `--strict` warnings are errors.
- **Files** are in GDSII or OASIS, and can be packed with gzip.
- **Devices that are not supported** are errors with their place, as a netlist without them would be wrong.

| Process | Devices that are found | Refused |
| --- | --- | --- |
| `sky130` | Transistors, varactors, resistors of polysilicon, diffusion, p-well and metal, MIM capacitors, diodes, bipolar transistors | Extended drains, flash and resistive memory, photodiodes |
| `gf180mcu` | Transistors, resistors of polysilicon, diffusion, wells, metal 1 to 3 and the top metal, MIM and MOS capacitors, diodes, bipolar transistors | Extended drains, metal 4 and 5 as resistors, Schottky and ESD devices, capacitors of metal fingers, fuses |
| `sg13g2` | MOS transistors, also those for RF, bipolar transistors, varactors, inductors with two and three ends, resistors of polysilicon and metal, MIM and MOS capacitors, antenna diodes | Bent resistors, Schottky and ESD devices, isolated wells as diodes, capacitors for RF or of metal fingers |

Taps to a well or to the substrate connect it and are no devices, also where a foundry has a model for them (`ptap1` and `ntap1` of IHP).

### Options of GF180MCU

Some devices of `gf180mcu` have the same layers in variants of the process that differ. A layout with such a device is an error until an option says which variant it is:

| Option | Values | Decides |
| --- | --- | --- |
| `mim` | `1f0`, `1f5`, `2f0` | The density of MIM capacitors, in fF/um² |
| `mimlevel` | `m2m3`, `m3m4`, `m4m5`, `m5m6` | The metals that MIM capacitors lie between |
| `highres` | `1k`, `2k`, `3k` | The resistance of polysilicon with a high one |
| `topmetal` | `6k`, `9k`, `11k`, `30k` | The thickness of the top metal, for resistors of it |

```sh
ohmic lvs layout.gds schematic.cdl --process gf180mcu --option mim=2f0 --option mimlevel=m4m5
```

### Limits of layouts

- **Some devices are told apart only by a text**, such as the transistors for RF, MOS capacitors and varactors of IHP. Without the text a transistor for RF is a plain one, as in the rules of the foundry. A text that marks
  nothing is a warning.
- **Not found** are bipolar transistors that nobody drew on purpose, and capacitance between wires.
- **A via must lie over a wire.** One that only touches its edge does not connect it, and neither do two pieces of a wire with only a corner in common. Each such place is a warning, as the chip may connect them, and
  KLayout does. There is none if the two are connected in another way.
- **A tap that is drawn against a source** is connected to it in `sg13g2` only. In `gf180mcu` it needs metal, as in the LVS rules of the foundry, but Magic joins the two. In `sky130` it needs metal, too, as in Magic.
- **A gate that no longer divides its diffusion** gives a transistor with one net at both ends. KLayout leaves such transistors out.
- **Edges at angles other than 45 and 90 degrees** become stairs. Sizes of devices with such edges are up to 8 % off, and a warning says so.
- **Cells** can be turned by quarters and mirrored. Other angles are an error.
- **Memory:** a routed block of 53 MB with 700 000 transistors takes 6.4 s and 1.6 GB on a computer with 12 cores, and a whole chip of 256 MB with 1.8 million devices 32 s and about 8 GB.

### Other processes

A file with rules says what the layers mean. Those that Ohmic has are good examples:
[sky130.layers](../../crates/ohmic-extract/rules/sky130.layers), [gf180mcu.layers](../../crates/ohmic-extract/rules/gf180mcu.layers) and [sg13g2.layers](../../crates/ohmic-extract/rules/sg13g2.layers). A small one:

```text
# Lengths in the netlist are in micrometres.
unit 1u
layer active 1/0
layer gate   2/0
layer via    3/0
layer metal  4/0
ignore 99/*

wire sd   = active & !gate
wire poly = gate
wire cut  = via
wire met  = metal
wire bulk = active | !active
ground bulk VSS = bulk

join cut sd poly met
label met 4/1

device nch transistor = active & gate  pins edge:sd poly edge:sd bulk
```

| Statement | Meaning |
| --- | --- |
| `unit LENGTH` | What lengths in the netlist are multiples of |
| `layer NAME LAYER/DATATYPE...` | A drawn layer, at most 64 |
| `ignore LAYER/DATATYPE...` | Layers that do not matter. `99/*` stands for every datatype |
| `let NAME = PLACES` | A name for places: layers with `&` (and), `\|` (or), `!` (not) and parentheses |
| `wire NAME = PLACES` | Something that conducts. Pieces of it that share an edge are one |
| `join WIRE WIRE...` | The first wire is connected to each of the others where they lie over each other |
| `abut WIRE WIRE...` | The same where they touch side by side |
| `rim WIRE WIRE` | The second wire lies inside the first and is connected to it along its edge |
| `island WIRE = PLACES` | More places of a wire, which are not connected to the others of it, such as a substrate of its own |
| `ground WIRE NET = PLACES` | A wire that is one net at all these places, such as the substrate |
| `label WIRE LAYER/DATATYPE...` | Texts on these layers name the nets of the wire |
| `zone NAME = PLACES beside WIRE` | Places that texts can mark: each piece with the pieces of the wire around it. `beside` can be left out. Zones come behind all wires |
| `mark ZONE LAYER/DATATYPE...` | Texts on these layers mark the zone |
| `forbid PLACES : MESSAGE` | An error if there is such a place, for devices that the rules do not know. `unless marked ZONE TEXT` before the colon allows those with this text |
| `option NAME VALUE...` | What `--option` can choose |
| `when NAME=VALUE STATEMENT` | A statement that counts only with this choice. `none` stands for no choice, and `\|` stands between several values |
| `device NAME KIND = PLACES` | Each piece is a device: `transistor`, `resistor`, `varactor`, `twin-varactor`, `capacitor`, `diode`, `bipolar`, `inductor` or `tapped-inductor` |
| `pins PIN...` | Behind `device`: the pins in the order of the netlist. `edge:WIRE` touches the device from outside, `WIRE` lies at its place, `net:NET` is a `ground`. `edge:ONE\|OTHER` takes either of two wires |
| `where WIRE`, `unless WIRE` | Behind `device`: only if this wire or zone is there, or is not |
| `marked ZONE TEXT` | Behind `device`: only if this text marks the zone at its place. Capital letters do not matter |
| `unless marked ZONE TEXT` | Behind `device`: this text makes it another device |
| `lines PLACES` | Behind `device`: the strips that a coil or a varactor with fingers is measured by |
| `if w<0.42 l>=1` | Behind `device`: only with these sizes, in units. Of several devices with the same places the first that fits is taken |
| `sizes w l`, `sizes a=area`, `sizes none` | Behind `device`: what to write, of `w`, `l`, `area` and `perimeter` |

A line that begins with a space continues the one before. The two ends of transistors and resistors are pins with `edge:`, and a varactor has one of them. A capacitor can have one, too, for its lower plate. Their width is half of the edges that touch the ends, and
the length is the area by the width. Capacitors are measured as rectangles. Coils must have the
same width and distance all along, or else they are an error.

## Rules

The elements `M`, `R`, `C`, `L`, `D` and `Q` need no rule. Foundries make their devices subcircuits, and Ohmic knows those of SKY130, the transistors of GF180MCU, and the transistors, resistors and MIM capacitor of IHP SG13G2.
For a layout with `--process` it knows all devices that it finds there.
Another subcircuit without a definition is an error until a file with rules says what it is:

```spice
* A file with rules
.device my_nfet my_pfet kind=transistor
.device npn_iso kind=bipolar compare=nx,ny
.device sram kind=cell
.tolerance w=2% l=0
.tolerance my_res value=5%
.equal nmos_layout my_nfet
.leave_out fill_* tap_*
.scale layout=1u
```

| Statement | Meaning |
| --- | --- |
| `.device NAME... kind=KIND` | What a subcircuit or model is: one of the kinds above. The pins are in the usual order, such as drain, gate, source, bulk |
| `swap=no`, `parallel=no`, `series=yes` | Behind `.device`: whether the two ends can be exchanged, and whether devices are joined |
| `compare=w,l`, `ignore=nf` | Behind `.device`: the sizes to compare instead of the usual ones, and sizes to leave out |
| `.tolerance [NAME...] SIZE=SHARE` | How far a size may be off |
| `.equal LAYOUT SCHEMATIC` | A device has another name in the layout |
| `.leave_out NAME...` | Devices that do not count, such as fill cells. `layout=NAME` and `schematic=NAME` leave them out on one side only. The output tells how many |
| `.scale layout=FACTOR` | What to multiply lengths by, in place of the `.option scale` of the netlist. `schematic=` does it for the other side |

In names `*` stands for any text and `?` for one letter. A later statement wins over an earlier one.

## Netlists

- **Magic:** `extract all`, `ext2spice lvs`, `ext2spice -o layout.spice`. Do not extract parasitic capacitors for this. Magic writes `.option scale`, which Ohmic reads in the netlist itself; that of a library
  belongs to its models and has no effect here.
- **Schematics** often hold the test bench, too. Name the cell with `--cell`: sources and other elements that a layout cannot have are errors.
- **CDL** works as far as it is SPICE. `$[model]`, `$SUB=net` and `$W=1u` are errors, as ignoring them could hide a difference.
- **The first line** of a SPICE file is a title that no program reads. A title that could be a device is an error.

## How it was checked

Layouts:

- **A whole chip:** `caravel_core` of Efabless in SKY130, 256 MB in GDSII, against the schematic in its repository. Its first verdict is a mismatch, and a right one: the layout has the blank blocks for the constants
  of the user (`gpio_defaults_block` and `user_id_programming`), and the schematic has programmed ones. With the blank blocks in the schematic, and a diode in it whose size was wrong by a million set right, all 970 451
  devices and 484 043 nets match, in about a minute and 10 GB. A file with rules translates names of devices, and leaves out the value of some resistors and the area of antenna diodes. A gate with exchanged pins, put into
  the schematic, is found.
- **OASIS:** 400 files that a program made with every kind of record and repetition give the same shapes as in KLayout; circles were checked by their area. 87 real layouts, each written by KLayout in six ways, give
  the same netlist as in GDSII.
- **A routed block:** `user_proj_example` of `caravel_user_project`, made by OpenLane in SKY130, against the Verilog netlist of its cells. All 699 996 transistors, 765 diodes and 2719 nets match. A missing piece of wire
  or via, in two places, and a short put in were each found; a third piece was a second connection
  of a supply, and KLayout agrees that nothing was lost.
- **SKY130:** the 437 cells of `sky130_fd_sc_hd`. 422 give the same circuit as Magic, 9 have no devices, and 6 differ for reasons outside the connections, such as the length of a resistor for which Magic writes 0.5
  and not the drawn 0.045. KLayout's engine, with the same rules, gives the same circuit for all 437. Of 3496 cells with a random shape added or removed, Ohmic refuses 527, mostly for
  implants that make no transistor. In the others the only differences are the vias and gates under [limits](#limits-of-layouts), and wherever a via or a corner makes
  one, there is a warning.
- **GF180MCU:** all cells with supported devices in the libraries with 7 and 9 tracks match their CDL files. So do 77 of 79 layouts of capacitors, diodes, bipolar transistors and resistors
  and 11 of 11 of plain transistors in the foundry's LVS tests. The other two are a Schottky diode, which is refused, and a resistor whose layout has not the layer that its name asks for. These
  references have no pins for the wells and use older names of devices, which were translated.
- **IHP SG13G2:** 72 of 76 cells match. The others have labels without a known layer, a pin that only the layout has, or another order of transistors in series. Of 57 layouts of single devices 28 match, 26 are refused, and
  3 do not match: a varactor whose layout has a label with a wrong name, resistors with a label on no wire, and taps as devices.
- **Against another way to do it:** random layouts are compared with a slow program that divides the plane into triangles. The tests have 500 of them, and 60 000 more were tried. The test finds each of 16
  mistakes put into the program.

Netlists:


- **Against Netgen 1.5.327 on random circuits:** 3000 layouts, two of three with a mistake put in. The verdicts agree on 2994. In the other six the layout has a mistake that Netgen accepts: a finger with a loose
  end, or an additional resistor. `just compare-lvs` repeats this.
- **On real layouts:** the cells of `sky130_fd_sc_hd`, extracted with Magic 8.3.694, against their drawn schematics in CDL. Both programs give the same verdict on all 426 cells that could be compared, and find all of 1275
  mistakes put in. 342 cells match. The other 84 differ in the files themselves: most use a special narrow transistor that the schematic calls by another name, and 13 divide a stack of transistors in another way.
- **On blocks:** eight circuits of 3000 of these cells each, about 50 000 transistors, six of them with one mistake. Netgen gives the same verdicts, and Ohmic names each mistake and nothing else, in half a second. The
  transistors are those of the extracted cells; the wires between the cells were made by a program and not drawn.
- **Against KLayout:** its engine for netlists gives the same verdict on all of the 3000 random layouts, if pins must have the same names.
- **Against trying every way:** 1500 small random circuits, as a part of the tests.

Only one whole chip has been tried. When a large circuit has one wrong connection, the verdict is right but the list of devices without a partner can be long.

## What is missing

- The devices that are [refused](#layouts) in layouts.
- Stacks of transistors in series that a layout divides in another way than the schematic, and gates whose transistors in series have another order. Both are mismatches here.
- Resistors of zero ohms do not join their nets.
