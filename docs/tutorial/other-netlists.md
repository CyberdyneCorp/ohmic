# Netlists from elsewhere

Every simulator speaks SPICE, and each has an accent. After this lesson you can run a netlist that
was written for another program, and use the model that a
vendor offers for a part.

## Dialects

Somebody sends you this netlist, exported from LTspice:

![A 5 V, 1 kHz source, a 4.7 kΩ resistor from in to out, and a 10 nF capacitor and a Zener diode of 4.7 V from out to ground.](zener.svg)

```spice deck
A limiter drawn in LTspice
V1 in  0   SINE(0 5 1k)
R1 in  out 4k7
C1 out 0   10n Rser=2
D1 0   out DZ
.model DZ D(Ron=1 Roff=1Meg Vfwd=0.6 Vrev=4.7)
.tran 2m
.end
```

```text output
error[E0202]: `4k7` is neither a number nor a parameter
error[E0603]: an element of type `c` has no parameter `rser`
error[E0703]: expected `.tran step stop [start [max_step]] [uic]`
```

Nothing is wrong with it. Ohmic reads the language of ngspice unless you say otherwise, and in
LTspice `4k7` is a number, a capacitor can have a resistance of its own, and one time is enough for
`.tran`. Tell Ohmic which **dialect** it is:

```spice deck
A limiter drawn in LTspice, with its dialect
.options dialect=ltspice
V1 in  0   SINE(0 5 1k)
R1 in  out 4k7
C1 out 0   10n Rser=2
D1 0   out DZ
.model DZ D(Ron=1 Roff=1Meg Vfwd=0.6 Vrev=4.7)
.tran 2m
.meas tran top    max v(out)
.meas tran bottom min v(out)
.end
```

Now it runs. The diode keeps the output between −0.60 V<!-- = bottom --> and 4.70 V<!-- = top -->,
as its model says.

The dialects are `ngspice`, `hspice`, `pspice` and `ltspice`. Dialects do not only add words. Some
symbols have *another meaning*: `^` is a power in ngspice
and an exclusive "or" in PSpice. So choose the right one even when there is no error. The
[guide](../guide/dialects.md) has tables of what works, and what does not.

LTspice and others store drawings in files of their own, such as `.asc`. Ohmic does not read those.
Export the netlist from the program first.

## The model of a vendor

Makers of parts offer SPICE models to download. A diode or a transistor is usually a `.model` line.
Anything larger is a subcircuit, and most are written for PSpice. The next one is made up, but
typical:

```spice deck
An op-amp from a data sheet
.options dialect=pspice
* --- The file of the vendor ---
* AMP123: +IN -IN V+ V- OUT
.SUBCKT AMP123 1 2 3 4 5 PARAMS: IMAX=20u
RIN  1 2 10MEG
GM   0 6 VALUE = {LIMIT(1m*V(1,2), -IMAX, IMAX)}
RP   6 0 100MEG
CP   6 0 40p
EOUT 7 0 VALUE = {LIMIT(V(6), V(4)+0.05, V(3)-0.05)}
ROUT 7 5 100
IQ   3 4 60u
.ENDS
* --- Our circuit: a voltage follower ---
VP vp  0   5
V1 in  0   PULSE(1 3 10u 10n 10n 20u 50u)
X1 in  out vp 0 out AMP123
RL out 0   10k
.tran 0.05u 50u
.meas tran slew trig v(out) val=1.5 rise=1 targ v(out) val=2.5 rise=1
.print tran v(in) v(out)
.end
```

How to use such a file:

1. **Read its comments.** They tell the order of the pins. This is the most common mistake, and it
   gives no message: `X1` has five nodes, and any order is valid.
2. **Set the dialect.** It holds for the netlist and all its files.
3. **Test the part alone first**, against a curve in the data sheet.

Here is such a test. The input jumps by 2 V, and the output follows at a limited speed, the **slew
rate**. By hand: at most 20 uA charge 40 pF, which makes 0.5 V per microsecond. For the 1 V
between 1.5 V and 2.5 V, that is 2 us. Simulated: 2.02 us<!-- = slew -->.

You need not copy the file into the netlist. On your computer, write its name:

```spice
.include amp123.lib
.lib models.lib typical
```

`.include` inserts a whole file, and `.lib` one section of it. The editor of the
[simulator](https://cyberdynecorp.github.io/ohmic/#/simulator) can hold several files too. Only the
circuits
on this page consist of one.

## What a vendor model is not

It is not the part. It describes typical behaviour, often only near room temperature, and leaves out
what its author did not find important: noise, the current from the supply, or what happens beyond
the limits. The
comments often say what is included.

Some vendor files are encrypted for one program. Ohmic cannot read these. When it meets a statement
that it does not know, it says so and stops. It never leaves something out in silence.

## Try it

- Exchange `in` and the first `out` in the line of `X1`. No message appears, but the output goes to
  the limit of the supply and stays there.
- `PARAMS: IMAX=20u` is a parameter of the subcircuit. Write `PARAMS: IMAX=40u` behind `AMP123` in
  the line of `X1`, and the output moves twice as fast:
  `slew` is 1.01 us<!-- = slew with X1 in out vp 0 out AMP123 PARAMS: IMAX=40u -->.
- Take the line with `dialect=pspice` out. This file still runs, because Ohmic knows most words of
  PSpice in every dialect. Do not rely on it: a symbol with another meaning gives no message.

## Question

Here is a value from somebody else's library:

```spice deck
One line with two meanings
.options dialect=hspice
.param x='6^3'
V1 a 0 {x}
R1 a 0 1k
.op
.end
```

`v(a)` is 216 V<!-- = op v(a) -->. What is it with `dialect=pspice`, and which one is right?

<details>
<summary>Answer</summary>

It is 0 V<!-- = op v(a) with .options dialect=pspice -->. For HSPICE Ohmic reads `^` as a power, 6 · 6 · 6. For PSpice it is the exclusive "or", which asks
whether exactly one side is true. Every number but 0 counts as true, so both sides are, and the answer is no, or 0. Nothing in
the netlist tells which was meant. Only you can know which program it was written for.

</details>
