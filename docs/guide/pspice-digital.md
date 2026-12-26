# Digital devices of PSpice

In the PSpice [dialect](dialects.md) `U` elements are digital devices, and `N` and `O` join digital nodes with analog
ones. They run on the same event engine as the [digital parts](mixed-signal.md) of XSPICE. In the other dialects `U` and
`O` are lines.

```spice deck
A ring of three gates that a voltage starts, a counter behind it, and a load
.options dialect=pspice DIGINITSTATE=0
V1 go 0 PWL(0 0 20n 0 21n 5)
UNAND NAND(2)  $G_DPWR $G_DGND  go ring a            T_GATE IO_CMOS
UBUF  BUFA(2)  $G_DPWR $G_DGND  a b  b ring          T_GATE IO_CMOS
UCNT  JKFF(1)  $G_DPWR $G_DGND  $D_HI $D_HI ring $D_HI $D_HI  half $D_NC  T_FF IO_CMOS
RLOAD half 0 1k
CLOAD half 0 50p
.model T_GATE  UGATE(TPLHTY=10n TPHLTY=8n)
.model T_FF    UEFF(TPCLKQLHTY=12n TPCLKQHLTY=15n)
.model IO_CMOS UIO(DRVH=100 DRVL=80 INLD=5p)
.tran 1n 400n
.print tran v(ring) v(half)
.end
```

## How a device is written

`Uname type(parameters) power ground inputs... outputs... timing-model io-model [MNTYMXDLY=n] [IO_LEVEL=n]`

| Type | Nodes | Timing model |
| --- | --- | --- |
| `BUF`, `INV` | in, out | `UGATE` |
| `AND(n)`, `NAND(n)`, `OR(n)`, `NOR(n)` | n inputs, out | `UGATE` |
| `XOR`, `NXOR` | two inputs, out | `UGATE` |
| `BUFA(g)`, `INVA(g)`, `XORA(g)`, `NXORA(g)`, `ANDA(n,g)`, `NANDA(n,g)`, `ORA(n,g)`, `NORA(n,g)` | the inputs of all g gates, gate by gate, then all outputs | `UGATE` |
| `AO(n,g)`, `AOI(n,g)`, `OA(n,g)`, `OAI(n,g)` | the inputs of g gates with n inputs each, then the output of the gate behind them | `UGATE` |
| `BUF3`, `INV3`, `AND3(n)`, ..., and their arrays `BUF3A(g)`, `AND3A(n,g)`, ... | as above, with one enable between the inputs and the outputs | `UTGATE` |
| `DFF(n)`, `JKFF(n)` | preset, clear, clock, then n times d, or j and k, then q, then inverted q | `UEFF` |
| `DFFDE(n)`, `JKFFDE(n)` | the same with the enables of the rising and the falling edge after the clock | `UEFF` |
| `DLTCH(n)`, `SRFF(n)` | preset, clear, gate, then n times d, or s and r, then q, then inverted q | `UGFF` |
| `PULLUP(n)`, `PULLDN(n)` | n outputs | none |
| `DLYLINE` | in, out | `UDLY` |

Preset and clear are active when they are 0. A `DFF` takes its data when the clock rises, a `JKFF` when it falls.
When preset and clear are both active, or s and r of an open latch, both outputs are 1, and unknown once both let go.

`$D_HI`, `$D_LO` and `$D_X` are nodes with the level 1, 0 and unknown, and `$D_NC` is no connection. They mean the
same in every subcircuit, as does every name that begins with `$G_`. An `OPTIONAL:` port of a `.subckt` takes the node
after its `=` when an instance leaves it out.

These types are errors that name them: `NBTG`, `PBTG`, `PLAND` and the other logic arrays, `ROM`, `RAM`, `ADC`, `DAC`,
`STIM`, `FSTIM`, `LOGICEXP`, `PINDLY`, `CONSTRAINT`.

## Digital and analog nodes together

A node is analog when anything but a `U` is connected to it, ground included. Each pin of a `U` on such a node moves to a
digital node of its own, as in PSpice, and an interface joins the two. The analog node keeps its name. The digital ones
are called `out$dtoa` for an output on `out`, `in$atod` for an input on `in`, then `in$atod2` and so on, and
`v(out$dtoa)` is the signal before the interface.

The I/O model names the subcircuit of the interface: `ATOD1` to `ATOD4` and `DTOA1` to `DTOA4`. `IO_LEVEL` selects the
number; with 0 or without it, `.options DIGIOLVL` does, and otherwise it is 1. The subcircuits have the nodes and take
the parameters of PSpice:

| Interface | Nodes in order | Parameters, if the subcircuit has them |
| --- | --- | --- |
| `ATODn` | analog, digital, power, ground | `CAPACITANCE` (`INLD`) |
| `DTOAn` | digital, analog, power, ground | `DRVL`, `DRVH`, `CAPACITANCE` (`OUTLD`) |
| `DIGPOWER` | ground | none. It drives the supply nodes, and exists once |

