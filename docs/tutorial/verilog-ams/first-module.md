# A first module

SPICE has a fixed list of parts. Verilog-A is a language in which you write the equations of a new one. After this
lesson you have written a resistor, placed it in a circuit, and changed its equation.

A resistor is a poor reason to learn a language, since SPICE has one. But everybody knows what it has to do, so you
can look at the language alone.

## The module

This file is called `resistor.va`. You can change it here with **Change**, like a netlist:

```verilog file=resistor.va
`include "disciplines.vams"

module resistor(p, n);
    inout p, n;
    electrical p, n;
    parameter real r = 1k from (0:inf);     // ohm

    analog
        I(p, n) <+ V(p, n) / r;
endmodule
```

- `` `include "disciplines.vams" `` reads a file that tells what `electrical` means. Every simulator brings it along.
- `module resistor(p, n);` begins the description of a part, a **module**. `p` and `n` are its **ports**, the places
  where a circuit is connected to it. `endmodule` ends it.
- `inout p, n;` says that the ports are neither pure inputs nor pure outputs.
- `electrical p, n;` gives the ports their **discipline**: the kind of physics that happens there. An electrical node
  has a voltage, which the language calls its *potential*, and a current, its *flow*. There are others, such as
  `thermal` with temperature and heat.
- `parameter real r = 1k from (0:inf);` is a value that the netlist may change. `real` is a number with a fraction, 1k
  the value without a change, and `from` the allowed range. A round bracket leaves its end out, a square one takes it
  in. So zero is not allowed here.
- `analog` begins the equations.

Behind `//` stands a comment. Unlike in SPICE, **upper and lower case are different** here, and every statement ends
with a semicolon.

## The contribution

`I(p, n) <+ V(p, n) / r;` is the whole physics. `V(p, n)` is the voltage from `p` to `n`, and `I(p, n)` the current
that flows from `p` through the part to `n`. The pair `p, n` is a **branch**.

`<+` is the **contribution operator**. It does not mean "set the current". It means: *add this to the current of the
branch*. The simulator looks for voltages at which the sum of all currents into each node is zero, and this line tells
it one term of the sum. Two contributions to the same branch are two parts side by side.

## In a netlist

```spice deck
A divider with a resistor of our own
.hdl "resistor.va"
.model ours resistor r=1k
V1 in  0   9
R1 in  out 2k
N1 out 0   ours
.op
.end
```

<!-- slide r in Ω: .model ours resistor r=[100 to 10k] -->

- `.hdl "resistor.va"` reads the file.
- `.model ours resistor r=1k` makes a model called `ours` from the module `resistor`. Its parameters follow, as for a
  diode.
- `N1 out 0 ours` places one. The letter `N` stands for all parts that come from such a file. The nodes have the order
  of the ports: `out` is `p`, and `0` is `n`.

`v(out)` is 3.000 V<!-- = op v(out) -->, as with a resistor of SPICE.

On this page, the netlist reads the file above, with your changes. On your computer, save both files in one folder and
type `ohmic run divider.cir`. In the [simulator](https://cyberdynecorp.github.io/ohmic/#/simulator), drop the `.va`
file into the page. No other compiler is needed.

## Try it

- Write `N1 out 0 ours r=2k`. A value at the part goes before that of the model, and `v(out)` rises to
  4.500 V<!-- = op v(out) with N1 out 0 ours r=2k -->.
- Add a second line below the first contribution, `I(p, n) <+ 1m;`, with `begin` behind `analog` and `end` before
  `endmodule`. Now a source of 1 mA is parallel to the resistor. By hand: 3 mA would flow through `R1` into 1 kΩ, but
  1 mA more is drawn away, so the voltage falls by 1 mA · 667 Ω to 2.33 V.
  <!-- try: circuit 1: in resistor.va: analog -> analog begin ; V(p, n) / r; -> V(p, n) / r; I(p, n) <+ 1m; end -->
- Remove a semicolon, and look at the message. It names the line in the `.va` file.
  <!-- try to fail: circuit 1: in resistor.va: V(p, n) / r; -> V(p, n) / r -->

## A value that is not allowed

```spice deck
A resistor without resistance
.hdl "resistor.va"
.model ours resistor
V1 a 0 1
N1 a 0 ours r=0
.op
.end
```

```text output
error[E0614]: n1: `r` is out of its range (resistor.va:6:20)
```

Without `from`, the module would have divided by zero, and the message would have been about a circuit without a
solution. A range costs a few letters and turns a riddle into an answer.

## Question

How would you write the module if a resistance of zero should be allowed?

<details>
<summary>Answer</summary>

Turn the equation around: `V(p, n) <+ r * I(p, n);`, and let the range begin with a square bracket, `from [0:inf)`.
Now the module tells the voltage of its branch, like a voltage source, and nothing is divided. With `r=0` it is a
wire. Both forms describe the same resistor. Choose the one that has no division by something that may be zero.

</details>
