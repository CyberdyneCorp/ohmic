# Simulation after layout

The wires of a chip have resistance, and capacitance to everything around them. A tool for extraction finds both in the layout. Ohmic reads what it
writes in three forms:

| Form | From | In Ohmic |
| --- | --- | --- |
| A netlist with resistors and capacitors in it | Magic, KLayout and others | `.include` |
| DSPF: such a netlist, with comments that say which net each node belongs to | Commercial tools | `.include`, or `.parasitics` on the netlist of the schematic |
| SPEF: nets with their resistors and capacitors, but no transistors (IEEE 1481) | OpenRCX of OpenROAD, and others | `.parasitics` on the netlist of the schematic or of the cells |

Whether the layout is the circuit of the schematic at all is a question of its own: see [Layout against schematic](lvs.md). `ohmic extract` finds devices in a layout for that, but no parasitic resistance or capacitance.

## Netlists from Magic

In the console of Magic, with the cell loaded:

```text
extract all
ext2spice lvs
ext2spice scale off
ext2spice subcircuit top on
ext2spice cthresh 0
ext2spice -o block.spice
```

`ext2spice lvs` chooses a netlist with subcircuits for the devices, as the open PDKs want it, and leaves out capacitors. `cthresh 0` brings them back; a
larger number, in femtofarads, leaves out small ones. For the resistance of the wires, run this after `extract all`:

```text
ext2sim labels on
ext2sim
extresist tolerance 0.1
extresist simplify off
extresist all
ext2spice lvs
ext2spice scale off
ext2spice cthresh 0
ext2spice extresist on
ext2spice -o block_rc.spice
```

Then put the netlist in place of that from the schematic. The order of its ports can differ:

```spice
.lib "sky130.lib.spice" tt
.include "block.spice"
X1 in out vdd 0 block
```

What to look for:

- **The scale.** A PDK such as SKY130 sets `.option scale=1u`, and its sizes are in micrometres. `ext2spice scale off` writes sizes that fit it. With another `scale` in the netlist,
  `.option scale=10000u` for instance, the last one holds for the whole circuit, models included. Ohmic warns of that.
- **Capacitors of `0.00fF`.** Magic prints two digits. A node that has nothing else stays at 0 V, with a warning.
- **Names** such as `a_44_0#`, `x1/out`, `out.t1` and `net[3]` can be used in `v(...)` as they are.
- **Old versions.** Magic 8.3.105, which many systems install, was tried with a chain of inverters of our own in SKY130. It needs a changed technology file, crashes in
  `extresist` when the supplies are ports, leaves the capacitors out of nets that it splits into resistors, and calls the bulk of
  all transistors `error` there. Look at the netlist, and take a newer version if you can.

## Netlists from KLayout

`Tools / Netlist browser` and scripts for LVS write a netlist of the devices. In a script of Python or Ruby:

```python
writer = pya.NetlistSpiceWriter()
writer.use_net_names = True
l2n.netlist().write("block.cir", writer)
```

It has the areas and edges of the transistors but no resistance or capacitance of wires, unless the script extracts them as devices. Names without a label
are `\$3`; write them with the backslash in `v(x1.\$3)`, too. The models are called as in the script, `NMOS` for instance, so the netlist needs a `.model` or
`.subckt` of that name.

## Parasitics on a netlist

`.parasitics` takes the resistors and capacitors from a DSPF or SPEF file, and everything else from the netlist. Other programs call this back-annotation; HSPICE has
the option `BA_FILE` for it.

```spice
.parasitics "block.spef"
.parasitics "block.spef" instance=xdut
.parasitics "block.spef" instance=xdut corner=max
```

- **`instance`** is the block that the file describes, when the netlist also has a test bench around it. Ports of the block are the nodes outside. An
  instance with `m=2` is an error, and so are pins of the file inside of one.
- **`corner`** chooses from three values such as `1.0:1.2:1.5` of SPEF: `min`, `typ` (the usual choice) or `max`. Of two values there is no typical one.

The statement belongs in the main circuit: in `.subckt` or `.if` it is an error. Several files can be laid, but each net is in one of them only.

A net of the netlist is one node. In the file it is many. The pin of each transistor or cell moves to the node that the file gives it, and the
name of the net stays with its port, or else with the pin that drives it. The other nodes have the names of the file: `v(x2:a)` is the voltage at pin `a` of `x2`, and
`v(xdut.x2:a)` with `instance=xdut`.

`examples/layout_delay.cir` shows what the wires add to the delay of three inverters.

### Names