The delays of an output with such a subcircuit are shorter by `TSWLHn` and `TSWHLn`, but not below zero.

**Without these subcircuits** in the netlist Ohmic has simple ones of its own. If the I/O model names one that does not
exist, a warning says so.

- An input is 1 above half of the supply of its device and 0 below, with the capacitance `INLD`.
- An output is a resistor to each supply node: `DRVL` to ground for 0, `DRVH` to power for 1, both twice as large for an
  unknown level, and `DRVZ` to the middle when it is off, with the capacitance `OUTLD`. It switches in 0.1 ns.
- `$G_DPWR` and `$G_DGND` are at 5 V and 0 V, through the sources `v$g_dpwr` and `v$g_dgnd`, unless the netlist drives
  them. Any other supply node needs a voltage from the netlist.

The elements inside interfaces are `N` and `O`:

- `Nname node low high model DGTLNET=digital-node io-model [IS=state]` drives an analog node through two resistors. Its
  model, of type `DINPUT`, has for each state `SnNAME` (`0`, `1`, `X`, `R`, `F` or `Z`, with n from 0 to 19), the
  resistances `SnRLO` and `SnRHI` to the low and the high node, and the time `SnTSW` in which they are reached, on a
  logarithmic scale. `CLO` and `CHI` are capacitors beside them. `IS` is the state until the digital node first changes.
- `Oname node reference model DGTLNET=digital-node io-model` reads a voltage. Its model, of type `DOUTPUT`, has the
  range `SnVLO` to `SnVHI` of each state. A state stays while the voltage is in its range; then the next one in the
  list whose range fits follows, so that overlapping ranges give hysteresis. `SXNAME` is the state outside of all
  ranges; without it the nearest one counts. `RLOAD` and `CLOAD` load the node.

## Levels and strengths

A level is 0, 1 or unknown. An unknown input makes an output unknown only if the output depends on it. In results a
node is `v(name)` with the value 0, 1, or 0.5 when it is unknown or off. Flip-flops and latches start unknown, so
that a counter needs a clear pulse or `.options DIGINITSTATE=0`, or 1.

The strength of an output is one of 64, on a logarithmic scale from `DIGDRVZ` (20 kΩ), which counts as off, to
`DIGDRVF` (2 Ω). `DRVH` and `DRVL` of the I/O model give its resistance. On a shared node the strongest output wins if
those that disagree are weaker by at least `DIGOVRDRV` (3); otherwise the node is unknown.

## Delays

| Model | Delays, each with `MN`, `TY` or `MX` at its end |
| --- | --- |
| `UGATE` | `TPLH`, `TPHL` |
| `UTGATE` | these, `TPHZ`, `TPLZ`, `TPZH`, `TPZL` |
| `UEFF` | `TPCLKQLH`, `TPCLKQHL`, `TPPCQLH`, `TPPCQHL` |
| `UGFF` | `TPGQLH`, `TPGQHL`, `TPDQLH`, `TPDQHL`, `TPPCQLH`, `TPPCQHL` |
| `UDLY` | `DLY` |

- `MNTYMXDLY`, or `.options DIGMNTYMX` for devices with 0 or without it, selects 1 the minimum, 2 the typical (the
  default) or 3 the maximum. The worst case of all delays, 4, is an error.
- A missing minimum is `DIGMNTYSCALE` (0.4) times the typical delay, and a missing maximum `DIGTYMXSCALE` (1.6) times. A
  missing typical delay is the mean of the two, or follows from the one that is given. Without any the delay is zero.
- The capacitances `INLD` of all inputs and `OUTLD` of all outputs on a node, times the resistance of the output and
  ln 2, are added to every delay that is not zero.
- A pulse shorter than the delay disappears. If it is at least `TPWRT` of the I/O model long, the output becomes unknown
  instead. `DLYLINE` passes every pulse.
- Towards an unknown level the shortest possible delay counts, and away from one the longest.

## Differences from PSpice

| Subject | PSpice | Ohmic |
| --- | --- | --- |
| Zero delay | No time passes | 1 ps, as for the XSPICE models |
| Setup, hold and pulse widths of the timing models | Reported when they are violated | Not checked. A model that gives any leaves a warning |
| Ambiguity between the minimum and maximum delays | With `MNTYMXDLY=4` | An error |
| `TEXT:` of a `.subckt` | Names of files | An error |
| Nodes that keep their charge when all outputs are off (`TSTOREMN`) | The level fades | Unknown at once, with a warning |
| Interfaces when the netlist lacks the libraries | An error | Simple ones, see above |
| A state that the model of an `N` lacks | The simulation stops | `X` stands for `R`, `F` and `Z`, with a warning. 0, 1 and `X` must exist |
| `N` and `O` that read or write files | Yes | An error |
| Crossing found by an `O` | To `TIMESTEP` (1 ns) | To a thousandth of that |

The rules come from the PSpice Reference Guide, second online edition, and the PSpice User's Guide, second edition, both
of 31 May 2000. PSpice itself was not run.
