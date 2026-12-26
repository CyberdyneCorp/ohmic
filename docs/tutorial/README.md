# Learn SPICE

This tutorial starts from nothing. You need to know what voltage, current and resistance are, and no more. Every circuit
on these pages runs: press **Run** below a netlist, look at the result, change a value and run it again.

## Your first netlist

A **netlist** is a list of parts. Each line names one part, says where its ends are connected, and gives its value.

```spice deck
A resistor across a battery
V1 a 0 10
R1 a 0 5k
.op
.end
```

- The first line is the title. It can say anything.
- `V1 a 0 10` is a voltage source of 10 V between the points `a` and `0`. The letter `V` makes it a voltage source.
- `R1 a 0 5k` is a resistor of 5 kΩ between the same two points. `k` means a thousand.
- `.op` asks for the **operating point**: the voltages and currents once nothing changes any more.
- `.end` ends the netlist.

A point where parts meet is called a **node**. You choose its name. Only `0` is special: it is **ground**, the node from which
all voltages are measured, and every circuit needs it.

The result has two values. `v(a)` is the voltage of node `a`, which is 10 V<!-- = op v(a) -->. `i(v1)` is the current of
the source, −2 mA<!-- = op i(v1) -->. Ohm's law gives the same 2 mA: 10 V divided by 5 kΩ.

The minus sign is a rule of SPICE. A current counts as positive when it flows *into* the first node of a part and
through it to the second. A battery that delivers current sends it *out* of its first node, so its current is
negative.

**Try it:** press **Change**, write `10k` in place of `5k`, and run the circuit again. The current halves.

## Something that moves

A capacitor stores charge, so its voltage takes time to change. `.tran` computes **waveforms**: values over time.

```spice deck
A capacitor charges through a resistor
V1 in  0   5
R1 in  out 1k
C1 out 0   1u ic=0
.tran 10u 5m uic
.meas tran after find v(out) at=1m
.print tran v(in) v(out)
.end
```

- `C1 out 0 1u ic=0` is a capacitor of 1 µF. `ic=0` says that it starts empty, and `uic` in the next line asks to
  use this start.
- `.tran 10u 5m uic` computes the first 5 ms, in steps of at most 10 µs.
- `.meas` takes one number from the waveform, here the voltage at 1 ms.
- `.print` names the signals that you want to see.

The product of resistance and capacitance, here 1 ms, is the **time constant**. After this time the voltage has made 63 % of
its way: `after` is 3.16 V<!-- = after -->.

## Where to go on

The [guide](../guide/README.md) describes everything that a netlist can hold, and the
[reference](https://cyberdynecorp.github.io/ohmic/docs/reference/) has every statement and element in short.
