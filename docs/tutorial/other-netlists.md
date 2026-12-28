# Models of vendors

You bought a part, and want to know how it behaves in your circuit before you solder it. After this lesson you can use the
model that its maker offers, and you know what it does not tell.

## A file from a data sheet

Makers of parts offer SPICE models to download. A diode or a transistor is usually a `.model` line. Anything larger is
a subcircuit, and most are written for PSpice. The next one is made up, but typical:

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

<!-- slide Largest current in A: .SUBCKT AMP123 1 2 3 4 5 PARAMS: IMAX=[10u to 40u] -->

How to use such a file:

1. **Read its comments.** They tell the order of the pins. This is the most common mistake, and it gives no message: `X1`
   has five nodes, and any order is valid.
2. **Set the dialect.** Every simulator has its own words, and `.options dialect=pspice` tells Ohmic to read those of
   PSpice, in the netlist and all its files. The lesson about [dialects](spice-language/dialects.md) has more.
3. **Test the part alone first**, against a curve in the data sheet.

Here is such a test. The input jumps by 2 V, and the output follows at a limited speed, the **slew rate**. By hand: at
most 20 uA charge 40 pF, which makes 0.5 V per microsecond. For the 1 V between 1.5 V and 2.5 V, that is 2 us.
Simulated: 2.02 us<!-- = slew -->.

You need not copy the file into the netlist. Write `.include amp123.lib`, as in the lesson about
[models in files](spice-language/models.md#models-in-files). The editor of the
[simulator](https://cyberdynecorp.github.io/ohmic/#/simulator) holds several files, too.

## What a vendor model is not

It is not the part. It describes typical behaviour, often only near room temperature, and leaves out what its author
did not find important: noise, the current from the supply, or what happens beyond the limits. The comments often say
what is included.

Some vendor files are encrypted for one program. Ohmic cannot read these. When it meets a statement that it does not
know, it says so and stops. It never leaves something out in silence.

## Try it

- Exchange `in` and the first `out` in the line of `X1`. No message appears, but the output goes to the limit of the
  supply and stays there.
  <!-- try: with X1 out in vp 0 out AMP123 -->
- `PARAMS: IMAX=20u` is a parameter of the subcircuit. Write `PARAMS: IMAX=40u` behind `AMP123` in the line of `X1`, and
  the output moves twice as fast: `slew` is 1.01 us<!-- = slew with X1 in out vp 0 out AMP123 PARAMS: IMAX=40u -->.
- Take the line with `dialect=pspice` out. This file still runs, because Ohmic knows most words of PSpice in every
  dialect. Do not rely on it: a symbol with another meaning gives no message.
  <!-- try: without .options dialect=pspice -->

## Question

A model runs without a message, and the supply current of your op-amp is 60 uA at any load and any temperature. Is this
what the part will do?

<details>
<summary>Answer</summary>

Hardly. Look into the file: `IQ 3 4 60u` is a source with a constant current. Its author wanted a number for the supply at
rest, and not more. Even the current that the output delivers comes from nowhere: `EOUT` is a source connected to node 0, and not
to the supply. For the life of a battery you need the curves of the data sheet.

</details>
