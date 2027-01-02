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
| `--black-box NAME` | Compare only the pins of these cells, see [below](#cells-as-black-boxes). `*` and `?` stand for any text and any letter. Can be repeated |
| `-l`, `--library FILE` | The cells that the schematic uses, in SPICE or CDL. Can be repeated. For a [schematic in Verilog](#schematics-in-verilog) it can also be in Verilog |
| `-r`, `--rules FILE` | What devices are and how to compare them, see [below](#rules). Can be repeated |
| `--limit N` | How many differences of each sort to show, 20 by default |
| `--flat` | Compare every device of the whole circuit, also in [cells that repeat](#cells-that-repeat) |
| `--json` | The result in JSON, with all differences |
| `-d`, `--dialect PROGRAM` | The program that both netlists were written for |

The [exit code](command-line.md#exit-codes) is 0 if they match, 3 if they do not, and 2 if a file cannot be read or a layout has devices that are not supported. The schematic can also be [in Verilog](#schematics-in-verilog), as place and route writes it, or one of [KiCad](schematics.md#kicad).

## What is compared

- **Devices and connections**, whatever the names of devices and nets inside. The hierarchy does not matter: the answer is that for flat circuits.
- **Pins of the cell**, by name but in any order. `d[3]` and `d<3>` are the same. Nets of `.global` count like pins. If no pin has the same name on both sides, the output says so: two circuits then match whatever
  is an input and what an output.
- **Sizes**, within 1 % of the larger one. A size that only one side gives is a difference. A capacitor or a diode of 2 by 5 is the same as one of 5 by 2.
- **Strips of one resistor.** In the models of the open PDKs `s` (GF180MCU) and `b` (SG13G2, the number of bends) multiply the length. So three strips in series match one resistor with `s=3` or `b=2`. Of a
  device that is not a resistor of these PDKs, such a parameter is listed as not compared. The short pieces that the bends of SG13G2 add to the length are not counted.
- **Parameters without effect**, such as a misspelled one of a cell, are a warning, as in `ohmic run`.
- **Fingers and strips.** Transistors in parallel become one with the sum of their widths, if their lengths agree. Resistors, capacitors and inductors are joined in parallel and in series by the laws of physics. A ring of them at one net becomes one device with both ends there. `m` counts as
  so many devices. Devices without a size that could remember it, such as bipolar transistors without an area, are not joined, and their number must agree.
- **Drain and source** of a transistor can be exchanged, and so can the ends of resistors and inductors. The plates of a capacitor cannot, as they differ on a chip. A [rule](#rules) can name other pins with the same function.

| Kind | Compared sizes |
| --- | --- |
| `transistor` | `w`, `l` |
| `resistor`, `capacitor` | value, `w`, `l`, and `area` of capacitors |
| `inductor` | value, and `w`, `s`, `d` and `nr_r` of coils from a layout |
| `diode` | `area`, `pj`, `w`, `l` |
| `bipolar` | `area`, `w`, `l`, `we`, `le`, `nx`, `ny` |
| `cell` | All, but none that a layout decides, such as `nf` |

An empty subcircuit is a device of the kind `cell`: its pins count, and the output says that nothing else was compared.

### What was not checked

A match can be true and still not cover everything. What it does not cover is in the verdict, in a list above it, and in `not_checked` of the JSON:

```text
MATCH: 1 device, 3 nets and 3 pins. Not checked: the inside of `ram`
```

| Entry | Meaning | With `--strict` |
| --- | --- | --- |
| ``the inside of `ram` `` | A black box: only its pins were compared | Allowed, as a rule or an empty definition says so |
| `` `fill_1`, left out by a rule `` | The devices do not count, whatever they are connected to | Allowed, as a rule says so |
| ``that the `pwell` in black boxes is connected to `iovss` `` | Only contacts inside of black boxes connect this net to the substrate or a well, and others to the same one. They count as separate | Allowed, as a black box was asked for |
| ``what the `nw` of `pad` is connected to`` | A well or the substrate of a [black box](#cells-as-black-boxes) has no text | Refused |
| ``what touches `met3` of `pad` where it has no text`` | Another black box touches a wire without a text | Refused |
| ``whether `pad` connects the pieces of its pin `vdd` `` | A net outside reaches only one of several pieces of a pin | Refused |
| ``what reaches tiny pieces of `pad` `` | A black box has pieces smaller than a unit of the file, and a wire at one of them is not noticed | Refused |
| `the names of the pins` | No pin has the same name on both sides, as for two circuits without pins | Allowed |
| ``the order of the bits of `d` of `ram` `` and ``the order of the pins of `ram` `` | [Guessed](#libraries), as no file has it | Refused |

`--strict` refuses what Ohmic had to assume by itself, as each such entry comes with a warning, and allows what the files and rules say. So read the verdict line even then. Sizes that were not compared are in the last column of the table.

## Schematics in Verilog

The netlist that place and route writes, as OpenROAD and OpenLane do, can be the schematic without a conversion. `--library` gives its cells:

```sh
ohmic lvs examples/lvs/inverter.gds examples/lvs/inverter.v --process sky130 \
  --library examples/lvs/cells.spice --rules examples/lvs/supplies.rules
```

```text
Layout:    `inverter` of examples/lvs/inverter.gds
Schematic: `inverter` of examples/lvs/inverter.v

  Device                       Layout  Schematic  Compared  Not compared
  sky130_fd_pr__nfet_01v8      1       1          l w       -
  sky130_fd_pr__pfet_01v8_hvt  2 -> 1  1          l w       -
  nets                         4       4

MATCH: 2 devices, 4 nets and 4 pins
```

A file with the ending `.v`, `.vg`, `.vh`, `.sv` or `.verilog`, or with lines that begin with `module` and `endmodule`, is Verilog. Every module becomes a subcircuit, and everything else in this guide holds as for SPICE.

**What is read:** modules with both styles of ports, wires and vectors, slices, concatenations and repetitions, constants, `supply0` and `supply1`, `assign` between nets, instances with pins by name or by order, open pins, `\\escaped ` names,
comments, attributes, and parameters of instances. **Everything else is an error with its line**: `always`, `initial`, operators, gates, functions, tables and delays are behaviour and no connections.

### Supplies

Such a netlist often has no supplies. A rule says which net the pins of the cells are at, and which net a constant is:

```spice
.supply VDD VPWR VPB constant=1
.supply VSS VGND VNB constant=0
```

- **The first name is the net**, and the others are pins of cells, where `*` and `?` stand for any text. A module that has a port of this name uses it. Otherwise it is one net of the whole circuit, as with `.global`, and counts like a pin.
- **The rule only fills gaps.** A pin that the Verilog connects stays as it is. One of a rule that the Verilog leaves open, as with `.VPWR()`, is an error.
- **A supply pin that is neither in the Verilog nor in a rule is an error** (`E1611`) and no open pin. These are pins that a library uses as the bulk of a transistor or has as a supply, or with names such as `VDD`, `VGND` or `VNW`.
- **A constant `1'b0` or `1'b1` without a rule** is an error, too (`E1612`). So are `supply0` and `supply1`. With the rules above, `supply1 VDD;` declares the net `VDD` of the rule.

### Libraries

| Case | What happens |
| --- | --- |
| A cell is in no file | An error. `.device NAME kind=cell` makes it a black box, and `.leave_out` ignores it |
| The cell does not have the pin | An error |
| Nothing says what a pin is at | A warning (`W1601`), and the pin is open. `.y()` says that this is meant, and gives no warning |
| Two modules or two cells of one name | An error, also if the names differ only in capital letters, which SPICE ignores |
| Two nets of a module differ only in capital letters | They stay two nets |
| A module without a content in a file for `--library`, as in `sky130_fd_sc_hd__blackbox.v` | It only tells the order of the pins and bits of a cell. Supplies such as `supply1 VPWR;` in it are no pins |
| A black box in Verilog has pins by name | They are compared by name. A module without a content in a file for `--library` gives their order and the order of their bits |
| A black box has pins by order, or a vector at a pin whose bits nobody declares | Its first bit is taken as the highest. A warning (`W1602`) says so, and `not_checked` names it |
| `.option scale` in a library | It has no effect, as in an included file. Use `.scale schematic=1u` if lengths are in micrometres and the process does not expect that |
| Elements outside of the subcircuits of a library | They are not read, with a warning |

`d[3]` of Verilog is the pin `d[3]` or `d<3>` of the layout or the library, also for black boxes.

**Two ports at one net**, by `assign` or in a cell, are one net in the layout, with one name. They match if the layout has a text for either of them, and are a short if the layout has two nets. If the schematic has two nets and the layout one, that is a
short as well.

### Netlists of OpenROAD

- **Write all cells.** The usual `6_final.v` has no decoupling, antenna or fill cells, whose transistors and diodes are in the layout, so the verdict is a mismatch. `write_verilog` without `-remove_cells` writes them.
- **With supplies:** `write_verilog -include_pwr_gnd` connects them by name. Then `.supply` is only needed for wells without a pin in the netlist.
- **Unused outputs** are not written by OpenROAD at all, such as the second output of an adder. Each such pin of a cell is the warning `W1601`, so `--strict` refuses most large blocks. Read the list: it should have outputs only.
- **Fill and taps** have no devices. `.leave_out *fill* *tap*` leaves them out, and the verdict names them.

### Limits of Verilog

- A design in several files: the first is the schematic, and the others are given with `--library`. `` `include `` is an error.
- A cell of a library in SPICE cannot use a module of the Verilog.
- SystemVerilog beyond what Verilog-2005 has, such as interfaces, is an error. So are one signal in two ports, as in `(.a(n), .b(n))`, and `defparam`.
- Parameters of an instance go to a cell in SPICE, with a warning if it has none of this name. For a module they are an error.
- The layout cannot be in Verilog.

## Cells that repeat

A memory has thousands of equal cells. If both netlists call a cell of the same name many times, Ohmic compares its inside once, and each call then counts as one device with the pins of the cell. The output names these cells:

```text
Cells compared once for all their calls:
  `block`, called 1000 times
```

**The verdict, the numbers and the warnings are those of the flat circuits.** Only a match is ever taken from the cells, and with a proof for each of them and for the circuit around them. In every other case both circuits are
made flat and compared again, so a mistake has the name of its place in the whole circuit, such as `x7.x3.m4`. `--flat` does this at once. Use it if you want to check Ohmic itself.

| Case | What happens |
| --- | --- |
| A parameter of a call, or one of the circuits around it that the cell uses | Calls with other values are another cell, which is compared on its own |
| Two pins of a call at one net, or a pin at a net of `.global` | The same |
| A transistor, or another device that could be in parallel with one outside, has all its pins at pins of the cell | It is compared beside the cell, in each call |
| A resistor, or another device that could be in series with one outside, is between a pin and the inside | This cell is made flat |
| The cells of one name differ, or their pins have other names | This cell is made flat. What it calls can still be compared once |
| A cell has another name in the layout | It is made flat, unless `.equal` names it |
| Only one netlist has the cell, as a layout from GDSII, which has no cells | It is made flat |
| Calls differ, as where the layout exchanges two inputs of a symmetric cell | All is made flat |
| Sizes agree only at the very edge of their tolerance | All is made flat |
| Calls with so many different parameters that reading each cell once saves little | All is made flat |

Ohmic does not try this where it would save less than three quarters of the devices. A try that ends with flat circuits costs time of its own: 0.01 s on
0.07 s for a memory with 6300 transistors, and 4 to 18 % for those with 10 000 to 145 000.
Cells that are called with a thousand or more values of a parameter cost the most, 15 to 25 %.

There is one difference. If a circuit has so many equal parts that the flat search gives up, the answer with `--flat` is `UNDECIDED`, and the cells could still prove a match. No circuit that does this has been found.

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
- **A net that only the substrate or a well holds together** is a warning with the names or places of its pieces, as these have thousands of ohms. A piece counts if a device or a text uses it, so a ring of taps
  without a wire is none. Say `--join VSS` if the pieces will be connected outside the cell.
- **Shapes that change a device and are not read** are a warning: in `gf180mcu` and `sg13g2` a source or drain without silicide, whose resistance the netlist does not have, in `gf180mcu` the implants for
  protection (ESD), Zener diodes, high resistances and other voltages, and in `sky130` the markers of capacitors of metal fingers and of inductors, the implant of flash memory, and fill over a circuit.
- **Diffusion with both implants, or with none,** is read as no conductor where silicide does not cover it, which is always so in `sky130`. That is a warning, too.
- **Files** are in GDSII or OASIS, and can be packed with gzip. At most 500 cells can lie inside each other, and the plane can have 2 billion corners and copies of cells. A routed block with 71 000 transistors has 5
  million corners. The limits stop absurd files, and not all that are too large for a computer: each corner takes about 200 bytes, so 100 million need 20 GB.
- **Devices that are not supported** are errors with their place, as a netlist without them would be wrong. If they are in a cell of their own, such as a pad, [`--black-box`](#cells-as-black-boxes) compares only its pins.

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

### Cells as black boxes

A cell can hold what Ohmic refuses, such as the devices against static discharge in a pad, or come without a schematic. `--black-box` compares only what its pins are connected to. In
[this chip](../../examples/lvs/pads.gds) an inverter lies between two pads, which have a transistor with an extended drain:

```sh
ohmic lvs examples/lvs/pads.gds examples/lvs/pads.spice --process sky130 --black-box 'esd_*'
```

```text
Layout:    `chip` of examples/lvs/pads.gds
Schematic: `chip` of examples/lvs/pads.spice

  Device                       Layout  Schematic  Compared  Not compared
  esd_pad                      2       2          -         -
  sky130_fd_pr__nfet_01v8      1       1          l w       -
  sky130_fd_pr__pfet_01v8_hvt  2 -> 1  1          l w       -
  nets                         6       6

Only the pins and sizes of `esd_pad` were compared.

Not checked:
  the inside of `esd_pad`

MATCH: 4 devices, 6 nets and 4 pins. Not checked: the inside of `esd_pad`
```

The option works for `ohmic extract`, too, which writes each black box as a call and an empty `.subckt`. In a file with rules, `.black_box esd_* ram` does the same. Put quotes around a name with `*`, or the shell replaces it.

- **Both sides** are affected: what the schematic has inside of the cell does not count either. If a cell has other pins there than in the layout, that is an error that names them. Pins are compared by name, whatever their order.
- **The pins** are the texts of the cell itself, as for a whole layout. Texts of cells inside of it, and of the outside over it, give it no pin. A cell without any text on a wire is an error.
- **A name that fits no cell** is an error, and so is the name of a device of the process. Cells inside of a black box do not count. A name with `*` or `?` is only for cells: `sky130_*` leaves the transistors of SKY130 what they are.
- **Turned, mirrored and in arrays:** each copy is a device of its own. In the netlist its name has the place of its corner.
- **A black box cannot hide a mistake outside**, and nothing about its inside is known. A short or a missing via in it stays unseen, so check the cell alone, or trust its maker.

The wires of a black box are still read, as the outside can touch them anywhere. So it makes no difference where a wire reaches a pin, and pads in a ring are connected where they touch. What could make the answer wrong is reported with its place:

| Place | Report |
| --- | --- |
| A wire outside reaches one of the black box that has no text | An error, as no pin tells what it is |
| A shape outside makes a device with one of the black box, or changes, cuts or covers a device or a wire in it, such as polysilicon over its diffusion | An error |
| A well outside that changes what a contact or a device inside lies in | An error |
| A device lies over the border of the cell | An error |
| A pin has several pieces that the cell does not connect, and different nets reach them | An error |
| The same, and a net reaches only one of them | A warning, as the cell may need all of them |
| Two black boxes touch, and one has no text there | A warning |
| A well or the substrate of the cell has no text | A warning, as no pin tells what it must be connected to |
| A text of the cell is on no wire | A warning |

Metal that crosses above a black box without touching its metal is allowed.

- **Supplies through the substrate:** taps in two pads can connect two grounds, such as `vss` and `iovss`, by thousands of ohms. Nets that only contacts inside of black boxes hold together like this stay apart. The list of what was not checked has
  them. Contacts outside count as always.
- **`--strict`** allows black boxes, and refuses all warnings of this table. Pads of IHP SG13G2 have no text for their wells, so a ring of them passes only without `--strict`: then read the warnings.
- **The schematic** needs a `.subckt` with the names of the pins, which can be empty. Sizes at its call are compared, and a layout has none, so leave them out with `.device NAME kind=cell ignore=SIZE`.
- **Supplies inside of pads:** in GF180MCU the pad for `DVDD` also has the rail of `VDD`, and that for `DVSS` the rail of `VSS`. In a ring with these pads they are one net, which the CDL of the foundry does not say.
- **Time and memory** do not get less, as the wires inside are read.

### Limits of layouts

- **Some devices are told apart only by a text**, such as the transistors for RF, MOS capacitors and varactors of IHP. Without the text a transistor for RF is a plain one, as in the rules of the foundry. A text that marks
  nothing is a warning.
- **Not found** are bipolar transistors that nobody drew on purpose, and capacitance between wires.
- **A via must lie over a wire.** One that only touches its edge does not connect it, and neither do two pieces of a wire with only a corner in common. Each such place is a warning, as the chip may connect them, and
  KLayout does. There is none if the two are connected in another way.
- **A tap in the same diffusion as a source or drain** is connected to it in `gf180mcu` and `sg13g2`, where silicide covers both. It is not where the silicide is blocked (49/0 and 28/0) over the border. If the
  block ends just at the border, they are apart, with a warning. In `sky130` a tap needs metal, as in Magic. The netlists of the LVS tests of GF180MCU for transistors keep such a source and its bulk apart, and do not match.
- **Diffusion over the edge of a well** is one net, in all processes.
- **Slots and slits** (datatype 3 in `gf180mcu`, 24 in `sg13g2`) are holes in the metal.
- **Contacts on polysilicon of SKY130** connect only where the nitride has an opening (95/20). Any other one is a warning.
- **The metal of the package of SKY130** (74/20) is connected to metal 5 through the openings over pads (76/20). Openings in the polyimide (85/44) are not read, and are a warning as an unknown layer.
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
| `weak WIRE...` | Wires with a high resistance. A net that only these hold together is a warning |
| `ground WIRE NET = PLACES` | A wire that is one net at all these places, such as the substrate |
| `label WIRE LAYER/DATATYPE...` | Texts on these layers name the nets of the wire |
| `zone NAME = PLACES beside WIRE` | Places that texts can mark: each piece with the pieces of the wire around it. `beside` can be left out. Zones come behind all wires |
| `mark ZONE LAYER/DATATYPE...` | Texts on these layers mark the zone |
| `forbid PLACES : MESSAGE` | An error if there is such a place, for devices that the rules do not know. `unless marked ZONE TEXT` before the colon allows those with this text |
| `warn PLACES : MESSAGE` | The same as a warning, for shapes that change something that the rules do not know |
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
| `swap=no`, `parallel=no`, `series=yes` | Behind `.device`: whether the two ends can be exchanged, and whether devices are joined. `swap=yes` is an error for a diode, a bipolar transistor and a `cell`, which have no two ends |
| `.black_box NAME...` | Compare only the pins of these cells, in netlists and [layouts](#cells-as-black-boxes). A name that fits no cell is an error |
| `.permute NAME PIN PIN...` | Pins of a device or a black box that can be exchanged with each other, see [below](#pins-that-can-be-exchanged) |
| `compare=w,l`, `ignore=nf` | Behind `.device`: the sizes to compare instead of the usual ones, and sizes to leave out |
| `.tolerance [NAME...] SIZE=SHARE` | How far a size may be off |
| `.equal LAYOUT SCHEMATIC` | A device has another name in the layout |
| `.leave_out NAME...` | Devices that do not count, such as fill cells. `layout=NAME` and `schematic=NAME` leave them out on one side only. The output tells how many |
| `.supply NET PIN... constant=0` | The net at pins that a [schematic in Verilog](#supplies) does not mention, and the net of its constant 0 or 1. Without `constant=` only the pins |
| `.scale layout=FACTOR` | What to multiply lengths by, in place of the `.option scale` of the netlist. `schematic=` does it for the other side |

In names `*` stands for any text and `?` for one letter. A later statement wins over an earlier one, but all groups of `.permute` count.

### Pins that can be exchanged

Some pins have the same function, such as the inputs of a NAND gate that is a black box. Each statement `.permute` names one group of them:

```spice
.device nand3 kind=cell
.permute nand3 a b c
.device addsub kind=cell
.permute addsub 1 2
.permute addsub 5 6
```

Any order of the nets at the pins of a group is then the same. A net at a pin of the group that belongs at one outside of it is still a mismatch, and so is a net that belongs at another group.

- **Pins** have the names of the definition, or numbers that begin at 1. Devices without a definition have the names `drain`, `gate`, `source` and `bulk`, `anode` and `cathode`, or `collector`, `base`, `emitter` and
  `substrate`. If the netlists have the pins in another order, a number could mean two pins, and that is an error: use the names.
- **A cell with devices inside** is compared by these, so a statement for it is an error. `.device NAME kind=cell` makes it a black box. Its inside is then not compared.
- **A pin that does not exist**, or that is in two groups, is an error as soon as a netlist has the device. A rule for a device that neither netlist has is not checked.
- **The ends of a resistor or transistor** are a group already. To put one of them into a group with another pin, name both, as in `.permute res 1 2 3`, or add `.device res swap=no`. Devices with such a group are no longer
  joined in series, as nothing says which pins are the ends.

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
- **Against trying every way:** 1500 small random circuits, as a part of the tests, and 1500 of black boxes with two groups of pins that can be exchanged.
- **Cells compared once, against flat circuits:** 120 000 random circuits with up to four levels, half of them with a mistake at any level. The whole report was the same each time. In 82 000 the right answer was also known from
  a second program, and no verdict was wrong. The cells alone proved 47 000 of the 70 000 matches. The circuits have parameters, global nets, pins that are one net outside, black boxes, other names, and levels that only one
  side has. Another 120 000, half of them mostly of resistors and with many rings, had no difference either. Of 14 safeguards taken out of the program one at a time, the tests notice 11. Two of the others
  repeat what another one ensures, and for the third no circuit is known that needs it.
- **Memories of the open PDKs:** four of OpenRAM in SKY130 and four of GF180MCU, with 6300 to 145 000 transistors or more, were written again with other names, another order and exchanged ends, and half of them got a mistake. In all
  168 cases the report is that of the flat circuits and of version 0.5.0. Netgen 1.5 gives the same verdict in 167, and did not end within 4 minutes in one.
- **Library cells of SKY130:** 200 random circuits of 240 cells each, with the cells that `ohmic extract` found in the layouts against the netlists of the library, half with a mistake. The verdicts are those of Netgen and of
  version 0.5.0. Of the 109 matches, 104 were proven by cells.

Cells of a layout as black boxes:

- **A chip of SG13G2** with a ring of 20 pads and 4 corners of the foundry and two inverters, against a schematic: it matches. With two exchanged wires at pads, a loose one, exchanged supplies, a missing supply, a short of two pads,
  a pad 3 µm off its place, or a wire over hidden metal of a pad it does not match.
- **A chip of GF180MCU** with 20 pads and 4 corners, and **a row of 7 pads of SKY130** match, too. Mistakes of the same kinds are found or refused.
- **Netgen**, given the netlists of `ohmic extract`, has the same verdict wherever there was one. It does not check that these netlists are right.
- **All cells of a routed block as black boxes,** five blocks in the three processes, each clean and with 60 mistakes in its Verilog: the verdict is that of the whole block in all 305 cases.
- **Random layouts with two copies of a black box,** 150 000, against the same layouts in full: 73 454 are refused. In 54 304 without a warning about the box, the circuit with the inside put back is that of the full layout. In
  15 814 with one it only lacks connections, and has no wrong one. The others could not be compared.

Schematics in Verilog:

- **Blocks that OpenROAD routed,** each layout in GDSII against the Verilog that OpenROAD wrote of it with all cells, and the library of the foundry: four in SKY130, two in SG13G2 and one in GF180MCU, with 582 to 71 172 devices. All
  seven match, with and without supplies in the Verilog. Netgen 1.5, with the circuit that Magic found in the layout, agrees; for GF180MCU its Verilog needs the wells written out. The largest takes 7.7 s and 1.0 GB, from the
  layout to the verdict, with at most 4 threads.
- **Mistakes in the Verilog of these blocks:** 163, such as exchanged nets, a missing or a further cell, a cell of another strength, an open pin and a wrong supply. Ohmic and Netgen find all.
- **Mistakes in three of the layouts:** 72 pieces of wire, vias or cells removed, and bridges put in. Both programs find the same 54. The other 18 match in both: wires and vias with a second way around, and bridges inside one net.
- **Random hierarchies written in Verilog and in SPICE:** 40 000, about half of them with a difference from the layout. The verdict, the numbers of nets and the devices are the same each time.
- **Broken files:** of 40 000 cut or changed ones, 38 437 are refused and 1563 can be read. None ends the program.

Only one whole chip has been tried. When a large circuit has one wrong connection, the verdict is right but the list of devices without a partner can be long.

## An independent test

People who did not write `ohmic lvs` tested it against the files and programs of the foundries' open kits: Netgen 1.5.337 with Magic 8.3.722, and KLayout 0.30.5 with the LVS deck of each kit. They found 14 wrong passes
in version 0.3.0 of the repository. Since then all are repaired or give a warning. The numbers below are those after the repair, with other random numbers than before. `tools/compare_lvs_layouts.py` repeats most of it. A *wrong pass* is a mistake that a program accepts.

| Test | Cases | Ohmic | Netgen with Magic | KLayout with the deck |
| --- | --- | --- | --- | --- |
| Drawn circuits in three processes with one of 25 kinds of mistakes, against the known answer. In 1082 the circuit stays the same | 12 000 | no wrong verdict | not run | not run |
| Library cells as they are | 721 | 705 match | the same verdict on 719 | SKY130 and SG13G2: the same on 501 of 502 |
| Library cells with a mistake | 900 | 18 refusals of its own, 2 passes of its own, see below | see below | 93 passes that both others refuse |
| Mistakes in routed blocks of 582 to 71 172 devices | 240 | 212 found, 28 accepted | accepts all 28 | not run |
| Single layouts and netlists of SKY130, GF180MCU and SG13G2 made to find gaps | 63 | **3 wrong passes**, all with a warning | 7 wrong passes | 14 wrong passes, 3 without an answer |
| Diffusion over the edge of a well, in three processes | 9 | no wrong verdict | no wrong verdict | 5 wrong passes |
| A tap against a source or drain, with and without silicide | 13 | no wrong verdict | 4 wrong refusals, where silicide is blocked | 2 wrong passes |
| Slots and slits in metal | 4 | no wrong verdict | 1 wrong pass | 1 wrong pass |
| Resistors with several strips | 7 | no wrong verdict | 1 wrong pass, 1 wrong refusal | 1 wrong refusal |
| Resistors of the foundry's LVS tests of GF180MCU with strips, without their values in ohms, with the wells as pins, and with the names that end in `_dw` made equal to those without | 30 | all match | not run | not run |

The accepted mistakes in blocks change no connection: they are wires and vias that have a second way around, and bridges inside one net. The refusals of its own are labels that no longer lie on metal, and so are the two
passes, where other labels of the same pin still do. Each has a warning. Most passes of KLayout are names of pins, which the deck of SKY130 does not enforce; not all of them were traced. Before the
repair, 3170 netlists of the foundries' LVS tests and 600 of a sense amplifier, all with a mistake, had no other wrong verdict.

**Three things are warnings and not mismatches:** two names on one net, pieces that share only a corner, and nets that only the substrate or a well holds together. The last two are the three wrong passes of the table. Use
`--strict` where only the exit code is read. None of the 705 matching cells and six blocks has a warning.
Parts that only the cells around them connect do have some: the pads of SG13G2 and the primitives of SKY130 have nets that the substrate alone joins. Use `--join` there.

**The extracted netlist** has the same devices, sizes and connections as that of Magic for all 721 cells; in two of them Magic loses the name of a pin. A flip-flop of SKY130 extracted by each switches after the same time within
0.03 %, if the areas of sources and drains are left out. `ohmic extract` does not write these areas. With those of Magic the flip-flop is 10 % slower, so do not use the netlist to measure delays.

**Broken files:** 3000 cut or changed files in GDSII and OASIS, recursive, empty and undefined cells, shapes at the end of the number range, wrong processes and names give an error, a mismatch or a true match, and no crash.
30 000 cells inside each other and a small file with 10¹⁶ instances are an error at once, also with little memory.

**Time and memory** for blocks that OpenROAD routed, from the layout to the verdict, on a laptop with 14 cores. The other programs ran once, some of them beside other work, so their times are rough:

| Block | Devices | Ohmic, 1 thread | 4 threads | 12 threads | Memory | Magic, then Netgen | KLayout |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `counter`, SG13G2 | 626 | 0.26 s | 0.10 s | 0.07 s | 44 MB | 10 s | 2.7 s |
| `gcd`, SG13G2 | 3788 | 1.6 s | 0.6 s | 0.4 s | 200 MB | 70 s | 11 s |
| `counter`, SKY130 | 582 | 0.11 s | 0.05 s | 0.04 s | 35 MB | 5 s | 2.4 s |
| `gcd`, SKY130 | 3138 | 0.6 s | 0.2 s | 0.2 s | 85 MB | 38 s | 6 s |
| `mac`, SKY130 | 15 795 | 2.5 s | 0.9 s | 0.8 s | 280 MB | 240 s | 44 s |
| `riscv`, SKY130 | 71 172 | 15 s | 6.2 s | 4.4 s | 1.1 GB | 940 s | 760 s |

Ohmic and Netgen match all six. KLayout does not: in SG13G2 its circuits agree and only its names of pins differ, and in SKY130 the cause is not known, so its times there are those of a failed comparison. Ohmic needs rules
for these blocks: fill and tap cells left out, and for SKY130 no length of the resistors in `conb` and no area of antenna diodes, which the netlists of the kit give in another way. OpenROAD draws the pins of SKY130 on
the layers for pins alone (69/16, 70/16), and Ohmic finds their names only if there is metal below, which was added for this test.

**Not tested:** resistive and flash memory, extended drains, inductors and bipolar transistors with mistakes in the drawing, memories and analog blocks beyond the sense amplifier, and a second whole chip.

**What it is good for:** comparing the transistors, resistors and connections of a layout that passes the design rules with its schematic. There the test found no wrong pass without a warning. It is not the foundry's own check:
areas of sources and drains are not compared, only one whole chip was tried, and what the rules of a process leave out can only be found by somebody who looks for it. So read the warnings, or use `--strict`, and run a second
program before you send a layout to a foundry.

**Blocks that repeat**, on one core of a laptop, with the time to read the netlists. `tools/bench_lvs.py` makes such circuits:

| Circuit | Version 0.5.0, or `--flat` | By cells |
| --- | --- | --- |
| 1 000 000 transistors: 1000 calls of a block with 1000 | 9.0 s, 1600 MB | 0.10 s, 36 MB |
| The same with a mistake in the block | 13.0 s, 1500 MB | 13.0 s, 1500 MB |
| A memory of 143 104 transistors, by OpenRAM | 1.1 s, 190 MB | 0.12 s, 48 MB |
| The same with a mistake | 1.3 s, 246 MB | 1.4 s, 248 MB |
| 50 000 transistors without cells | 0.5 to 0.6 s, 203 MB | not used, the same time |

## What is missing

- A mismatch takes as long as with `--flat`, and the time of the try, as the circuits are then made flat. So does a match in which the layout has exchanged pins of a symmetric cell.
- Pins that can be exchanged only together, such as both inputs of one half of a gate with those of the other.
- The devices that are [refused](#layouts) in layouts.
- Stacks of transistors in series that a layout divides in another way than the schematic, and gates whose transistors in series have another order. Both are mismatches here.
- Resistors of zero ohms do not join their nets.