Names fit without regard to capitals, backslashes and the kind of brackets, `bus<3>` or `bus[3]`. `/`, or what the file calls its divider, separates levels as the dot does in Ohmic, and `u1/x2` in the name of
one instance or net of a flat netlist fits as well. The letter `X` that
SPICE wants before an instance can be missing in the file. Pins of transistors can be called `d`, `drain` or `DRN` and so on.

Every net and pin that the other side does not have gives a warning, up to 20 of a kind and then their number. Of the netlist these are the pins of transistors, diodes
and instances, and those of resistors, capacitors and inductors inside of instances. Sources, and loads in the main circuit, are taken for the test bench:

| What | What happens |
| --- | --- |
| The netlist has no net of this name | Its parasitics are left out. Capacitors to it go to ground |
| The netlist has no such pin | The branch of the net to it ends open |
| The pin is at another net in the netlist | It stays there |
| The file does not have a pin of the netlist | It stays at the node with the name of the net |
| No resistor joins a pin with its net | It stays there, too |

With `instance`, transistors and instances outside of the block belong to the test bench as well. Pins of the block at a node of `.global`, or at a port that is not in the file, are not reported,
because files such as those of OpenRCX leave the supplies out. If the test bench ties an input to a supply, this holds for the pins of this input, too: nothing tells which of the two a pin belongs to.

A transistor that the layout divides into fingers, with pins such as `M1@2:d`, does not fit the single one of the schematic. Such a file runs as a netlist of its own when it is DSPF.

### What the files can have

| | Read | Not read |
| --- | --- | --- |
| SPEF | `*D_NET` with `*CONN`, `*CAP` and `*RES`, the name map, units, divider and delimiter, `*GROUND_NETS`, comments | `*INDUC` is an error. `*R_NET` and `*D_PNET`, files for cells (`*DEFINE`) and variations (`*SC`) give a warning |
| DSPF | `*\|NET`, `*\|P`, `*\|I`, `*\|S`, `*\|GROUND_NET`, `*\|DIVIDER`, `*\|DELIMITER`, and `R` and `C` with a number | Inductors are an error. Parameters behind a value, such as `tc1`, give a warning |

SPEF lists a capacitor between two nets in both; it counts once. A net without any capacitor has the total capacitance that stands beside its name. The transistors of a DSPF file are not read by `.parasitics`, as the netlist has them.

### A file from OpenRCX

Tried with OpenROAD 26Q4-4490 of the image `openroad/orfs:26Q4-928-ge6d1da77a`: an 8-bit counter of 72 cells of SKY130 and 75 of IHP SG13G2, laid out by OpenROAD-flow-scripts, with the netlist (`6_final.cdl`) and
the SPEF file that it writes. `tools/compare_openroad.py` repeats the comparison.

```spice
.include "6_final.cdl"
.parasitics "6_final.spef" instance=xdut
Xdut clk count[0] ... counter
```

| | SKY130 | IHP SG13G2 |
| --- | --- | --- |
| Nets, resistors | 85, 243 | 87, 312 |
| Nets and pins that do not fit | none | none |
| Capacitance of a net, against OpenROAD | at most 9e-6 fF apart | at most 9.5e-6 fF |
| Resistance from the driver to a pin, against a separate solution | at most 1.3e-11 ohm apart, 163 pins | at most 2.1e-10 ohm, 172 pins |
| Edges at all pins, against the same circuit as a flat netlist | the same, 1083 edges | the same, 1124 edges |
| The flat netlist in ngspice 47 | median 0.001 ps apart, at most 0.042 ps | median 0.001 ps, at most 0.004 ps |
| Longest path that switches alone, transistors with and without wires | 1037 and 927 ps | 958 and 797 ps |

