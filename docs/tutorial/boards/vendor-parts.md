# The parts behind the symbols

The [last lesson](drawing.md) used two models from a file. Who says that they behave like the parts in the data sheet? After
this lesson you can test a model on its own in a minute, and you know how far the regulator can go down with its input.

[Models of vendors](../other-netlists.md) tells where such files come from and how to set the dialect. Here are the two parts:

```spice file=regulator.lib
* VR25: a regulator with three pins. It draws current from K to A as soon as REF is 2.5 V above A.
* Pins: K A REF
.subckt VR25 K A REF params: VREF=2.495
* 2 uA flow into the pin REF
RIN REF A 1.25meg
CIN REF A 5p
* An amplifier of 2.5 A/V, which gets weaker above 2 kHz
G1 A N value={2.5m*(V(REF,A)-VREF)}
R1 N A 1k
C1 N A 80n
* The output draws up to 100 mA, and never gives any
G2 K A value={min(max(V(N,A),0),0.1)*(1-exp(-max(V(K,A),0)/0.3))}
.ends

* NF60: a power MOSFET for 60 V
.model NF60 vdmos nchan vto=2.8 kp=12 rd=30m rs=10m rg=5 lambda=3m
+ cgs=0.6n cgdmax=0.6n cgdmin=40p cjo=0.4n is=10p tcvth=5m
```

## Does the order of the pins fit?

The comment says `Pins: K A REF`. The data sheet numbers them in another order: 1 is REF, 2 is A, 3 is K. In a netlist you write the nodes in
the order of the model. In KiCad, the page *Pin Assignments* of the simulation model joins the two, and the drawing keeps it in the symbol:

```text
Sim.Pins    1=REF 2=A 3=K
```

Check this for every part with a subcircuit. A wrong order gives no message, only a strange result.

## One part, one curve

The data sheet of a part like VR25 has a simple circuit: REF and K are joined, and the part then holds 2.5 V like a Zener diode.

| Data sheet of VR25 | |
| --- | --- |
| Voltage at REF, 25 °C, 10 mA | 2.495 V ± 1 % |
| Change of it from −20 °C to 70 °C | 15 mV at most |
| Slope of voltage over current | 0.4 Ω |
| Smallest current for regulation | 1 mA |
| Largest current | 100 mA |

```spice deck
The regulator VR25 alone
.include "regulator.lib"
I1  0 k 0
XU1 k 0 k VR25
.dc I1 0.1m 20m 0.1m
.meas dc low  find v(k) at=1m
.meas dc high find v(k) at=10m
.meas dc slope param='(high-low)/9m'
.print dc v(k)
.end
```

At 10 mA there are 2.499 V<!-- = high -->, well within 1 %. The slope is 0.400 Ω<!-- = slope -->, as in the data sheet. By hand: the
amplifier in the model gives 2.5 A for each volt, and 1 / 2.5 is 0.4.

Now look for what is **not** right. The model regulates at 0.1 mA as well as at 1 mA. And it is the same at every temperature, because nothing in
it depends on that. The data sheet promises less.
<!-- try: adding .temp 70 -->

## The transistor

Two numbers of the data sheet matter here: the resistance when fully on, and the voltage that the gate needs for our current of 0.5 A.

```spice deck
The MOSFET NF60 alone
.include "regulator.lib"
* Fully on: 10 V at the gate, and 5 A
Vg g 0 10
I1 0 d 5
M1 d g 0 NF60
* Gate and drain joined: which voltage lets 0.5 A flow?
I2 0 x 0.5
M2 x x 0 NF60
.op
.end
```

Node `d` has 0.26 V<!-- = op v(d) --> at 5 A, which makes 52 mΩ. The data sheet of our part says 60 mΩ at most. Node `x` shows that the gate needs
3.1 V<!-- = op v(x) --> for 0.5 A.

A hot transistor conducts worse. At 125 °C node `d` has 0.30 V<!-- = op v(d) adding .temp 125 -->, and a real part would have about half as much again as
when it is cold: the makers' curves show that. The line `.model` has nothing for the two resistances `rd` and `rs`, so they stay as they are.

## What it means for the board

M1 sits between input and output, with its gate 3.1 V above the output. But the gate comes from the input, through R3. So the input
has to be at least 3.3 V + 3.1 V = 6.4 V, or the regulator cannot do its work. Lower it slowly and see:

```spice deck
How low may the input be?
.include "regulator.lib"
V1  in   0    12
M1  in   gate out NF60
R3  in   gate 1k
XU1 gate 0    ref VR25
R1  out  ref  3.3k
R2  ref  0    10k
RL  out  0    6.6
.dc V1 4 15 0.05
.meas dc least when v(out)=3.25
.meas dc at9   find v(out) at=9
.meas dc at15  find v(out) at=15
.print dc v(out) v(gate)
.end
```

<!-- slide: RL out 0 [3.3 to 330] -->

Above 6.33 V<!-- = least --> the output is where it should be. From 9 V to 15 V it changes by 3 mV: 3.326 V<!-- = at9 --> and
3.330 V<!-- = at15 -->. Below, it goes down with the input. A battery of 12 V that is nearly empty is no trouble, a supply of 5 V is.

## Write down what the model lacks

Keep a list, because the next lessons need it:

| The model does not have | So |
| --- | --- |
| A change of VREF with the temperature | We add it as a tolerance in the lesson on [limits](limits.md) |
| A smallest current of VR25 | Check by hand: R3 has to give more than 1 mA |
| Limits for voltage, current and heat of NF60 | We copy them from the data sheet in the lesson on [heat](heat.md) |
| Noise | Do not ask this model about it |

## Question

R3 gives VR25 its current. What is the largest value for R3 that leaves 1 mA for VR25 at an input of 9 V? The gate is at 6.4 V then.

<!-- ask R3 in ohms within 3 %: 2600 -->

<details>
<summary>Answer</summary>

R3 has 9 V − 6.4 V = 2.6 V. With 1 mA that is 2.6 kΩ. The simulation would not have told you: with 4.7 kΩ it still
gives 3.325 V<!-- = circuit 3: at9 with R3 in gate 4.7k -->, because the model regulates with any current. A model
answers only what its author put into it.

</details>
