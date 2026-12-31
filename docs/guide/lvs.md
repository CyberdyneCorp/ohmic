# Layout against schematic

`ohmic lvs` checks that a layout is the circuit of its schematic (LVS). It compares two netlists: the one that Magic, KLayout or another program extracted from the layout, and that of the schematic.
It does not read layouts itself, and does not check the rules of a foundry for shapes (DRC).

> A wrong "match" costs a chip. Before you send one to a foundry, check it with a second program, such as Netgen or KLayout.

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
| `-r`, `--rules FILE` | What devices are and how to compare them, see [below](#rules). Can be repeated |
| `--limit N` | How many differences of each sort to show, 20 by default |
| `--json` | The result in JSON, with all differences |
| `-d`, `--dialect PROGRAM` | The program that both netlists were written for |

The [exit code](command-line.md#exit-codes) is 0 if they match, 3 if they do not, and 2 if a netlist cannot be read. The schematic can also be one of [KiCad](schematics.md#kicad).

## What is compared

- **Devices and connections**, whatever the names of devices and nets inside. The hierarchy does not matter: both sides are made flat.
- **Pins of the cell**, by name but in any order. `d[3]` and `d<3>` are the same. Nets of `.global` count like pins. If no pin has the same name on both sides, the output says so: two circuits then match whatever
  is an input and what an output.
- **Sizes**, within 1 % of the larger one. A size that only one side gives is a difference.
- **Fingers and strips.** Transistors in parallel become one with the sum of their widths, if their lengths agree. Resistors, capacitors and inductors are joined in parallel and in series by the laws of physics. `m` counts as
  so many devices. Devices without a size that could remember it, such as bipolar transistors without an area, are not joined, and their number must agree.
- **Drain and source** of a transistor can be exchanged, and so can the ends of resistors and inductors. The plates of a capacitor cannot, as they differ on a chip.

| Kind | Compared sizes |
| --- | --- |
| `transistor` | `w`, `l` |
| `resistor`, `capacitor` | value, `w`, `l`, and `area` of capacitors |
| `inductor` | value |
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

## Rules

The elements `M`, `R`, `C`, `L`, `D` and `Q` need no rule. Foundries make their devices subcircuits, and Ohmic knows those of SKY130, the transistors of GF180MCU, and the transistors, resistors and MIM capacitor of IHP SG13G2.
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

- **Against Netgen 1.5.327 on random circuits:** 3000 layouts, two of three with a mistake put in. The verdicts agree on 2994. In the other six the layout has a mistake that Netgen accepts: a finger with a loose
  end, or an additional resistor. `just compare-lvs` repeats this.
- **On real layouts:** the cells of `sky130_fd_sc_hd`, extracted with Magic 8.3.694, against their drawn schematics in CDL. Both programs give the same verdict on all 426 cells that could be compared, and find all of 1275
  mistakes put in. 342 cells match. The other 84 differ in the files themselves: most use a special narrow transistor that the schematic calls by another name, and 13 divide a stack of transistors in another way.
- **On blocks:** eight circuits of 3000 of these cells each, about 50 000 transistors, six of them with one mistake. Netgen gives the same verdicts, and Ohmic names each mistake and nothing else, in half a second. The
  transistors are those of the extracted cells; the wires between the cells were made by a program and not drawn.
- **Against KLayout:** its engine for netlists gives the same verdict on all of the 3000 random layouts, if pins must have the same names.
- **Against trying every way:** 1500 small random circuits, as a part of the tests.

It has not been tried on a chip, nor on a block that a program has routed.

## What is missing

- Finding the devices in a layout. Ohmic needs the netlist of another program.
- Stacks of transistors in series that a layout divides in another way than the schematic, and gates whose transistors in series have another order. Both are mismatches here.
- Resistors of zero ohms do not join their nets.