[Delays and power against OpenSTA](characterization.md#in-openroad) are on the page about cells.

Good to know about these files:

- Supplies are not in them, and pins have no capacitance (`PIN_CAP NONE`). The transistors of the netlist bring that.
- They have one value for each part. `corner` makes no difference to such a file. With three values that we made from it, 0.8, 1 and 1.2 times as large, each corner gives the same
  edges as a file with only these values, and the outer ones move the edges of SKY130 by 8 ps at the median and at most 30 ps, and those of IHP by 7 and 32 ps.
- Capacitors between nets matter: with all of them to ground, edges of SKY130 move by 0.7 ps at the median, and at most 16 ps; those of IHP by 0.5 and 30 ps.
- `rcfreq=20g` takes out 462 nodes and leaves 1229 of 2049 parts, if OpenRCX writes each segment of a wire (`-max_res 0.001`) and only the nets are saved. No edge moves by more than 0.002 ps.
  For IHP 929 of 2182 parts are left, and edges move by at most 0.005 ps, or 0.025 ps with `rcerror=0.5`.
- **Time.** 22 ns of the counter of SKY130 with 4561 steps take Ohmic 7.4 s, with `.parasitics` or as a flat netlist, and ngspice 47 takes 23 s, about half of it to load the models: one run each on one core.
  [Without the loading](../performance.md#a-counter-in-sky130) it is 8.4 s against 12.6 s, in other runs. The counter of IHP, whose transistors are in
  Verilog-A, takes Ohmic [less than half the time of ngspice](../performance.md#the-same-counter-in-ihp-sg13g2).

### Larger designs from OpenROAD

`tools/compare_openroad.py --design` takes larger designs the same way: `gcd` and `riscv` from OpenROAD-flow-scripts, and `mac`, a multiplier of 16 × 16 bits with a sum of 40 bits. Their transistors run in
Ohmic with the wires of OpenRCX. After each clock period, the flip-flops and outputs are compared with the Verilog source in Icarus Verilog, and the edges at all pins with ngspice 47 on a flat netlist.

| | SKY130 `gcd` | SKY130 `mac` | SKY130 `riscv` | IHP `gcd` |
| --- | --- | --- | --- | --- |
| Cells, resistors of the wires | 351, 1184 | 1307, 4956 | 5406, 27 715 | 487, 2053 |
| Capacitance of up to 209 nets, against OpenROAD | at most 2.2e-5 fF apart | 1.9e-5 fF | 3.7e-5 fF | 1.6e-5 fF |
| Resistance to the pins, against a separate solution | at most 2.0e-10 ohm apart, 781 pins | 3.1e-9 ohm, 3249 pins | 2.8e-9 ohm, 15 505 pins | 3.6e-10 ohm, 1060 pins |
| Clock periods simulated | 18 | 8 | none | 12 |
| Values of flip-flops and outputs that the source knows | all 906 right | all 856 right | | all 588 right |
| Edges, against the same circuit as a flat netlist | the same | the same | | at most 0.9 ps apart |
| Edges, against ngspice | median 0.001 ps, at most 10.6 ps, and 0.9 ps after the first 17 of 56 ns | ngspice gave no result in 20 minutes, also with KLU | | median 0.10 ps, at most 49 ps, and 3 pins have a pulse more in ngspice |

- **`riscv` is too large so far.** With the wires it loads in 84 s and 10.4 GB. 3 ns, which hold the rise of the supply and one clock edge in reset, take 18 minutes. So nothing is known about its registers.
- **Registers without a reset** start in any state, and Ohmic and ngspice choose different ones, as do two netlists of the same circuit. The comparison begins when the source knows all registers. The charge
  that the time before left between the transistors in series of a gate still moves some later edges. In the `gcd` of IHP one NAND switches 13 ps later than in ngspice for this reason: alone,
  with the same voltages at its inputs, it differs by 0.002 ps from ngspice, and by 11.8 ps from itself with another charge at the start.
- **With the same start** these differences are gone. `--power-up 1` lets the supply rise from zero in 1 ns with `uic`, so that both programs begin without charge. SKY130 then has 4818 edges
  within 0.134 ps over the first 55 of 56 ns, and IHP 3223 edges within 0.030 ps over the first 8 periods with steps of 5 ps, the additional pulse included.
  With steps of 10 ps, all 12 periods of IHP have the same edges in both, 0.065 ps apart at the median and at most 3.5 ps.
- **The step matters, too.** With steps of 5 ps instead of 10 ps, the median of the `gcd` of IHP against ngspice from the operating point is 0.005 ps and not 0.10 ps. The 13 ps stay.
- **`rcfreq=20g`** leaves 7826 of 12 426 parts of the SKY130 `gcd`, and no edge moves by more than 0.9 ps (median 0.001 ps). It takes 12 % less time.
- **Start of large circuits.** The operating point of thousands of cells takes minutes or does not end. A supply that rises from zero, and `.tran ... uic`, avoid it: `Vdd vdd 0 pwl(0 0 1n 1.8)`. Inputs that are high rise with it.
- **Cells between the supplies alone**, such as `sg13g2_decap_8`, are most of the transistors in the netlist of IHP. With an ideal supply they do nothing, and the tool leaves them out.
- **Names** of nets inside of the design keep the backslashes of the netlist: `v(xdut.dpath.a_mux$out\[1\])`.

[Time and memory](../performance.md#larger-layouts) and [the delays of the longest paths against OpenSTA](characterization.md#larger-designs) are on their own pages.

### Slow and fast transistors

The counter of 72 cells of SKY130 and 75 of IHP, with all transistors and wires, over 10 clock periods (step `corners`). Both programs get all 90 values of the registers and outputs right in each corner:

| Transistors | Wires | SKY130: last edge at a flip-flop, power | Edges against ngspice | IHP: last edge, power | Edges against ngspice |
| --- | --- | --- | --- | --- | --- |
| slow, 100 or 125 °C, 1.6 or 1.08 V, clock of 5 ns | × 1.2 | 2494 ps, 130 uW | at most 0.019 ps apart | 1831 ps, 114 uW | at most 0.003 ps |
| typical, 25 °C, 1.8 or 1.2 V, 2 ns | × 1 | 1097 ps, 398 uW | at most 0.015 ps | 958 ps, 350 uW | at most 0.004 ps |
| fast, -40 °C, 1.95 or 1.32 V, 2 ns | × 0.8 | 821 ps, 457 uW | at most 0.81 ps | 738 ps, 435 uW | at most 0.003 ps |

- The image has rules for one corner of the wires only. The factors 0.8 and 1.2 are ours, not those of the foundries.
- The 0.81 ps come from steps of 5 ps. With 2 ps the two programs are at most 0.005 ps apart, and each moves by up to 1.6 ps.
- The inputs change 1 ns after the clock in the slow corner, and 0.4 ns in the others. At 0.4 ns the reset of SKY130 ended too soon after the clock for the slow flip-flops, and one bit came up as 1, in both programs.

### An analog block

The sense amplifier of the SRAM `sky130_sram_1rw1r_44x64_8`, 9 transistors, from its GDS file in the same image. KLayout 0.28.16 finds the 9 transistors with the sizes of the schematic. Magic 8.3.105 adds 25 capacitors.
61 amplifiers with 40 to 160 mV between the bit lines, in steps of 2 mV, run in Ohmic and ngspice 47:

| Netlist | Smallest input that is read as 1, in both programs | Delay, Ohmic against ngspice |
| --- | --- | --- |
| Schematic | 134 mV | median 0.12 ps, at most 0.98 ps |
| KLayout, transistors only | 88 mV | median 0.13 ps, at most 38 ps |
| Magic, with capacitors | 108 mV | median 0.14 ps, at most 3.5 ps |

The largest differences are beside the point where the amplifier cannot decide. This was done by hand: no tool in the repository repeats it. Resistors of wires were not extracted, and other analog blocks were not tried.

## Fewer resistors and capacitors

```spice
.option rcfreq=20g rcerror=0.05
```

takes nodes out of the circuit whose resistors and capacitors are too quick to matter. Without `rcfreq` nothing is taken away. `ohmic run` says what happened:

```text
note: `rcfreq` leaves 48807 of 98993 resistors and capacitors, without 29992 nodes; the error is at most 5.00 % up to 2.0000e10 Hz
```

- **`rcfreq`** is the highest frequency that matters. An edge that rises in the time t has little above 0.35/t, so 20 ps need about 20 GHz.
- **`rcerror`** is a bound, 0.05 without it, for the relative error of the admittance that transistors and sources see at the wires, for all voltages and all frequencies up to
  `rcfreq`. [The proof](../../crates/ohmic-parasitics/DESIGN.md#the-bound) is short. Delays differ by much less as a rule, 0.01 % in the example above, but
  the bound is not one for delays. Check a result that matters without the option.

Resistance at DC, the total capacitance of a net and Elmore delays do not change at all, and the smaller network is as passive as the full one.

These stay as they are: nodes of transistors, sources and every element but plain `R` and `C`; nodes and elements that `.print`, `.save`, `.meas`, `.ic` and
other statements name, or expressions and scripts of the netlist; resistors and capacitors with a model, an expression in braces or parameters such as `tc1`; negative values. The results do not have the nodes that were taken out,
so name in `.print` or `.save` what you want to see. Together with `.probe`, `.sens`, `savecurrents`, `rshunt` or `cshunt` the option has no effect, with a warning.

It works on every netlist, also without a file of `.parasitics`. With such a file only the resistors and capacitors of the file are reduced, not those of the netlist.

[Notes on performance](../performance.md#parasitics-of-a-layout) have times and memory for up to 100 000 parts.

## What is missing

- [Several thousand cells](#larger-designs-from-openroad) with all transistors: loading works, the simulation takes too long.
- No file from a commercial tool was at hand. SPEF was tried with [OpenRCX](#a-file-from-openrcx), and DSPF only with files of our own.
- The reduction of the resistors and capacitors of the netlist beside those of a file.
- Inductors of wires, fingers of a transistor laid on a single one, and the parasitics inside of cells from files of their own.
- Pins of elements from Verilog and Verilog-A files (`N`), of transmission lines and of code models (`A`). Those of an instance around them work.
