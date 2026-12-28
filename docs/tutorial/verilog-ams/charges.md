# Charges and memory

A resistor and a diode only know the present. After this lesson you can write parts that remember, and you know why
careful models speak of charge and not of capacitance.

## A capacitor that grows with its voltage

A supercapacitor stores a farad and more. Its capacitance grows with the voltage, and it has a resistance inside:

```verilog file=supercap.va
`include "disciplines.vams"

module supercap(p, n);
    inout p, n;
    electrical p, n;
    electrical i;                               // Inside the part
    parameter real c0  = 1    from (0:inf);     // Capacitance at 0 V, F
    parameter real k   = 0.2  from [0:inf);     // Its growth, F/V
    parameter real esr = 0.05 from (0:inf);     // Resistance in series, ohm
    (* desc = "Stored charge", units = "C" *) real q;

    analog begin
        q = (c0 + k * V(i, n) / 2) * V(i, n);
        I(p, i) <+ V(p, i) / esr;
        I(i, n) <+ ddt(q);
    end
endmodule
```

- `electrical i;` declares a node that is not a port: an **internal node**. The resistance lies between `p` and `i`,
  the capacitance between `i` and `n`. The simulator finds the voltage of `i` as for any other node.
- `ddt(q)` is the derivative of `q` with respect to time. The current of a capacitor is the change of its charge, and
  this line says just that. You never write a time step.
- `(* desc = ..., units = ... *)` before a variable makes it visible outside, as `@n1[q]`.

If the capacitance is `c0` + `k` · V, the charge is the area below this line from 0 to V: `c0` · V + `k` · V² / 2.

```spice deck
Charging a supercapacitor with one ampere
.hdl "supercap.va"
.model cell supercap c0=1 k=0.2 esr=0.05
I1 0 a pulse(0 1 0 1m 1m 2 10)
N1 a 0 cell
R1 a 0 1meg
.tran 10m 4 0 10m
.meas tran before find v(a) at=1.999
.meas tran after  find v(a) at=2.1
.meas tran charge find @n1[q] at=3
.print tran v(a) @n1[q]
.end
```

<!-- slide k in F/V: .model cell supercap c0=1 k=[0 to 1] esr=? -->
<!-- slide esr in Ω: .model cell supercap c0=1 k=? esr=[0.01 to 0.5] -->

### By hand

One ampere for two seconds is 2 C, and the model says 2.001 C<!-- = charge -->, since the edges take 1 ms each. Now
0.1 · V² + V = 2 gives V = (√(1 + 0.8) − 1) / 0.2 = 1.708 V. The simulation finds 1.709 V<!-- = after -->. While the
current flows, 50 mV more fall across `esr`, so just before the end it is 1.757 V<!-- = before -->.

The curve bends: the same current raises the voltage more and more slowly, as the capacitance grows.

## Why not C times dV/dt?

In many books the current of a capacitor is C · dV/dt. With C = `c0` + `k` · V one could write
`I(i, n) <+ (c0 + k * V(i, n)) * ddt(V(i, n));`. Mathematically this is the same. In a simulator it is not.

Here are both, as one module with a switch. A sine moves charge through the capacitor onto a fixed one of 1 nF and
back again, a hundred times:

```verilog file=varicap.va
`include "disciplines.vams"

module varicap(p, n);
    inout p, n;
    electrical p, n;
    parameter real c0 = 1n   from (0:inf);      // F
    parameter real k  = 0.15 from [0:inf);      // Growth for each volt
    parameter integer by_charge = 1 from [0:1];

    analog
        if (by_charge)
            I(p, n) <+ ddt(c0 * (1 + k * V(p, n) / 2) * V(p, n));
        else
            I(p, n) <+ c0 * (1 + k * V(p, n)) * ddt(V(p, n));
endmodule
```

```spice deck
Charge that comes back, or not
.hdl "varicap.va"
.model right varicap by_charge=1
.model wrong varicap by_charge=0
V1 in 0 sin(0 5 100k)
N1 in  good right
C1 good 0  1n
R1 good 0  1g
N2 in  bad wrong
C2 bad  0  1n
R2 bad  0  1g
.tran 0.2u 1m 0 0.2u
.meas tran good_end find v(good) at=990u
.meas tran bad_end  find v(bad)  at=990u
.print tran v(good) v(bad)
.end
```

At the end of every period the input is zero again, all charge should be back, and both outputs should be 0 V. With
charge it is 0.8 mV<!-- = good_end --> after 99 periods, no more than after the first. With C · dV/dt it is
77 mV<!-- = bad_end -->, and growing.

The simulator advances in steps. In each it takes a value of C from one moment and a change of V over the whole step.
The small error is not the same on the way up as on the way down, and what is left over adds up. With `ddt(q)`, the
current of a step is the difference of two charges divided by the step. Whatever left comes back exactly, because the
charge only depends on the voltage. **Write the charge, and take the derivative of all of it.**

The same holds for a coil: write its flux, `V(p, n) <+ ddt(l * I(p, n));`.

## The other direction

`idt(x)` is the integral of `x` over time. A meter for charge needs one line, `V(out) <+ idt(I(p, n), 0);`, where 0 is
the value at the start. An integral needs such a starting value: at an operating point time stands still, and nothing
else tells how much has been collected before.

## Try it

- Set the step of the last netlist to `0.1u`, twice. The error of the wrong model shrinks but does not go away.
  Smaller steps hide it.
  <!-- try: circuit 2: with .tran 0.1u 1m 0 0.1u -->
- Set `k=0` in both models. Now they agree. Why?
  <!-- try: circuit 2: with .model right varicap by_charge=1 k=0 ; .model wrong varicap by_charge=0 k=0 -->
- Make `esr` ten times larger and look at the jumps at the start and the end of the charging.
  <!-- try: circuit 1: with .model cell supercap c0=1 k=0.2 esr=0.5 -->

## Question

`I(p, n) <+ c * ddt(V(p, n));` with a constant `c` is found in many models. Is it wrong?

<details>
<summary>Answer</summary>

No. If `c` does not change, `c` times the change of the voltage is the change of the charge `c` · V. The two forms
differ only if the capacitance depends on a voltage, and only then does charge get lost.

</details>
