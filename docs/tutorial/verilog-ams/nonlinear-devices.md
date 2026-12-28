# Nonlinear devices

Most models exist because something is not proportional to something else. After this lesson you can write a diode,
keep its exponential from exploding, and make it depend on the temperature. The built-in diode tells whether it is
right.

## A diode

[Lesson 6 of Learn SPICE](../diodes.md) gave the formula: the current is `is` · (e^(V / (n · Vt)) − 1), where Vt is
25.9 mV at 27 °C.

```verilog file=diode.va
`include "disciplines.vams"

module my_diode(a, c);
    inout a, c;
    electrical a, c;
    parameter real is = 1e-14 from (0:inf);     // Saturation current, A
    parameter real n  = 1     from (0:inf);     // Steepness

    analog
        I(a, c) <+ is * (limexp(V(a, c) / (n * $vt)) - 1);
endmodule
```

- `$vt` is the thermal voltage kT/q. Names with a `$` belong to the simulator: `$temperature` is the temperature in
  kelvin, `$abstime` the time.
- `limexp` is the exponential function, with a limit, as the next section explains.

The netlist puts the same voltage across this diode and a built-in one with equal parameters. `Vm` and `Vd` have 0 V
and measure the currents.

```spice deck
Our diode beside the built-in one
.hdl "diode.va"
.model ours  my_diode is=2.5n n=1.75
.model dsmall d(is=2.5n n=1.75)
V1 a 0 0
Vm a b 0
N1 b 0 ours
Vd a c 0
D1 c 0 dsmall
.dc V1 0 0.8 5m
.meas dc our_current   find i(vm) at=0.6
.meas dc built_current find i(vd) at=0.6
.print dc i(vm) i(vd)
.end
```

<!-- slide n of ours: .model ours my_diode is=2.5n n=[1.5 to 2] -->

You see one curve, because both lie on each other: 1.428 mA<!-- = our_current --> and 1.428 mA<!-- = built_current -->
at 0.6 V.

You did not write a derivative. To solve a circuit, the simulator needs the slope of every current by every voltage.
It works them out from your formula, exactly and not by trying two points close together.

## Exponentials explode

The simulator finds the solution by [guessing and improving](../diodes.md#in-a-circuit). A guess can be far off. With
5 V across this diode, e^(5 / 0.045) is 10⁴⁸, and with 50 V the number is too large for a computer. `limexp(x)` equals
`exp(x)` in the range that matters. Far beyond it, it goes on as a straight line, so that a bad guess leads to a large
number and not to an infinite one. **Write `limexp` where the argument is a voltage of the circuit.** At the solution
both give the same.

Models of transistors use a finer tool, `$limit`. It keeps the *guess* itself from jumping too far: `V(a, c)` becomes
`$limit(V(a, c), "pnjlim", n * $vt, 0.6)`. The last number is about where the diode begins to conduct.

## Temperature

Set the circuit to 85 °C and compare again. Add `.temp 85` to the netlist: the built-in diode carries
11.99 mA<!-- = built_current adding .temp 85 --> at 0.6 V, but ours only 167 uA<!-- = our_current adding .temp 85 -->.
The current of ours *falls* as it gets warmer, which no real diode does.

`$vt` follows the temperature, but `is` does not, and `is` grows very fast with it. The usual formula is

is(T) = is · (T / T₀)^(xti / n) · e^((T / T₀ − 1) · eg / (n · Vt)),

where T₀ = 300.15 K is the temperature at which `is` was measured, `eg` the energy gap of silicon, 1.11 V, and `xti`
an exponent, 3.

```verilog file=warm_diode.va
`include "constants.vams"
`include "disciplines.vams"

module warm_diode(a, c);
    inout a, c;
    electrical a, c;
    parameter real is   = 1e-14 from (0:inf);   // Saturation current at tnom, A
    parameter real n    = 1     from (0:inf);   // Steepness
    parameter real eg   = 1.11  from (0:inf);   // Energy gap, V
    parameter real xti  = 3;                    // Exponent of the temperature
    parameter real tnom = 27;                   // Celsius
    real ratio, now;

    analog begin
        ratio = $temperature / (tnom + `P_CELSIUS0);
        now = is * pow(ratio, xti / n) * exp((ratio - 1) * eg / (n * $vt));
        I(a, c) <+ now * (limexp(V(a, c) / (n * $vt)) - 1);
    end
endmodule
```

- `real ratio, now;` are **variables**. `=` sets one at once, in the order of the lines, as in any programming
  language. Only `<+` speaks to the circuit.
- `begin` and `end` hold several statements together.
- `` `P_CELSIUS0 `` is 273.15 and comes from `constants.vams`. A name with a backward quote is replaced by its text
  before anything else happens.
- `exp` is right here: its argument depends on the temperature, not on a voltage.

```spice deck
A warm diode of our own beside the built-in one
.hdl "warm_diode.va"
.model ours  warm_diode is=2.5n n=1.75
.model dsmall d(is=2.5n n=1.75)
.temp 85
V1 a 0 0
Vm a b 0
N1 b 0 ours
Vd a c 0
D1 c 0 dsmall
.dc V1 0 0.6 5m
.meas dc our_current   find i(vm) at=0.6
.meas dc built_current find i(vd) at=0.6
.print dc i(vm) i(vd)
.end
```

<!-- slide Temperature in °C: .temp [-40 to 125 step 1] -->

Now both have 11.99 mA<!-- = our_current -->.

## Try it

- Set `.temp` to -40 in the last netlist. Do the two still agree?
  <!-- try: circuit 2: with .temp -40 -->
- Give the diode a resistance in series: a new parameter `rs`, an inner node, and one more contribution. The [next
  lesson](charges.md) shows how an inner node is declared.
- Change `n` of `ours` alone and see how the curves part.
  <!-- try: circuit 2: with .model ours warm_diode is=2.5n n=1.9 -->

## Question

Why does our diode need the `- 1` behind the exponential? Its current is billions of times larger than `is` at 0.6 V.

<details>
<summary>Answer</summary>

For 0 V. The exponential of zero is 1, so without `- 1` a current of `is` would flow at no voltage. Such a diode would
deliver power out of nothing. This is the first check for every model of a part without a supply: at zero voltage its
current must be zero.

</details>
